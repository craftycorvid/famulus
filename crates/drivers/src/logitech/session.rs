// SPDX-License-Identifier: GPL-3.0-or-later
//! A Logitech session: a receiver and the devices paired with it, or a
//! device on its own USB interface.
//!
//! How a device comes online follows Solaar 1.1.20: logitech_receiver/
//! device.py (`Device.ping`, `changed`, `enable_connection_notifications`,
//! `set_battery_info`), notifications.py (0x1D4B reconnections, battery
//! events) and solaar/listener.py (what a connection notification for an
//! unknown slot means). Solaar: Copyright (C) 2012-2013 Daniel Pavel, and
//! contributors; GPL-2.0-or-later.

use super::POLL;
use super::battery::{self, Event, Reading};
use super::channel::{Channel, FEATURE_SET, FeatureTable, ROOT, Wire};
use super::discovery::{self, Firmware, FirmwareKind};
use super::hidpp::{self, DIRECT, Error, Ping};
use super::notify;
use super::receiver::{self, Link, Paired};
use super::settings::{self, Setting};
use crate::clock::Clock;
use crate::{Cx, DeviceDesc, DriverError, Session, SessionEvent};
use famulus_devicedb::UsbId;
use famulus_devicedb::logitech::{
    Device as Descriptor, DeviceType, Protocol, Receiver, ReceiverFamily, UsbDevice, tables,
};
use famulus_model::{Battery, Connection, DeviceKind, HidInterface, SupportLevel};
use serde_json::{Map, Value, json};
use std::time::Instant;

/// Feature 0x1D4B, through which a device says it reconnected.
const WIRELESS_DEVICE_STATUS: u16 = 0x1D4B;

/// The notifications Solaar turns on for a HID++ 1.0 device as it comes
/// online: battery status, UI and configuration complete.
const DEVICE_FLAGS: [u8; 3] = [0x10, 0x02, 0x04];

pub(super) struct Hidpp {
    clock: Box<dyn Clock>,
    usb: UsbId,
    interface: i32,
    receiver: Option<&'static Receiver>,
    /// The receiver has no features: this is only ever the root.
    receiver_table: FeatureTable,
    receiver_firmware: Vec<Firmware>,
    devices: Vec<Dev>,
    /// The last ping's mark.
    mark: u8,
    next_poll: Option<Instant>,
}

/// A device: in a receiver's slot, or on its own interface.
struct Dev {
    /// Its slot, or [`DIRECT`] on its own interface.
    index: u8,
    wpid: Option<u16>,
    descriptor: Option<&'static Descriptor>,
    /// From the pairing information, by Solaar's HID++ 1.0 names.
    pairing_kind: Option<&'static str>,
    codename: Option<String>,
    protocol: Option<Protocol>,
    table: FeatureTable,
    /// Every discovery step succeeded.
    discovered: bool,
    /// What it reports through 0x0005.
    name: Option<String>,
    kind: Option<&'static str>,
    firmware: Vec<Firmware>,
    /// Given when it appears.
    key: Option<String>,
    /// The core has its description with what discovery found.
    described: bool,
    online: bool,
    /// From discovery, or for HID++ 1.0 from the descriptor.
    settings: Vec<Setting>,
    /// HID++ 1.0 battery registers: its descriptor's, or the one found.
    registers: Vec<u16>,
    /// The last battery reported; `None` while offline.
    battery: Option<Battery>,
    /// The last battery read's reply, for probes.
    battery_reply: Option<Vec<u8>>,
}

impl Dev {
    fn new(index: u8, wpid: Option<u16>, descriptor: Option<&'static Descriptor>) -> Self {
        Self {
            index,
            wpid,
            descriptor,
            pairing_kind: None,
            codename: None,
            protocol: descriptor.and_then(|d| d.protocol),
            table: FeatureTable::new(),
            discovered: false,
            name: None,
            kind: None,
            firmware: Vec::new(),
            key: None,
            described: false,
            online: false,
            settings: Vec::new(),
            registers: descriptor.map_or_else(Vec::new, |d| d.registers.to_vec()),
            battery: None,
            battery_reply: None,
        }
    }

    fn hidpp10(&self) -> bool {
        self.protocol.is_some_and(|p| p.major < 2)
    }

    /// Its model name: its descriptor's, the one it reports, or for a HID++
    /// 1.0 device its receiver's codename.
    fn model_name(&self) -> Option<String> {
        if let Some(descriptor) = self.descriptor {
            return Some(descriptor.name.into());
        }
        if let Some(name) = &self.name {
            return Some(name.clone());
        }
        self.codename.clone().filter(|_| self.hidpp10())
    }
}

impl Hidpp {
    pub(super) fn new(interface: &HidInterface, clock: Box<dyn Clock>) -> Self {
        let (vendor, product, number) = (
            interface.vendor_id,
            interface.product_id,
            interface.interface_number,
        );
        Self {
            clock,
            usb: UsbId { vendor, product },
            interface: number,
            receiver: tables().receiver(vendor, product, number),
            receiver_table: FeatureTable::new(),
            receiver_firmware: Vec::new(),
            devices: Vec::new(),
            mark: 0,
            next_poll: None,
        }
    }

    fn start_receiver(&mut self, cx: &mut Cx, r: &'static Receiver) {
        let (started, firmware) = {
            let mut ch = Wire {
                cx: &mut *cx,
                clock: &*self.clock,
                index: DIRECT,
                long: false,
                table: &mut self.receiver_table,
                wireless: false,
            };
            let started = receiver::start(&mut ch, r.family, r.max_devices, &described);
            let firmware = discovery::register_firmware(&mut ch);
            (started, firmware)
        };
        // Nothing more to do with a receiver that's gone.
        let Ok(started) = started else { return };
        self.receiver_firmware = firmware.unwrap_or_default();
        for paired in started.paired {
            self.add(cx, paired);
        }
    }

    fn start_direct(&mut self, cx: &mut Cx) {
        let descriptor =
            match tables().usb_device(self.usb.vendor, self.usb.product, self.interface) {
                Some(UsbDevice::Known(descriptor)) => Some(descriptor),
                _ => None,
            };
        let i = self.push(cx, Dev::new(DIRECT, None, descriptor));
        self.come_online(cx, i);
        if self.wireless() {
            self.next_poll = Some(self.clock.now() + POLL);
        }
    }

    /// Whether this session's devices are linked wirelessly: behind a
    /// receiver, or through a wireless dongle.
    fn wireless_link(&self) -> bool {
        self.receiver.is_some() || self.wireless()
    }

    /// A device on its own interface whose USB ID is a wireless dongle.
    fn wireless(&self) -> bool {
        self.receiver.is_none()
            && self
                .devices
                .iter()
                .any(|d| d.descriptor.is_some_and(|d| d.kind == DeviceType::Headset))
    }

    /// A paired device, from its slot's pairing information.
    fn add(&mut self, cx: &mut Cx, paired: Paired) -> usize {
        let descriptor = tables().by_wpid(paired.wpid);
        let mut dev = Dev::new(paired.slot, Some(paired.wpid), descriptor);
        dev.pairing_kind = paired.kind;
        dev.codename = paired.codename;
        self.push(cx, dev)
    }

    /// Adds a device; one in the tables appears at once.
    fn push(&mut self, cx: &mut Cx, dev: Dev) -> usize {
        let known = dev.descriptor.is_some();
        self.devices.push(dev);
        let i = self.devices.len() - 1;
        if known {
            self.appear(cx, i, false);
        }
        i
    }

    /// Gives a device its key and reports it as appeared, if it can be
    /// named. `discovered` says whether its description has what discovery
    /// found.
    fn appear(&mut self, cx: &mut Cx, i: usize, discovered: bool) -> bool {
        let Some(name) = self.devices[i].model_name() else {
            return false;
        };
        let key = self.unique_key(&discovery::slug(&name));
        let dev = &mut self.devices[i];
        dev.key = Some(key);
        dev.described = discovered;
        cx.emit(SessionEvent::Appeared(self.desc(i)));
        true
    }

    /// `base`, or with `#2`, `#3`… when another device here has it.
    fn unique_key(&self, base: &str) -> String {
        let taken = |key: &str| self.devices.iter().any(|d| d.key.as_deref() == Some(key));
        if !taken(base) {
            return base.into();
        }
        (2..)
            .map(|n| format!("{base}#{n}"))
            .find(|key| !taken(key))
            .expect("a free key")
    }

    fn desc(&self, i: usize) -> DeviceDesc {
        let dev = &self.devices[i];
        let kind = match (dev.descriptor, dev.kind.or(dev.pairing_kind)) {
            (Some(descriptor), _) => discovery::descriptor_kind(descriptor.kind),
            (None, Some(kind)) => discovery::device_kind(kind),
            (None, None) => DeviceKind::Other,
        };
        // A headset's USB ID is a wireless dongle.
        let connection = if self.wireless_link() {
            Connection::Wireless
        } else {
            Connection::Wired
        };
        let mut details = Vec::new();
        match self.receiver {
            Some(r) => {
                details.push(("Receiver".into(), format!("{} ({})", r.name, r.usb)));
                if let Some(version) = versions(&self.receiver_firmware) {
                    details.push(("Receiver firmware".into(), version));
                }
            }
            None => details.push(("USB ID".into(), self.usb.to_string())),
        }
        if let Some(p) = dev.protocol.filter(|_| dev.discovered || dev.described) {
            details.push(("Protocol".into(), format!("HID++ {}.{}", p.major, p.minor)));
        }
        if let Some(version) = versions(&dev.firmware) {
            details.push(("Firmware".into(), version));
        }
        DeviceDesc {
            key: dev.key.clone().expect("a device described has a key"),
            name: dev.model_name().unwrap_or_default(),
            kind,
            support: dev.descriptor.map_or(SupportLevel::Reported, |d| d.support),
            via: None,
            connection: Some(connection),
            details,
            settings: dev.settings.iter().map(|s| s.spec().clone()).collect(),
        }
    }

    /// The online sequence: a real request (discovery, if it isn't done),
    /// the description once discovery has found what's there, then online,
    /// then the battery.
    fn come_online(&mut self, cx: &mut Cx, i: usize) {
        let Some(reading) = self.reach(cx, i) else {
            return;
        };
        if self.devices[i].key.is_none() {
            if !self.appear(cx, i, true) {
                return;
            }
        } else if !self.devices[i].described {
            self.devices[i].described = true;
            cx.emit(SessionEvent::Described(self.desc(i)));
        }
        let Some(values) = self.read_values(cx, i) else {
            self.go_offline(cx, i);
            return;
        };
        let dev = &mut self.devices[i];
        dev.online = true;
        cx.emit(SessionEvent::Online {
            key: dev.key.clone().expect("appeared"),
            values,
        });
        self.read_battery(cx, i, reading);
    }

    /// Every readable setting's value, but those the device won't give;
    /// `None` if it stops answering.
    fn read_values(&mut self, cx: &mut Cx, i: usize) -> Option<Map<String, Value>> {
        let mut values = Map::new();
        let (settings, mut ch) = self.wire(cx, i);
        for setting in settings {
            if !setting.spec().readable {
                continue;
            }
            match setting.read(&mut ch) {
                Ok(value) => {
                    values.insert(setting.spec().id.clone(), value);
                }
                Err(Error::Refused(_) | Error::Invalid(_)) => {}
                Err(_) => return None,
            }
        }
        Some(values)
    }

    /// A device's settings, and a channel to it.
    fn wire<'a, 'b>(
        &'a mut self,
        cx: &'a mut Cx<'b>,
        i: usize,
    ) -> (&'a mut Vec<Setting>, Wire<'a, 'b>) {
        let wireless = self.wireless_link();
        let dev = &mut self.devices[i];
        let long = dev.protocol.is_some_and(|p| p.major >= 2) || dev.index == DIRECT;
        let Dev {
            settings,
            table,
            index,
            ..
        } = dev;
        let ch = Wire {
            cx,
            clock: &*self.clock,
            index: *index,
            long,
            table,
            wireless,
        };
        (settings, ch)
    }

    /// Checks that a device online is still there: a real request, and its
    /// battery if that's what it was.
    fn confirm(&mut self, cx: &mut Cx, i: usize) {
        match self.reach(cx, i) {
            Some(reading) => self.read_battery(cx, i, reading),
            None => self.go_offline(cx, i),
        }
    }

    /// What a failed request means for the device: offline if the receiver
    /// can't reach it, and checked again after a timeout.
    fn failed(&mut self, cx: &mut Cx, i: usize, e: Error) -> DriverError {
        match e {
            Error::Unreachable | Error::Gone => self.go_offline(cx, i),
            Error::Timeout => self.confirm(cx, i),
            Error::Refused(_) | Error::Io(_) | Error::Invalid(_) => {}
        }
        e.into()
    }

    /// The device with `key`, and the index of its setting `id`.
    fn setting(&self, key: &str, id: &str) -> Result<(usize, usize), DriverError> {
        let i = self
            .find(key)
            .ok_or_else(|| DriverError::Rejected(format!("no device {key}")))?;
        let s = self.devices[i]
            .settings
            .iter()
            .position(|s| s.spec().id == id)
            .ok_or_else(|| DriverError::Rejected(format!("no setting {id}")))?;
        Ok((i, s))
    }

    /// Keeps a battery read's reply, and reports its reading if it changed.
    fn read_battery(&mut self, cx: &mut Cx, i: usize, reading: Reading) {
        if reading.reply.is_some() {
            self.devices[i].battery_reply = reading.reply;
        }
        self.set_battery(cx, i, reading.battery);
    }

    /// Reports a device's battery if it changed.
    fn set_battery(&mut self, cx: &mut Cx, i: usize, battery: Option<Battery>) {
        let dev = &mut self.devices[i];
        if dev.battery == battery {
            return;
        }
        dev.battery = battery.clone();
        if let Some(key) = dev.key.clone() {
            cx.emit(SessionEvent::Battery { key, battery });
        }
    }

    /// Whether a real request to the device succeeds, with its battery: its
    /// discovery, all of it, if not done yet; once discovered, a battery
    /// read, or a root request without a battery. A ping only finds the
    /// protocol, as a headset's dongle answers pings for a headset that's
    /// off. A battery read that fails means the device isn't there to answer
    /// it: an inactive headset's dongle answers for it with an error.
    fn reach(&mut self, cx: &mut Cx, i: usize) -> Option<Reading> {
        let index = self.devices[i].index;
        let protocol = match self.devices[i].protocol {
            Some(protocol) => protocol,
            None => {
                self.mark = self.mark.wrapping_add(1).max(1);
                match hidpp::ping(cx, &*self.clock, index, self.mark, false) {
                    Ok(Ping::Version(protocol)) => {
                        self.devices[i].protocol = Some(protocol);
                        protocol
                    }
                    _ => return None,
                }
            }
        };
        let wireless = self.wireless_link();
        let dev = &mut self.devices[i];
        let mut ch = Wire {
            cx,
            clock: &*self.clock,
            index,
            long: protocol.major >= 2 || index == DIRECT,
            table: &mut dev.table,
            wireless,
        };
        let hidpp10 = protocol.major < 2;
        if hidpp10 {
            // Solaar turns on a HID++ 1.0 device's notifications as it comes
            // online, and reads them back.
            ch.register(0x80, 0x00, &DEVICE_FLAGS).ok()?;
            let _ = ch.register(0x81, 0x00, &[]);
            if !dev.discovered {
                let names = dev.descriptor.map_or(&[][..], |d| d.settings);
                dev.settings = settings::build(&mut ch, true, names, &host_name()).ok()?;
                dev.discovered = true;
            }
        } else if dev.discovered {
            if battery::source(ch.table()).is_none() {
                ch.feature(ROOT, 0, &FEATURE_SET.to_be_bytes()).ok()?;
                return Some(Reading {
                    battery: None,
                    reply: None,
                });
            }
        } else {
            // From the root, every time: an incomplete discovery isn't
            // patched.
            *ch.table_mut() = FeatureTable::new();
            match discover(&mut ch) {
                Ok(found) => {
                    dev.name = found.name;
                    dev.kind = found.kind;
                    dev.firmware = found.firmware;
                    dev.settings = found.settings;
                    dev.discovered = true;
                }
                Err(_) => {
                    *ch.table_mut() = FeatureTable::new();
                    return None;
                }
            }
        }
        battery::read(&mut ch, hidpp10, &mut dev.registers).ok()
    }

    fn go_offline(&mut self, cx: &mut Cx, i: usize) {
        let dev = &mut self.devices[i];
        if dev.online {
            dev.online = false;
            dev.battery = None;
            if let Some(key) = dev.key.clone() {
                cx.emit(SessionEvent::Offline { key });
            }
        }
    }

    fn connection(&mut self, cx: &mut Cx, family: ReceiverFamily, c: receiver::Connection) {
        let found = self.devices.iter().position(|d| d.index == c.slot);
        match c.link {
            Link::Up => {
                let i = match found {
                    Some(i) => i,
                    None => match self.pair(cx, family, &c) {
                        Some(i) => i,
                        None => return,
                    },
                };
                self.come_online(cx, i);
            }
            Link::Down => {
                if let Some(i) = found {
                    self.go_offline(cx, i);
                }
            }
            Link::Unpaired => {
                if let Some(i) = found
                    && let Some(key) = self.devices.remove(i).key
                {
                    cx.emit(SessionEvent::Gone { key });
                }
            }
        }
    }

    /// A device connected in a slot the start found empty: paired since, or
    /// a 27 MHz device, which only its connection notification names.
    fn pair(
        &mut self,
        cx: &mut Cx,
        family: ReceiverFamily,
        c: &receiver::Connection,
    ) -> Option<usize> {
        let paired = {
            let mut ch = Wire {
                cx: &mut *cx,
                clock: &*self.clock,
                index: DIRECT,
                long: false,
                table: &mut self.receiver_table,
                wireless: false,
            };
            if family == ReceiverFamily::Mhz27 {
                let wpid = c.wpid?;
                let codename = if described(wpid) {
                    None
                } else {
                    receiver::codename(&mut ch, family, c.slot).ok().flatten()
                };
                Paired {
                    slot: c.slot,
                    wpid,
                    kind: c.kind,
                    codename,
                }
            } else {
                receiver::paired(&mut ch, family, c.slot, &described)
                    .ok()
                    .flatten()?
            }
        };
        Some(self.add(cx, paired))
    }

    /// A device's own notification.
    fn device_report(&mut self, cx: &mut Cx, report: &[u8]) {
        let Some(n) = receiver::notification(report) else {
            return;
        };
        // HID++ 2.0 feature notifications are by feature index.
        if n.sub_id >= 0x40 {
            return;
        }
        let Some(i) = self.devices.iter().position(|d| d.index == n.slot) else {
            return;
        };
        let (event, change) = if self.devices[i].hidpp10() {
            let event = battery::register_notification(n.sub_id, n.address, n.data);
            (event, None)
        } else {
            let Some(feature) = self.devices[i]
                .table
                .iter()
                .find(|f| f.index == n.sub_id)
                .map(|f| f.id)
            else {
                return;
            };
            // A reconnection asking for its configuration.
            if feature == WIRELESS_DEVICE_STATUS && n.address == 0x00 && n.data[1] == 1 {
                self.come_online(cx, i);
                return;
            }
            let wireless = self.wireless_link();
            let dev = &mut self.devices[i];
            let mut ch = Wire {
                cx: &mut *cx,
                clock: &*self.clock,
                index: dev.index,
                long: true,
                table: &mut dev.table,
                wireless,
            };
            let event = battery::notification(&mut ch, feature, n.address, n.data)
                .ok()
                .flatten();
            let change = notify::setting_change(&mut ch, feature, n.address, n.data)
                .ok()
                .flatten();
            (event, change)
        };
        if let Some((setting, value)) = change {
            self.device_changed(cx, i, setting, value);
        }
        match event {
            // A device that's offline as far as Famulus knows is back: the
            // online sequence reads its battery.
            Some(Event::Battery(_)) if !self.devices[i].online => self.come_online(cx, i),
            Some(Event::Battery(battery)) => {
                let previous = self.devices[i].battery.as_ref();
                let battery = battery.map(|b| battery::keep_level(previous, b));
                self.set_battery(cx, i, battery);
            }
            Some(Event::Inactive) => self.go_offline(cx, i),
            None => {}
        }
    }

    /// A setting the device changed itself: reported if the device has it
    /// and the value is one it takes. A device that's offline as far as
    /// Famulus knows comes online instead, which reads the new value.
    fn device_changed(&mut self, cx: &mut Cx, i: usize, setting: &str, value: Value) {
        if !self.devices[i].online {
            self.come_online(cx, i);
            return;
        }
        let dev = &self.devices[i];
        let Some(spec) = dev
            .settings
            .iter()
            .map(Setting::spec)
            .find(|spec| spec.id == setting)
        else {
            return;
        };
        let (Ok(value), Some(key)) = (spec.validate(&value), dev.key.clone()) else {
            return;
        };
        cx.emit(SessionEvent::SettingChanged {
            key,
            setting: setting.into(),
            value,
        });
    }

    fn find(&self, key: &str) -> Option<usize> {
        self.devices
            .iter()
            .position(|d| d.key.as_deref() == Some(key))
    }
}

impl Session for Hidpp {
    fn start(&mut self, cx: &mut Cx) {
        match self.receiver {
            Some(r) => self.start_receiver(cx, r),
            None => self.start_direct(cx),
        }
    }

    fn read(&mut self, cx: &mut Cx, key: &str, setting: &str) -> Result<Value, DriverError> {
        let (i, s) = self.setting(key, setting)?;
        let result = {
            let (settings, mut ch) = self.wire(cx, i);
            settings[s].read(&mut ch)
        };
        result.map_err(|e| self.failed(cx, i, e))
    }

    /// Writes, then reads back what the device holds now, if it can be read.
    fn write(
        &mut self,
        cx: &mut Cx,
        key: &str,
        setting: &str,
        value: &Value,
    ) -> Result<Value, DriverError> {
        let (i, s) = self.setting(key, setting)?;
        let result = {
            let (settings, mut ch) = self.wire(cx, i);
            let setting = &mut settings[s];
            setting.write(&mut ch, value).and_then(|()| {
                if setting.reads_back() {
                    setting.read(&mut ch)
                } else {
                    Ok(value.clone())
                }
            })
        };
        result.map_err(|e| self.failed(cx, i, e))
    }

    fn probe(&mut self, _cx: &mut Cx, key: &str) -> Value {
        let Some(i) = self.find(key) else {
            return json!({ "key": key, "error": "no such device" });
        };
        let dev = &self.devices[i];
        let connection = match self.receiver {
            Some(r) => json!({
                "receiver": r.name,
                "family": family_name(r.family),
                "usb": r.usb.to_string(),
                "firmware": firmware_json(&self.receiver_firmware),
                "slot": dev.index,
                "wpid": dev.wpid.map(|w| format!("{w:04x}")),
            }),
            None => json!({
                "usb": self.usb.to_string(),
                "interface": self.interface,
            }),
        };
        let features: Vec<Value> = dev
            .table
            .iter()
            .map(|f| json!([format!("{:04x}", f.id), f.index, f.flags, f.version]))
            .collect();
        json!({
            "key": key,
            "support": dev.descriptor.map_or(SupportLevel::Reported, |d| d.support),
            "descriptor": dev.descriptor.map(|d| d.name),
            "codename": dev.codename,
            "protocol": dev.protocol.map(|p| format!("{}.{}", p.major, p.minor)),
            "online": dev.online,
            "connection": connection,
            "features": features,
            "firmware": firmware_json(&dev.firmware),
            "battery": dev.battery_reply.as_deref().map(famulus_hid::to_hex),
            "settings": dev.settings.iter().map(|s| s.spec().id.as_str()).collect::<Vec<_>>(),
            "features_without_settings": settings::features_without_settings(&dev.table, &dev.settings)
                .iter()
                .map(|id| format!("{id:04x}"))
                .collect::<Vec<_>>(),
        })
    }

    fn report(&mut self, cx: &mut Cx, report: &[u8]) {
        if let Some(r) = self.receiver {
            let connection = {
                let mut ch = Wire {
                    cx: &mut *cx,
                    clock: &*self.clock,
                    index: DIRECT,
                    long: false,
                    table: &mut self.receiver_table,
                    wireless: false,
                };
                receiver::connection(&mut ch, report)
            };
            if let Ok(Some(c)) = connection {
                self.connection(cx, r.family, c);
                return;
            }
        }
        self.device_report(cx, report);
    }

    fn next_timer(&self) -> Option<Instant> {
        self.next_poll
    }

    fn timer(&mut self, cx: &mut Cx) {
        let now = self.clock.now();
        if !self.next_poll.is_some_and(|due| due <= now) {
            return;
        }
        self.next_poll = Some(now + POLL);
        for i in 0..self.devices.len() {
            if self.devices[i].online {
                self.confirm(cx, i);
            } else {
                self.come_online(cx, i);
            }
        }
    }

    fn check(&mut self, cx: &mut Cx, key: &str) {
        if let Some(i) = self.find(key)
            && !self.devices[i].online
        {
            self.come_online(cx, i);
        }
    }
}

/// What a device's discovery found, besides its feature table.
struct Found {
    name: Option<String>,
    kind: Option<&'static str>,
    firmware: Vec<Firmware>,
    settings: Vec<Setting>,
}

/// Every discovery step, in Solaar's order, then the settings.
fn discover(ch: &mut dyn Channel) -> Result<Found, Error> {
    discovery::feature_table(ch)?;
    Ok(Found {
        name: discovery::name(ch)?,
        kind: discovery::kind(ch)?,
        firmware: discovery::firmware(ch)?,
        settings: settings::build(ch, false, &[], &host_name())?,
    })
}

/// This computer's name, which labels the host it's on.
fn host_name() -> String {
    gethostname::gethostname().to_string_lossy().into_owned()
}

/// Whether a wpid has a descriptor.
fn described(wpid: u16) -> bool {
    tables().by_wpid(wpid).is_some()
}

/// The firmware layers' versions, as people read them: `MPM 29.01.B0032`.
fn versions(firmware: &[Firmware]) -> Option<String> {
    let parts: Vec<String> = firmware
        .iter()
        .filter(|f| f.kind == FirmwareKind::Firmware)
        .map(|f| format!("{} {}", f.name, f.version).trim().to_string())
        .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn firmware_json(firmware: &[Firmware]) -> Value {
    firmware
        .iter()
        .map(|f| {
            let kind = match f.kind {
                FirmwareKind::Firmware => "firmware",
                FirmwareKind::Bootloader => "bootloader",
                FirmwareKind::Hardware => "hardware",
                FirmwareKind::Other => "other",
            };
            json!([
                kind,
                f.name,
                f.version,
                f.extras.as_deref().map(famulus_hid::to_hex)
            ])
        })
        .collect()
}

fn family_name(family: ReceiverFamily) -> &'static str {
    match family {
        ReceiverFamily::Unifying => "unifying",
        ReceiverFamily::Bolt => "bolt",
        ReceiverFamily::Lightspeed => "lightspeed",
        ReceiverFamily::Nano => "nano",
        ReceiverFamily::Mhz27 => "27mhz",
    }
}

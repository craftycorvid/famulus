// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window shows, as plain data: tested without a display.

pub use crate::page::{Control, Page, Row};
use crate::session::{Request, Update};
use famulus_model::{DeviceKind, DeviceStatus, Group, SupportLevel};
use serde_json::{Value, json};
use std::collections::HashMap;

/// What a control gave, before it's a setting's value.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Toggle(bool),
    /// The index among the setting's choices.
    Choice(usize),
    /// Where a slider was released.
    Range(f32),
    Text(String),
    Action,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub status: String,
    pub connected: bool,
    /// Offer "Try again": only once an attempt has failed or the daemon has gone.
    pub can_retry: bool,
    pub devices: Vec<DeviceStatus>,
    /// The device whose page is shown.
    pub selected: Option<String>,
    pub page: Option<Page>,
    /// Each device's tab, for as long as the window is open.
    tabs: HashMap<String, Group>,
}

impl Default for View {
    fn default() -> Self {
        View {
            status: "Connecting to famulusd…".into(),
            connected: false,
            can_retry: false,
            devices: Vec::new(),
            selected: None,
            page: None,
            tabs: HashMap::new(),
        }
    }
}

/// The top of a device's page.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    pub name: String,
    /// Its kind, and the device it's connected through.
    pub detail: String,
    pub online: bool,
    /// `Battery::summary()`, while it's known.
    pub battery: Option<String>,
    pub support: Option<&'static str>,
    /// Serial number, firmware and the like, from the snapshot.
    pub details: Vec<(String, String)>,
}

impl View {
    /// Applies a session update; returns the requests it calls for.
    pub fn apply(&mut self, update: Update) -> Vec<Request> {
        match update {
            Update::Connected { daemon, version } => {
                self.status = format!("Connected to {daemon} {version}");
                self.connected = true;
                self.can_retry = false;
            }
            Update::Devices(devices) => {
                self.devices = devices;
                if !self.selected.as_ref().is_some_and(|id| self.has(id)) {
                    return self.select_first();
                }
            }
            Update::Added(device) => {
                match self
                    .devices
                    .iter_mut()
                    .find(|d| d.info.id == device.info.id)
                {
                    Some(known) => *known = device,
                    None => self.devices.push(device),
                }
                if self.selected.is_none() {
                    return self.select_first();
                }
            }
            Update::Removed(id) => {
                self.devices.retain(|d| d.info.id != id);
                if self.selected.as_deref() == Some(id.as_str()) {
                    return self.select_first();
                }
            }
            Update::Online { device, online } => {
                if let Some(d) = self.find(&device) {
                    d.online = online;
                    if !online {
                        d.battery = None;
                    }
                }
                // Back online: its session read everything again.
                if online && self.page.as_ref().is_some_and(|p| p.device == device) {
                    return vec![Request::Snapshot { device }];
                }
            }
            Update::Battery { device, battery } => {
                if let Some(d) = self.find(&device) {
                    d.battery = battery;
                }
            }
            Update::SettingChanged {
                device,
                setting,
                value,
            } => {
                if let Some(page) = self.page_of(&device) {
                    return page.changed(&setting, value);
                }
            }
            Update::Snapshot { device, result } => {
                let name = self.name(&device);
                if let Some(page) = self.page_of(&device) {
                    match result {
                        Ok(snapshot) => page.loaded(snapshot),
                        Err(e) => page.failed = Some(page.error_text(&e, &name)),
                    }
                }
            }
            Update::ReadDone {
                device,
                setting,
                result,
            } => {
                let name = self.name(&device);
                if let Some(page) = self.page_of(&device) {
                    return page.read_done(&setting, result, &name);
                }
            }
            Update::WriteDone {
                device,
                setting,
                seq,
                result,
            } => {
                let name = self.name(&device);
                if let Some(page) = self.page_of(&device) {
                    return page.write_done(&setting, seq, result, &name);
                }
            }
            Update::Disconnected(reason) => {
                *self = View {
                    status: reason,
                    connected: false,
                    can_retry: true,
                    tabs: std::mem::take(&mut self.tabs),
                    ..View::default()
                };
            }
        }
        Vec::new()
    }

    /// Shows a device's page; returns the request for its snapshot.
    pub fn select(&mut self, device: &str) -> Vec<Request> {
        if !self.has(device) {
            return Vec::new();
        }
        self.selected = Some(device.into());
        self.page = Some(Page::new(device, self.tabs.get(device).copied()));
        vec![Request::Snapshot {
            device: device.into(),
        }]
    }

    pub fn select_tab(&mut self, group: Group) {
        if let Some(page) = &mut self.page {
            page.set_tab(group);
            self.tabs.insert(page.device.clone(), group);
        }
    }

    /// The tab bar: the page's groups, or none when it has only one.
    pub fn tabs(&self) -> Vec<Group> {
        let groups = self.page.as_ref().map(Page::groups).unwrap_or_default();
        if groups.len() > 1 { groups } else { Vec::new() }
    }

    pub fn tab(&self) -> Option<Group> {
        self.page.as_ref().and_then(Page::tab)
    }

    /// The selected tab's rows.
    pub fn rows(&self) -> Vec<Row> {
        match &self.page {
            Some(page) => page.rows(self.online(&page.device)),
            None => Vec::new(),
        }
    }

    /// The user changed a control; returns the write to send, if any.
    pub fn edit(&mut self, setting: &str, value: Value) -> Vec<Request> {
        let online = self.page.as_ref().is_some_and(|p| self.online(&p.device));
        match &mut self.page {
            Some(page) if online => page.edit(setting, value).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// The value a control's input stands for: a choice's own value, or a
    /// slider's position on the range's step within its bounds. None for a
    /// setting the page doesn't have, or a choice it doesn't offer.
    pub fn input_value(&self, setting: &str, input: Input) -> Option<Value> {
        let spec = self.page.as_ref()?.spec(setting)?;
        Some(match input {
            Input::Toggle(on) => json!(on),
            Input::Choice(index) => spec.choices.get(index)?.0.clone(),
            Input::Range(at) => {
                let step = spec.step.max(1);
                let steps = (spec.maximum - spec.minimum).max(0) / step;
                let n = ((f64::from(at) - spec.minimum as f64) / step as f64).round() as i64;
                json!(spec.minimum + n.clamp(0, steps) * step)
            }
            Input::Text(text) => json!(text),
            Input::Action => Value::Null,
        })
    }

    pub fn header(&self) -> Option<Header> {
        let page = self.page.as_ref()?;
        let device = self.devices.iter().find(|d| d.info.id == page.device)?;
        let mut detail = kind_label(device.info.kind).to_string();
        if let Some(via) = &device.info.via
            && let Some(through) = self.devices.iter().find(|d| d.info.id == *via)
        {
            detail += &format!(" · via {}", through.info.name);
        }
        Some(Header {
            name: device.info.name.clone(),
            detail,
            online: device.online,
            battery: device.battery.as_ref().map(|b| b.summary()),
            support: match device.info.support {
                SupportLevel::Verified => None,
                SupportLevel::Reported => Some("Reported to work"),
                SupportLevel::Untested => Some("Untested"),
            },
            details: page
                .snapshot
                .as_ref()
                .map(|s| s.details.clone())
                .unwrap_or_default(),
        })
    }

    fn select_first(&mut self) -> Vec<Request> {
        match self.devices.first().map(|d| d.info.id.clone()) {
            Some(first) => self.select(&first),
            None => {
                self.selected = None;
                self.page = None;
                Vec::new()
            }
        }
    }

    fn has(&self, id: &str) -> bool {
        self.devices.iter().any(|d| d.info.id == id)
    }

    fn online(&self, id: &str) -> bool {
        self.devices.iter().any(|d| d.info.id == id && d.online)
    }

    fn name(&self, id: &str) -> String {
        self.devices
            .iter()
            .find(|d| d.info.id == id)
            .map_or_else(|| id.to_string(), |d| d.info.name.clone())
    }

    fn page_of(&mut self, device: &str) -> Option<&mut Page> {
        self.page.as_mut().filter(|p| p.device == device)
    }

    fn find(&mut self, id: &str) -> Option<&mut DeviceStatus> {
        self.devices.iter_mut().find(|d| d.info.id == id)
    }

    /// A new attempt is starting.
    pub fn retrying(&mut self) {
        *self = View {
            tabs: std::mem::take(&mut self.tabs),
            ..View::default()
        };
    }
}

fn kind_label(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mouse => "Mouse",
        DeviceKind::Keyboard => "Keyboard",
        DeviceKind::Headset => "Headset",
        DeviceKind::Receiver => "Receiver",
        DeviceKind::Other => "Device",
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;

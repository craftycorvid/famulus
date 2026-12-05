// SPDX-License-Identifier: GPL-3.0-or-later
//! Famulus HID: which interfaces we care about, and noticing when they come and go.
//!
//! Hotplug watchers only say "something changed"; the daemon then re-enumerates
//! and [`diff`]s, so one plug-in's burst of OS events costs one rescan.

mod hotplug;
mod port;
mod record;
pub mod testing;
mod transport;

use famulus_model::HidInterface;
use std::collections::{HashMap, HashSet};
use std::ffi::CString;

pub use hidapi::{HidDevice, HidError};
pub use hotplug::{Notify, watch_hotplug};
pub use port::{Inbound, Next, Port, Writer, forward_reports, hidapi_writer};
pub use record::{Direction, RECORDING_WARNING, Recorder, recording_file_name};
pub use transport::{
    NullTransport, ReportType, Transport, TransportError, exchange, from_hex, to_hex,
};

/// Logitech and SteelSeries.
pub const SUPPORTED_VENDORS: [u16; 2] = [0x046D, 0x1038];

/// Whether an interface is one Famulus talks to: a supported vendor's
/// vendor-defined usage page. Mouse and keyboard input pages are never opened,
/// which also keeps macOS from asking for Input Monitoring.
pub fn is_supported(vendor_id: u16, usage_page: u16) -> bool {
    SUPPORTED_VENDORS.contains(&vendor_id) && usage_page >= 0xFF00
}

/// What the OS reports about one HID interface (or top-level collection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawInterface {
    pub vendor_id: u16,
    pub product_id: u16,
    pub interface_number: i32,
    pub usage_page: u16,
    pub usage: u16,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    /// The OS path used to open it.
    pub path: String,
}

/// A supported interface, with the path to open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub info: HidInterface,
    pub path: String,
}

/// Keeps the supported interfaces and gives each a stable id:
/// `vvvv:pppp:<interface>`, plus `:<path hash>` for entries that would
/// otherwise share an id.
///
/// One path is one thing to open, so it is reported once. Linux (hidraw) and
/// macOS list each top-level collection of an interface under the same path;
/// such an interface is reported as its first supported collection. Windows
/// gives each collection a path of its own, so there each one is reported.
pub fn describe(raw: Vec<RawInterface>) -> Vec<Found> {
    let mut paths = HashSet::new();
    let supported: Vec<RawInterface> = raw
        .into_iter()
        .filter(|r| is_supported(r.vendor_id, r.usage_page))
        .filter(|r| paths.insert(r.path.clone()))
        .collect();
    let base = |r: &RawInterface| {
        format!(
            "{:04x}:{:04x}:{}",
            r.vendor_id, r.product_id, r.interface_number
        )
    };
    let mut counts: HashMap<String, usize> = HashMap::new();
    for r in &supported {
        *counts.entry(base(r)).or_default() += 1;
    }
    supported
        .into_iter()
        .map(|r| {
            let mut id = base(&r);
            if counts[&id] > 1 {
                id = format!("{id}:{:08x}", fnv1a(r.path.as_bytes()));
            }
            let info = HidInterface {
                id,
                vendor_id: r.vendor_id,
                product_id: r.product_id,
                interface_number: r.interface_number,
                usage_page: r.usage_page,
                usage: r.usage,
                manufacturer: r.manufacturer.unwrap_or_default(),
                product: r.product.unwrap_or_default(),
            };
            Found { info, path: r.path }
        })
        .collect()
}

/// 32-bit FNV-1a: tiny, stable across runs and platforms.
fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash, &b| {
        (hash ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// What changed between two scans, by id: (added, removed ids).
pub fn diff(old: &[HidInterface], new: &[HidInterface]) -> (Vec<HidInterface>, Vec<String>) {
    let old_ids: HashSet<&str> = old.iter().map(|i| i.id.as_str()).collect();
    let new_ids: HashSet<&str> = new.iter().map(|i| i.id.as_str()).collect();
    let added = new
        .iter()
        .filter(|i| !old_ids.contains(i.id.as_str()))
        .cloned()
        .collect();
    let removed = old
        .iter()
        .filter(|i| !new_ids.contains(i.id.as_str()))
        .map(|i| i.id.clone())
        .collect();
    (added, removed)
}

/// Enumerates and opens HID interfaces through hidapi.
pub struct Enumerator {
    api: hidapi::HidApi,
}

impl Enumerator {
    pub fn new() -> Result<Self, HidError> {
        Ok(Self {
            api: hidapi::HidApi::new()?,
        })
    }

    /// The supported interfaces present right now.
    pub fn scan(&mut self) -> Result<Vec<Found>, HidError> {
        self.api.refresh_devices()?;
        let raw = self
            .api
            .device_list()
            .map(|d| RawInterface {
                vendor_id: d.vendor_id(),
                product_id: d.product_id(),
                interface_number: d.interface_number(),
                usage_page: d.usage_page(),
                usage: d.usage(),
                manufacturer: d.manufacturer_string().map(str::to_owned),
                product: d.product_string().map(str::to_owned),
                path: d.path().to_string_lossy().into_owned(),
            })
            .collect();
        Ok(describe(raw))
    }

    /// Opens an interface (shared, never exclusive) for later reads and writes.
    pub fn open(&self, path: &str) -> Result<HidDevice, HidError> {
        let path = CString::new(path).map_err(|e| HidError::HidApiError {
            message: e.to_string(),
        })?;
        self.api.open_path(&path)
    }
}

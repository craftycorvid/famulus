// SPDX-License-Identifier: GPL-3.0-or-later
//! How the Logitech code talks to one device: feature calls by feature ID,
//! and HID++ 1.0 registers. Battery, settings, discovery and receiver logic
//! are written against [`Channel`], so the golden tests can drive them
//! straight from Solaar's vectors; the session's channel frames the requests.

use super::hidpp::{self, Error, Request};
use crate::Cx;
use crate::clock::Clock;

pub const ROOT: u16 = 0x0000;
pub const FEATURE_SET: u16 = 0x0001;

/// One entry of a device's feature table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Feature {
    pub id: u16,
    pub index: u8,
    pub flags: u8,
    pub version: u8,
}

/// A device's features by index, as discovery found them. The root feature
/// is always there, at index 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureTable {
    features: Vec<Feature>,
}

impl Default for FeatureTable {
    fn default() -> Self {
        Self::new()
    }
}

impl FeatureTable {
    /// Only the root feature.
    pub fn new() -> Self {
        Self {
            features: vec![Feature {
                id: ROOT,
                index: 0,
                flags: 0,
                version: 0,
            }],
        }
    }

    /// Adds a feature, or replaces the one at its index or with its ID.
    pub fn insert(&mut self, feature: Feature) {
        self.features
            .retain(|f| f.index != feature.index && f.id != feature.id);
        let at = self
            .features
            .iter()
            .position(|f| f.index > feature.index)
            .unwrap_or(self.features.len());
        self.features.insert(at, feature);
    }

    pub fn get(&self, id: u16) -> Option<&Feature> {
        self.features.iter().find(|f| f.id == id)
    }

    pub fn has(&self, id: u16) -> bool {
        self.get(id).is_some()
    }

    /// In index order.
    pub fn iter(&self) -> impl Iterator<Item = &Feature> {
        self.features.iter()
    }
}

pub trait Channel {
    /// Calls `function` of `feature`, found in the table, with `params`:
    /// the reply's data.
    fn feature(&mut self, feature: u16, function: u8, params: &[u8]) -> Result<Vec<u8>, Error>;
    /// Sends `function` of `feature` with `params`, and doesn't wait for a
    /// reply: for a request the device leaves without answering, such as a
    /// switch to another host.
    fn send(&mut self, feature: u16, function: u8, params: &[u8]) -> Result<(), Error>;
    /// A HID++ 1.0 register request: sub-ID 0x80–0x83 and the register.
    fn register(&mut self, sub_id: u8, address: u8, params: &[u8]) -> Result<Vec<u8>, Error>;
    fn table(&self) -> &FeatureTable;
    fn table_mut(&mut self) -> &mut FeatureTable;
    /// Whether the device's link to the computer is wireless: it's behind a
    /// receiver, or its USB ID is a wireless dongle.
    fn wireless(&self) -> bool;
}

/// The session's channel to one device, or to the receiver: requests framed
/// for `index`, through the interface and the session's clock.
pub struct Wire<'a, 'b> {
    pub cx: &'a mut Cx<'b>,
    pub clock: &'a dyn Clock,
    pub index: u8,
    /// Long reports even for parameters that fit a short one.
    pub long: bool,
    pub table: &'a mut FeatureTable,
    /// See [`Channel::wireless`].
    pub wireless: bool,
}

impl Channel for Wire<'_, '_> {
    fn feature(&mut self, feature: u16, function: u8, params: &[u8]) -> Result<Vec<u8>, Error> {
        // Solaar sends nothing for a feature the device doesn't have.
        let Some(found) = self.table.get(feature) else {
            return Err(Error::Refused(format!(
                "the device has no feature {feature:04X}"
            )));
        };
        let request = Request::feature(self.index, found.index, function, params, self.long);
        hidpp::request(self.cx, self.clock, &request)
    }

    fn send(&mut self, feature: u16, function: u8, params: &[u8]) -> Result<(), Error> {
        let Some(found) = self.table.get(feature) else {
            return Err(Error::Refused(format!(
                "the device has no feature {feature:04X}"
            )));
        };
        let request = Request::feature(self.index, found.index, function, params, self.long);
        self.cx.io.write(&request.frame()).map_err(Error::from)
    }

    fn register(&mut self, sub_id: u8, address: u8, params: &[u8]) -> Result<Vec<u8>, Error> {
        let mut request = Request::register(self.index, sub_id, address, params);
        request.long = self.long;
        hidpp::request(self.cx, self.clock, &request)
    }

    fn table(&self) -> &FeatureTable {
        self.table
    }

    fn table_mut(&mut self) -> &mut FeatureTable {
        self.table
    }

    fn wireless(&self) -> bool {
        self.wireless
    }
}

/// Solaar reads a failed request as no answer; only an interface that's
/// gone stops what's under way.
pub(crate) fn soft(result: Result<Vec<u8>, Error>) -> Result<Option<Vec<u8>>, Error> {
    match result {
        Ok(reply) => Ok(Some(reply)),
        Err(e @ (Error::Gone | Error::Io(_))) => Err(e),
        Err(Error::Unreachable | Error::Refused(_) | Error::Timeout | Error::Invalid(_)) => {
            Ok(None)
        }
    }
}

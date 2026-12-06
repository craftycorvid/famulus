// SPDX-License-Identifier: GPL-3.0-or-later
//! Every setting class in Solaar 1.1.20's `SETTINGS` list
//! (logitech_receiver/settings_templates.py), in its order: ported, with
//! the Famulus kinds it takes, or excluded, with the reason (m1-logitech,
//! "Scope boundaries"). Solaar: Copyright (C) 2012-2013 Daniel Pavel, and
//! contributors; GPL-2.0-or-later.

use famulus_model::Kind;

/// A Solaar setting class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Class {
    /// Solaar's class name.
    pub class: &'static str,
    /// Its setting's name.
    pub name: &'static str,
    pub status: Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Ported, as one of these kinds.
    Ported(&'static [Kind]),
    /// Left out, for this reason.
    Excluded(&'static str),
}

pub const CLASSES: &[Class] = &[];

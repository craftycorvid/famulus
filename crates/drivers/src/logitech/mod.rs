// SPDX-License-Identifier: GPL-3.0-or-later
//! The Logitech driver: HID++ receivers, mice and headsets (M1 spec 3,
//! docs/specs/2026-12-06-m1-logitech.md), ported from Solaar 1.1.20.

pub mod channel;
pub mod discovery;
pub mod hidpp;
pub mod receiver;

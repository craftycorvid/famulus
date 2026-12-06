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

const CENTURION: &str = "needs Logitech's newer Centurion protocol: headset wave 1 (DESIGN 11)";
const DIVERTS: &str = "sends input to Solaar's rule engine: Famulus has none, and DESIGN rules \
    out software macros, so a diverted key would do nothing";
const SPEED_CHANGE: &str =
    "diverts a button and changes the pointer speed in software, as Solaar's rules would";
const PER_KEY: &str = "per-key lighting is left out (D3)";
const WHEEL_MODE: &str = "makes a wheel send its input to Solaar's rule engine instead of \
    scrolling: Famulus has none, so the wheel would stop";
const RGB_CONTROL: &str = "Solaar's software RGB control on 0x8071: taking the LEDs turns off \
    the firmware's idle dimming, which Solaar's own power manager then does";

const fn class(class: &'static str, name: &'static str, status: Status) -> Class {
    Class {
        class,
        name,
        status,
    }
}

use Kind::*;
use Status::*;

pub const CLASSES: &[Class] = &[
    class("RegisterHandDetection", "hand-detection", Ported(&[Toggle])),
    class("RegisterSmoothScroll", "smooth-scroll", Ported(&[Toggle])),
    class("RegisterSideScroll", "side-scroll", Ported(&[Toggle])),
    class("RegisterDpi", "dpi-old", Ported(&[Choice])),
    class("RegisterFnSwap", "fn-swap", Ported(&[Toggle])),
    class("HiResScroll", "hi-res-scroll", Ported(&[Toggle])),
    class("LowresMode", "lowres-scroll-mode", Excluded(WHEEL_MODE)),
    class(
        "HiresSmoothInvert",
        "hires-smooth-invert",
        Ported(&[Toggle]),
    ),
    class(
        "HiresSmoothResolution",
        "hires-smooth-resolution",
        Ported(&[Toggle]),
    ),
    class("HiresMode", "hires-scroll-mode", Excluded(WHEEL_MODE)),
    class("ScrollRatchet", "scroll-ratchet", Ported(&[Choice])),
    class(
        "ScrollRatchetTorque",
        "scroll-ratchet-torque",
        Ported(&[Range]),
    ),
    class("SmartShift", "smart-shift", Ported(&[Range])),
    class("ScrollRatchetEnhanced", "scroll-ratchet", Ported(&[Choice])),
    class("SmartShiftEnhanced", "smart-shift", Ported(&[Range])),
    class("ThumbInvert", "thumb-scroll-invert", Ported(&[Toggle])),
    class("ThumbMode", "thumb-scroll-mode", Excluded(WHEEL_MODE)),
    class("OnboardProfiles", "onboard_profiles", Ported(&[Choice])),
    class("ReportRate", "report_rate", Ported(&[Choice])),
    class(
        "ExtendedReportRate",
        "report_rate_extended",
        Ported(&[Choice]),
    ),
    class("PointerSpeed", "pointer_speed", Ported(&[Range])),
    class("AdjustableDpi", "dpi", Ported(&[Choice])),
    class(
        "ExtendedAdjustableDpi",
        "dpi_extended",
        Ported(&[ChoiceMap]),
    ),
    class("SpeedChange", "speed-change", Excluded(SPEED_CHANGE)),
    class("Backlight2", "backlight", Ported(&[Choice])),
    class("Backlight2Level", "backlight_level", Ported(&[Range])),
    class(
        "Backlight2DurationHandsOut",
        "backlight_duration_hands_out",
        Ported(&[Range]),
    ),
    class(
        "Backlight2DurationHandsIn",
        "backlight_duration_hands_in",
        Ported(&[Range]),
    ),
    class(
        "Backlight2DurationPowered",
        "backlight_duration_powered",
        Ported(&[Range]),
    ),
    class("Backlight3", "backlight-timed", Ported(&[Range])),
    class("LEDControl", "led_control", Ported(&[Toggle])),
    class("LEDZoneSetting", "led_zone_", Ported(&[Effect])),
    class("RGBControl", "rgb_control", Excluded(RGB_CONTROL)),
    class("RGBEffectSetting", "rgb_zone_", Excluded(RGB_CONTROL)),
    class("PerKeyLighting", "per-key-lighting", Excluded(PER_KEY)),
    class("BrightnessControl", "brightness_control", Ported(&[Range])),
    class("RGBIdleEffect", "rgb_idle_effect", Excluded(RGB_CONTROL)),
    class("RGBIdleTimeout", "rgb_idle_timeout", Excluded(RGB_CONTROL)),
    class(
        "RGBSleepTimeout",
        "rgb_sleep_timeout",
        Excluded(RGB_CONTROL),
    ),
    class(
        "RgbStartupAnimation",
        "rgb_startup_animation",
        Excluded(RGB_CONTROL),
    ),
    class(
        "RgbShutdownAnimation",
        "rgb_shutdown_animation",
        Excluded(RGB_CONTROL),
    ),
    class("FnSwap", "fn-swap", Ported(&[Toggle])),
    class("NewFnSwap", "fn-swap", Ported(&[Toggle])),
    class("K375sFnSwap", "fn-swap", Ported(&[Toggle])),
    class(
        "ReprogrammableKeys",
        "reprogrammable-keys",
        Ported(&[ChoiceMap]),
    ),
    class(
        "PersistentRemappableAction",
        "persistent-remappable-keys",
        Ported(&[ChoiceMap]),
    ),
    class("DivertKeys", "divert-keys", Excluded(DIVERTS)),
    class(
        "DisableKeyboardKeys",
        "disable-keyboard-keys",
        Ported(&[ChoiceMap]),
    ),
    class("ForceSensing", "force-sensing", Ported(&[Range])),
    class("CrownSmooth", "crown-smooth", Ported(&[Toggle])),
    class("DivertCrown", "divert-crown", Excluded(DIVERTS)),
    class("DivertGkeys", "divert-gkeys", Excluded(DIVERTS)),
    class("MKeyLEDs", "m-key-leds", Ported(&[ChoiceMap])),
    class("MRKeyLED", "mr-key-led", Ported(&[Toggle])),
    class("Multiplatform", "multiplatform", Ported(&[Choice])),
    class("DualPlatform", "multiplatform", Ported(&[Choice])),
    class("ChangeHost", "change-host", Ported(&[Choice])),
    class(
        "Gesture2Gestures",
        "gesture2-gestures",
        Ported(&[ChoiceMap]),
    ),
    class("Gesture2Divert", "gesture2-divert", Excluded(DIVERTS)),
    class("Gesture2Params", "gesture2-params", Ported(&[MultiRange])),
    class(
        "AnalogButtonTuning",
        "analog-button-tuning",
        Ported(&[Range]),
    ),
    class("HapticLevel", "haptic-level", Ported(&[Choice, Range])),
    class("PlayHapticWaveForm", "haptic-play", Ported(&[Choice])),
    class("Sidetone", "sidetone", Ported(&[Range])),
    class("Equalizer", "equalizer", Ported(&[MultiRange])),
    class("ADCPower", "adc_power_management", Ported(&[Range])),
    class("HeadsetEcoMode", "headset-eco-mode", Excluded(CENTURION)),
    class(
        "HeadsetDoNotDisturb",
        "headset-do-not-disturb",
        Excluded(CENTURION),
    ),
    class("HeadsetMicMute", "headset-mic-mute", Excluded(CENTURION)),
    class("HeadsetMicSNR", "headset-mic-snr", Excluded(CENTURION)),
    class("HeadsetAINR", "headset-ai-nr", Excluded(CENTURION)),
    class(
        "HeadsetAINRLevel",
        "headset-ai-nr-level",
        Excluded(CENTURION),
    ),
    class("HeadsetSidetone", "headset-sidetone", Excluded(CENTURION)),
    class("HeadsetMicGain", "headset-mic-gain", Excluded(CENTURION)),
    class(
        "HeadsetMixBalance",
        "headset-mix-balance",
        Excluded(CENTURION),
    ),
    class(
        "HeadsetAutoSleep",
        "headset-auto-sleep",
        Excluded(CENTURION),
    ),
    class(
        "HeadsetOnboardEQ",
        "headset-onboard-eq",
        Excluded(CENTURION),
    ),
    class(
        "HeadsetActiveEQPreset",
        "headset-eq-active-preset",
        Excluded(CENTURION),
    ),
    class(
        "HeadsetAdvancedEQ",
        "headset-advanced-eq",
        Excluded(CENTURION),
    ),
    class(
        "HeadsetLEDControl",
        "headset_led_control",
        Excluded(CENTURION),
    ),
    class(
        "HeadsetOnboardEffect",
        "headset-onboard-effect",
        Excluded(CENTURION),
    ),
    class(
        "HeadsetPerZoneLighting",
        "headset_per_zone_lighting",
        Excluded(CENTURION),
    ),
    class(
        "HeadsetSignatureStartupEffect",
        "headset-signature-startup",
        Excluded(CENTURION),
    ),
    class(
        "HeadsetSignatureShutdownEffect",
        "headset-signature-shutdown",
        Excluded(CENTURION),
    ),
    class(
        "HeadsetSignaturePassiveEffect",
        "headset-signature-passive",
        Excluded(CENTURION),
    ),
    class(
        "LogiVoice_nr_State",
        "logivoice-nr-state",
        Excluded(CENTURION),
    ),
    class(
        "LogiVoice_ng_State",
        "logivoice-ng-state",
        Excluded(CENTURION),
    ),
    class(
        "LogiVoice_comp_State",
        "logivoice-comp-state",
        Excluded(CENTURION),
    ),
    class(
        "LogiVoice_deesser_State",
        "logivoice-deesser-state",
        Excluded(CENTURION),
    ),
    class(
        "LogiVoice_depopper_State",
        "logivoice-depopper-state",
        Excluded(CENTURION),
    ),
    class(
        "LogiVoice_limiter_State",
        "logivoice-limiter-state",
        Excluded(CENTURION),
    ),
    class(
        "LogiVoice_hpf_State",
        "logivoice-hpf-state",
        Excluded(CENTURION),
    ),
];

/// The class named `class`, if Solaar has one.
pub fn class_named(class: &str) -> Option<&'static Class> {
    CLASSES.iter().find(|c| c.class == class)
}

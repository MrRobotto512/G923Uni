//! User configuration, stored as `g923uni.toml` next to the executable.
//! A commented default file is written on first run.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const DEFAULT_CONFIG: &str = r#"# G923Uni configuration
# Edit this file and restart G923Uni to apply changes.

[device]
# Part of the wheel's DirectInput product name (case-insensitive).
# Run `g923uni --list` to see the exact names Windows reports.
name_contains = "G923"

[steering]
# Fraction of the wheel's travel (0.0 - 0.5) ignored around center.
deadzone = 0.0
# 1.0 = linear. Above 1.0 makes the center less sensitive.
linearity = 1.0
# Fraction of the wheel's rotation that maps to full stick deflection.
# 1.0 = full lock-to-lock. Use G HUB to set the physical rotation range.
range = 1.0
invert = false

[pedals]
# DirectInput axis for each pedal: x, y, z, rx, ry, rz, slider0, slider1
throttle = "y"
brake = "rz"
clutch = "slider0"
# true if the axis reads maximum when the pedal is released (normal for the G923).
inverted = true
# Where the clutch goes on the virtual controller: "none", "right_stick_y" or "left_stick_y"
clutch_to = "none"
# Pedal travel (0.0 - 0.5) ignored at the top before the trigger starts moving.
deadzone = 0.02

# Xbox button -> list of wheel button numbers (0-based, as `g923uni --monitor` shows them).
# Defaults are for the G923 PlayStation/PC version.
[buttons]
a = [0]        # Cross
b = [2]        # Circle
x = [1]        # Square
y = [3]        # Triangle
rb = [4]       # right paddle
lb = [5]       # left paddle
back = [8]     # Share
start = [9]    # Options
rthumb = [10]  # R3
lthumb = [11]  # L3
guide = [24]   # PS button

# The wheel's D-pad (POV hat) drives the Xbox D-pad.
[dpad]
enabled = true

[ffb]
enabled = true
# Centering spring strength, 0.0 - 1.0. XInput games send no steering force,
# so a light spring keeps the wheel from feeling dead.
spring = 0.35
# Damper (resistance to fast turning), 0.0 - 1.0.
damper = 0.15
# How strongly the game's controller vibration is felt through the wheel, 0.0 - 1.0.
rumble_gain = 0.6
# Overall force-feedback strength, 0.0 - 1.0.
gain = 1.0

[timing]
# Update rate in Hz.
rate_hz = 500

[trueforce]
# Beta. Plays game audio through the wheel's TrueForce channel. Requires G HUB to be closed.
# While it runs, the G923 ignores games' own force feedback, so G923Uni supplies the
# spring, damper and vibration from the [ffb] settings.
enabled = false
# How strongly game audio is felt, 0.0 - 1.0.
audio_gain = 0.5
# Highest audio frequency passed to the wheel, in Hz. Lower = more engine rumble, less hiss.
cutoff_hz = 250.0
# Flip the steering force if the spring pushes away from center instead of toward it.
reverse_force = false
# The wheel's rotation in degrees (the G923 supports up to 900).
range_deg = 900.0
# Keep the game's own force feedback by reading it off the USB bus with USBPcap
# (https://desowin.org/usbpcap/). Needs USBPcap installed and G923Uni running as administrator.
passthrough = true
# Leave empty to look in Program Files.
usbpcap_path = ""
# Strength of the game's effects when rebuilt, 0.0 - 1.0 (1.0 = as the game sent them).
game_force = 1.0
game_spring = 1.0
game_damper = 0.35
game_friction = 0.5

[updates]
# Check GitHub for a new version when the app opens.
check_on_start = true
# Also offer pre-release versions.
include_prereleases = true
"#;

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct Config {
    pub device: Device,
    pub steering: Steering,
    pub pedals: Pedals,
    #[serde(default)]
    pub buttons: BTreeMap<String, Vec<u8>>,
    pub dpad: Dpad,
    pub ffb: Ffb,
    pub timing: Timing,
    #[serde(default)]
    pub trueforce: TrueForceCfg,
    #[serde(default)]
    pub updates: Updates,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct TrueForceCfg {
    pub enabled: bool,
    pub audio_gain: f32,
    pub cutoff_hz: f32,
    pub reverse_force: bool,
    pub range_deg: f32,
    #[serde(default = "yes")]
    pub passthrough: bool,
    #[serde(default)]
    pub usbpcap_path: String,
    #[serde(default = "one")]
    pub game_force: f32,
    #[serde(default = "one")]
    pub game_spring: f32,
    #[serde(default = "damper_default")]
    pub game_damper: f32,
    #[serde(default = "friction_default")]
    pub game_friction: f32,
}

fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.0
}
fn damper_default() -> f32 {
    0.35
}
fn friction_default() -> f32 {
    0.5
}

impl Default for TrueForceCfg {
    fn default() -> Self {
        TrueForceCfg {
            enabled: false,
            audio_gain: 0.5,
            cutoff_hz: 250.0,
            reverse_force: false,
            range_deg: 900.0,
            passthrough: true,
            usbpcap_path: String::new(),
            game_force: 1.0,
            game_spring: 1.0,
            game_damper: 0.35,
            game_friction: 0.5,
        }
    }
}

impl TrueForceCfg {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn params(&self, ffb: &Ffb) -> crate::trueforce::Params {
        crate::trueforce::Params {
            audio_gain: self.audio_gain,
            cutoff_hz: self.cutoff_hz,
            spring: if ffb.enabled { ffb.spring } else { 0.0 },
            damper: if ffb.enabled { ffb.damper } else { 0.0 },
            rumble_gain: ffb.rumble_gain,
            gain: ffb.gain,
            reverse: self.reverse_force,
            range_deg: self.range_deg,
            passthrough: self.passthrough,
            game_gains: crate::ffbtap::Gains {
                force: self.game_force,
                spring: self.game_spring,
                damper: self.game_damper,
                friction: self.game_friction,
            },
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct Updates {
    pub check_on_start: bool,
    pub include_prereleases: bool,
}

impl Default for Updates {
    fn default() -> Self {
        Updates { check_on_start: true, include_prereleases: true }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct Device {
    pub name_contains: String,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct Steering {
    pub deadzone: f32,
    pub linearity: f32,
    pub range: f32,
    pub invert: bool,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct Pedals {
    pub throttle: String,
    pub brake: String,
    pub clutch: String,
    pub inverted: bool,
    pub clutch_to: String,
    pub deadzone: f32,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct Dpad {
    pub enabled: bool,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct Ffb {
    pub enabled: bool,
    pub spring: f32,
    pub damper: f32,
    pub rumble_gain: f32,
    pub gain: f32,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct Timing {
    pub rate_hz: u32,
}

pub fn config_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("g923uni.toml")
}

/// Load the config, writing the default file first if none exists.
pub fn load() -> Result<(Config, PathBuf), String> {
    let path = config_path();
    if !path.exists() {
        std::fs::write(&path, DEFAULT_CONFIG)
            .map_err(|e| format!("could not write default config to {}: {e}", path.display()))?;
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let cfg: Config =
        toml::from_str(&text).map_err(|e| format!("error in {}: {e}", path.display()))?;
    cfg.validate()?;
    Ok((cfg, path))
}

/// Write the config back to disk (comments from the default file are not kept).
pub fn save(cfg: &Config, path: &Path) -> Result<(), String> {
    cfg.validate()?;
    let body = toml::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let text = format!("# G923Uni configuration (saved from the app)\n# Delete this file to get the commented defaults back.\n\n{body}");
    std::fs::write(path, text).map_err(|e| format!("could not save {}: {e}", path.display()))
}

pub fn defaults() -> Config {
    toml::from_str(DEFAULT_CONFIG).expect("default config parses")
}

impl Config {
    pub fn validate(&self) -> Result<(), String> {
        for axis in [&self.pedals.throttle, &self.pedals.brake, &self.pedals.clutch] {
            if crate::wheel::Axis::parse(axis).is_none() {
                return Err(format!("unknown axis \"{axis}\" in [pedals]"));
            }
        }
        if !["none", "right_stick_y", "left_stick_y"].contains(&self.pedals.clutch_to.as_str()) {
            return Err(format!("unknown clutch_to \"{}\"", self.pedals.clutch_to));
        }
        for name in self.buttons.keys() {
            if crate::mapping::xbutton(name).is_none() {
                return Err(format!("unknown Xbox button \"{name}\" in [buttons]"));
            }
        }
        if self.timing.rate_hz == 0 || self.timing.rate_hz > 2000 {
            return Err("rate_hz must be between 1 and 2000".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn default_config_parses() {
        let cfg: super::Config = toml::from_str(super::DEFAULT_CONFIG).unwrap();
        cfg.validate().unwrap();
        assert_eq!(cfg.buttons["a"], vec![0]);
    }

    #[test]
    fn save_roundtrip() {
        let cfg = super::defaults();
        let dir = std::env::temp_dir().join("g923uni_test.toml");
        super::save(&cfg, &dir).unwrap();
        let back: super::Config = toml::from_str(&std::fs::read_to_string(&dir).unwrap()).unwrap();
        assert_eq!(back, cfg);
    }
}

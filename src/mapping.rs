//! Converts a raw wheel state into an Xbox 360 controller report.

use crate::config::Config;
use crate::wheel::{Axis, WheelState, AXIS_MAX};

/// Xbox 360 button bits (same values as XInput / vigem_client::XButtons).
#[allow(non_snake_case)]
pub mod XButtons {
    pub const UP: u16 = 0x0001;
    pub const DOWN: u16 = 0x0002;
    pub const LEFT: u16 = 0x0004;
    pub const RIGHT: u16 = 0x0008;
    pub const START: u16 = 0x0010;
    pub const BACK: u16 = 0x0020;
    pub const LTHUMB: u16 = 0x0040;
    pub const RTHUMB: u16 = 0x0080;
    pub const LB: u16 = 0x0100;
    pub const RB: u16 = 0x0200;
    pub const GUIDE: u16 = 0x0400;
    pub const A: u16 = 0x1000;
    pub const B: u16 = 0x2000;
    pub const X: u16 = 0x4000;
    pub const Y: u16 = 0x8000;
}

/// Platform-independent Xbox 360 report; converted to the ViGEm type in main.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

pub fn xbutton(name: &str) -> Option<u16> {
    Some(match name {
        "a" => XButtons::A,
        "b" => XButtons::B,
        "x" => XButtons::X,
        "y" => XButtons::Y,
        "lb" => XButtons::LB,
        "rb" => XButtons::RB,
        "back" => XButtons::BACK,
        "start" => XButtons::START,
        "lthumb" => XButtons::LTHUMB,
        "rthumb" => XButtons::RTHUMB,
        "guide" => XButtons::GUIDE,
        "up" => XButtons::UP,
        "down" => XButtons::DOWN,
        "left" => XButtons::LEFT,
        "right" => XButtons::RIGHT,
        _ => return None,
    })
}

/// Pre-resolved mapping so the hot loop does no string work.
pub struct Mapper {
    buttons: Vec<(u16, Vec<u8>)>,
    throttle: Axis,
    brake: Axis,
    clutch: Axis,
    cfg: Config,
}

impl Mapper {
    pub fn new(cfg: &Config) -> Self {
        let buttons = cfg
            .buttons
            .iter()
            .map(|(k, v)| (xbutton(k).expect("validated"), v.clone()))
            .collect();
        Mapper {
            buttons,
            throttle: Axis::parse(&cfg.pedals.throttle).expect("validated"),
            brake: Axis::parse(&cfg.pedals.brake).expect("validated"),
            clutch: Axis::parse(&cfg.pedals.clutch).expect("validated"),
            cfg: cfg.clone(),
        }
    }

    pub fn map(&self, s: &WheelState) -> Pad {
        let mut raw: u16 = 0;
        for (bit, srcs) in &self.buttons {
            if srcs.iter().any(|&b| s.button(b)) {
                raw |= bit;
            }
        }
        if self.cfg.dpad.enabled {
            raw |= pov_to_dpad(s.pov[0]);
        }

        let steer = steering(s.axis(Axis::X), &self.cfg);
        let lt = pedal(s.axis(self.brake), &self.cfg);
        let rt = pedal(s.axis(self.throttle), &self.cfg);

        let mut pad = Pad {
            buttons: raw,
            left_trigger: lt,
            right_trigger: rt,
            thumb_lx: steer,
            ..Default::default()
        };
        let clutch = pedal(s.axis(self.clutch), &self.cfg) as i32 * 32767 / 255;
        match self.cfg.pedals.clutch_to.as_str() {
            "right_stick_y" => pad.thumb_ry = clutch as i16,
            "left_stick_y" => pad.thumb_ly = clutch as i16,
            _ => {}
        }
        pad
    }
}

/// Wheel X axis (-AXIS_MAX..AXIS_MAX) to stick X with deadzone, range and curve.
pub fn steering(v: i32, cfg: &Config) -> i16 {
    let st = &cfg.steering;
    let mut x = (v as f32 / AXIS_MAX as f32).clamp(-1.0, 1.0);
    if st.invert {
        x = -x;
    }
    let range = st.range.clamp(0.05, 1.0);
    x = (x / range).clamp(-1.0, 1.0);
    let dz = st.deadzone.clamp(0.0, 0.5) * 2.0;
    let mag = x.abs();
    let mag = if mag <= dz { 0.0 } else { (mag - dz) / (1.0 - dz) };
    let mag = mag.powf(st.linearity.max(0.1));
    (x.signum() * mag * 32767.0).round() as i16
}

/// Pedal axis (-AXIS_MAX..AXIS_MAX) to trigger 0..255.
pub fn pedal(v: i32, cfg: &Config) -> u8 {
    // 0.0 released .. 1.0 fully pressed
    let mut t = (v as f32 + AXIS_MAX as f32) / (2.0 * AXIS_MAX as f32);
    if cfg.pedals.inverted {
        t = 1.0 - t;
    }
    let dz = cfg.pedals.deadzone.clamp(0.0, 0.5);
    let t = if t <= dz { 0.0 } else { (t - dz) / (1.0 - dz) };
    (t.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// POV in hundredths of a degree (0 = up, clockwise); 0xFFFF in the low word = centered.
pub fn pov_to_dpad(pov: u32) -> u16 {
    if pov & 0xFFFF == 0xFFFF {
        return 0;
    }
    let deg = (pov / 100) % 360;
    let mut b = 0;
    if deg >= 293 || deg <= 67 {
        b |= XButtons::UP;
    }
    if (23..=157).contains(&deg) {
        b |= XButtons::RIGHT;
    }
    if (113..=247).contains(&deg) {
        b |= XButtons::DOWN;
    }
    if (203..=337).contains(&deg) {
        b |= XButtons::LEFT;
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, DEFAULT_CONFIG};

    fn cfg() -> Config {
        toml::from_str(DEFAULT_CONFIG).unwrap()
    }

    #[test]
    fn steering_ends_and_center() {
        let c = cfg();
        assert_eq!(steering(0, &c), 0);
        assert_eq!(steering(AXIS_MAX, &c), 32767);
        assert_eq!(steering(-AXIS_MAX, &c), -32767);
    }

    #[test]
    fn inverted_pedals() {
        let c = cfg();
        assert_eq!(pedal(AXIS_MAX, &c), 0); // released
        assert_eq!(pedal(-AXIS_MAX, &c), 255); // floored
    }

    #[test]
    fn pov() {
        assert_eq!(pov_to_dpad(0xFFFF_FFFF), 0);
        assert_eq!(pov_to_dpad(0), XButtons::UP);
        assert_eq!(pov_to_dpad(9000), XButtons::RIGHT);
        assert_eq!(pov_to_dpad(4500), XButtons::UP | XButtons::RIGHT);
        assert_eq!(pov_to_dpad(27000), XButtons::LEFT);
    }
}

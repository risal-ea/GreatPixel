use serde::{Deserialize, Serialize};

/// 8-bit straight-alpha RGBA color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);
    pub const BLACK: Rgba = Rgba::rgb(0, 0, 0);
    pub const WHITE: Rgba = Rgba::rgb(255, 255, 255);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::new(r, g, b, 255)
    }

    pub fn is_transparent(self) -> bool {
        self.a == 0
    }

    /// All fully transparent colors compare equal after normalizing.
    pub fn normalized(self) -> Self {
        if self.a == 0 { Self::TRANSPARENT } else { self }
    }

    /// Parses `#rgb`, `#rrggbb` or `#rrggbbaa` (the `#` is optional).
    pub fn from_hex(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('#');
        let byte = |i: usize| u8::from_str_radix(s.get(i..i + 2)?, 16).ok();
        match s.len() {
            3 => {
                let n = |i: usize| u8::from_str_radix(s.get(i..i + 1)?, 16).ok().map(|v| v * 17);
                Some(Self::rgb(n(0)?, n(1)?, n(2)?))
            }
            6 => Some(Self::rgb(byte(0)?, byte(2)?, byte(4)?)),
            8 => Some(Self::new(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
            _ => None,
        }
    }

    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }

    /// Source-over compositing of `self` onto `dst`, with an extra layer opacity (0..=1).
    pub fn over(self, dst: Rgba, opacity: f32) -> Rgba {
        let sa = (self.a as f32 / 255.0) * opacity.clamp(0.0, 1.0);
        if sa <= 0.0 {
            return dst;
        }
        let da = dst.a as f32 / 255.0;
        let oa = sa + da * (1.0 - sa);
        if oa <= 0.0 {
            return Rgba::TRANSPARENT;
        }
        let ch = |s: u8, d: u8| {
            let v = (s as f32 * sa + d as f32 * da * (1.0 - sa)) / oa;
            v.round().clamp(0.0, 255.0) as u8
        };
        Rgba::new(ch(self.r, dst.r), ch(self.g, dst.g), ch(self.b, dst.b), (oa * 255.0).round() as u8)
    }

    /// Squared distance in RGBA space; used for nearest-palette lookups.
    pub fn dist2(self, o: Rgba) -> u32 {
        let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2) as u32;
        d(self.r, o.r) + d(self.g, o.g) + d(self.b, o.b) + d(self.a, o.a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        assert_eq!(Rgba::from_hex("#ff8000"), Some(Rgba::rgb(255, 128, 0)));
        assert_eq!(Rgba::from_hex("f80"), Some(Rgba::rgb(255, 136, 0)));
        assert_eq!(Rgba::from_hex("11223344").unwrap().to_hex(), "#11223344");
        assert_eq!(Rgba::from_hex("zz0000"), None);
    }

    #[test]
    fn over_opaque_replaces() {
        assert_eq!(Rgba::rgb(1, 2, 3).over(Rgba::WHITE, 1.0), Rgba::rgb(1, 2, 3));
        assert_eq!(Rgba::TRANSPARENT.over(Rgba::WHITE, 1.0), Rgba::WHITE);
    }
}

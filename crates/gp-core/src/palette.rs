use crate::color::Rgba;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Palette {
    pub colors: Vec<Rgba>,
}

#[derive(Debug, thiserror::Error)]
pub enum PaletteError {
    #[error("unsupported palette format (use .gpl or .hex)")]
    UnsupportedFormat,
    #[error("palette has no colors")]
    Empty,
    #[error("bad color on line {0}")]
    BadLine(usize),
}

/// GreatPixel's built-in 32-color default: hue ramps for characters, nature and UI.
const DEFAULT_HEX: [&str; 32] = [
    "#000000", "#1a1423", "#3d2c4e", "#6b5b7b", "#a39bb0", "#d9d4df", "#ffffff", "#5c2a1e",
    "#9e3b2a", "#d9572e", "#f28c3a", "#f7c66b", "#fbefb5", "#6e4a2e", "#a8754a", "#d9a578",
    "#1f3d2b", "#2f6b3a", "#4fa04a", "#97d160", "#1c2a52", "#28508f", "#3b8fd1", "#7cd0f0",
    "#3e1f4f", "#7a2f7d", "#c24f9e", "#f28fb8", "#8a1c2b", "#e0283c", "#ffd23f", "#2ee8b6",
];

impl Default for Palette {
    fn default() -> Self {
        Self { colors: DEFAULT_HEX.iter().filter_map(|h| Rgba::from_hex(h)).collect() }
    }
}

impl Palette {
    pub fn index_of(&self, c: Rgba) -> Option<usize> {
        self.colors.iter().position(|&p| p == c)
    }

    pub fn nearest(&self, c: Rgba) -> Option<usize> {
        self.colors.iter().enumerate().min_by_key(|(_, p)| p.dist2(c)).map(|(i, _)| i)
    }

    /// Parses a palette file by extension: GIMP `.gpl` or Lospec-style `.hex`.
    pub fn parse(file_name: &str, text: &str) -> Result<Palette, PaletteError> {
        let lower = file_name.to_ascii_lowercase();
        let colors = if lower.ends_with(".gpl") {
            parse_gpl(text)?
        } else if lower.ends_with(".hex") || lower.ends_with(".txt") {
            parse_hex(text)?
        } else {
            return Err(PaletteError::UnsupportedFormat);
        };
        if colors.is_empty() {
            return Err(PaletteError::Empty);
        }
        Ok(Palette { colors })
    }

    pub fn to_gpl(&self, name: &str) -> String {
        let mut s = format!("GIMP Palette\nName: {name}\nColumns: 8\n#\n");
        for c in &self.colors {
            s.push_str(&format!("{:3} {:3} {:3}\t{}\n", c.r, c.g, c.b, c.to_hex()));
        }
        s
    }
}

fn parse_hex(text: &str) -> Result<Vec<Rgba>, PaletteError> {
    text.lines()
        .enumerate()
        .map(|(i, l)| (i, l.trim()))
        .filter(|(_, l)| !l.is_empty() && !l.starts_with(';') && !l.starts_with("//"))
        .map(|(i, l)| Rgba::from_hex(l).ok_or(PaletteError::BadLine(i + 1)))
        .collect()
}

fn parse_gpl(text: &str) -> Result<Vec<Rgba>, PaletteError> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with("GIMP") || l.contains(':') && !l.starts_with(char::is_numeric) {
            continue;
        }
        let mut nums = l.split_whitespace().take(3).map(|v| v.parse::<u8>());
        match (nums.next(), nums.next(), nums.next()) {
            (Some(Ok(r)), Some(Ok(g)), Some(Ok(b))) => out.push(Rgba::rgb(r, g, b)),
            _ => return Err(PaletteError::BadLine(i + 1)),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpl_round_trip() {
        let p = Palette::default();
        let parsed = Palette::parse("x.gpl", &p.to_gpl("Default")).unwrap();
        assert_eq!(parsed, p);
    }

    #[test]
    fn hex_file() {
        let p = Palette::parse("p.hex", "ff0000\n00ff00\n\n0000ff\n").unwrap();
        assert_eq!(p.colors.len(), 3);
        assert!(Palette::parse("p.hex", "nothex").is_err());
        assert!(Palette::parse("p.png", "").is_err());
    }
}

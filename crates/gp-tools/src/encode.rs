//! Text encoding of pixels for language models: one character per pixel, indexing a legend.
//! `.` is transparent. A 64×64 sprite is ~4K characters, which models read and write reliably.

use gp_core::{Palette, PixelBuffer, Rect, Rgba};

pub const TRANSPARENT: char = '.';
const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ!#$%&*+/:;<=>?@^_~";

/// Maps characters to colors: the document palette first, then any extra colors found.
#[derive(Clone, Debug, PartialEq)]
pub struct Legend {
    colors: Vec<Rgba>,
}

impl Legend {
    pub fn from_palette(p: &Palette) -> Self {
        Self { colors: p.colors.iter().copied().take(ALPHABET.len()).collect() }
    }

    /// Palette plus colors present in `rect` of `buf` that the palette lacks (until the alphabet runs out).
    pub fn for_region(p: &Palette, buf: &PixelBuffer, rect: Rect) -> Self {
        let mut l = Self::from_palette(p);
        for c in buf.copy_rect(rect) {
            if !c.is_transparent() && !l.colors.contains(&c) && l.colors.len() < ALPHABET.len() {
                l.colors.push(c);
            }
        }
        l
    }

    pub fn char_for(&self, c: Rgba) -> char {
        if c.is_transparent() {
            return TRANSPARENT;
        }
        let i = self.colors.iter().position(|&p| p == c).unwrap_or_else(|| {
            // Out of characters: fall back to the nearest legend color.
            self.colors.iter().enumerate().min_by_key(|(_, p)| p.dist2(c)).map_or(0, |(i, _)| i)
        });
        ALPHABET[i] as char
    }

    /// `None` for transparent, `Some(color)` otherwise; errors on characters outside the legend.
    pub fn color_for(&self, ch: char) -> Result<Option<Rgba>, char> {
        if ch == TRANSPARENT {
            return Ok(None);
        }
        let i = ALPHABET.iter().position(|&a| a as char == ch).ok_or(ch)?;
        self.colors.get(i).copied().map(Some).ok_or(ch)
    }

    /// Human/LLM readable legend, e.g. `. = transparent, 0 = #000000, 1 = #ffffff`.
    pub fn describe(&self) -> String {
        let mut s = format!("{TRANSPARENT} = transparent");
        for (i, c) in self.colors.iter().enumerate() {
            s.push_str(&format!(", {} = {}", ALPHABET[i] as char, c.to_hex()));
        }
        s
    }
}

/// Rows of characters for `rect` of `buf`.
pub fn encode(buf: &PixelBuffer, rect: Rect, legend: &Legend) -> Vec<String> {
    (rect.y..rect.bottom())
        .map(|y| (rect.x..rect.right()).map(|x| legend.char_for(buf.get(x as i32, y as i32).unwrap_or_default())).collect())
        .collect()
}

/// Decodes rows placed at (`x`, `y`) into pixels. `.` becomes transparent when `erase` is set,
/// otherwise it leaves the pixel untouched.
pub fn decode(rows: &[String], x: i32, y: i32, legend: &Legend, erase: bool) -> Result<Vec<(i32, i32, Rgba)>, String> {
    let mut out = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        for (c, ch) in row.chars().enumerate() {
            match legend.color_for(ch) {
                Ok(Some(color)) => out.push((x + c as i32, y + r as i32, color)),
                Ok(None) if erase => out.push((x + c as i32, y + r as i32, Rgba::TRANSPARENT)),
                Ok(None) => {}
                Err(bad) => return Err(format!("row {r}, column {c}: '{bad}' is not in the legend ({})", legend.describe())),
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_with_extra_colors() {
        let palette = Palette { colors: vec![Rgba::BLACK] };
        let mut b = PixelBuffer::new(3, 2);
        b.set(0, 0, Rgba::BLACK);
        b.set(2, 1, Rgba::rgb(1, 2, 3));
        let legend = Legend::for_region(&palette, &b, b.bounds());
        let rows = encode(&b, b.bounds(), &legend);
        assert_eq!(rows, vec!["0..", "..1"]);
        let mut c = PixelBuffer::new(3, 2);
        for (x, y, col) in decode(&rows, 0, 0, &legend, true).unwrap() {
            c.set(x, y, col);
        }
        assert_eq!(b, c);
    }

    #[test]
    fn unknown_char_is_reported() {
        let legend = Legend::from_palette(&Palette { colors: vec![Rgba::BLACK] });
        let err = decode(&["0z".into()], 0, 0, &legend, false).unwrap_err();
        assert!(err.contains("'z'"), "{err}");
    }

    #[test]
    fn dots_skip_unless_erasing() {
        let legend = Legend::from_palette(&Palette::default());
        assert!(decode(&[".".into()], 0, 0, &legend, false).unwrap().is_empty());
        assert_eq!(decode(&[".".into()], 0, 0, &legend, true).unwrap().len(), 1);
    }
}

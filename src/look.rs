//! Colors and text settings. Colors are 0xRRGGBB.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Colors {
    pub paper: u32,
    pub text: u32,
    pub accent: u32,
}

const fn colors(paper: u32, text: u32, accent: u32) -> Colors {
    Colors { paper, text, accent }
}

/// Data files from before the settings panel refer to the first three by name.
pub const THEMES: [(&str, Colors); 8] = [
    ("Vàng", colors(0xFFF3B8, 0x3A2F0B, 0x6B5500)),
    ("Sáng", colors(0xFFFFFF, 0x1F1F1F, 0x1F5FBF)),
    ("Tối", colors(0x2A2A2A, 0xF2F2F2, 0xF2C94C)),
    ("Hồng", colors(0xFFE0E6, 0x43121F, 0xA3244A)),
    ("Xanh lá", colors(0xDDF3DC, 0x12331A, 0x22693A)),
    ("Xanh dương", colors(0xDCEBFA, 0x0F2A45, 0x1D5A9C)),
    ("Tím", colors(0xEBE2FA, 0x2B1A4A, 0x6239A8)),
    ("Cam", colors(0xFFE3C7, 0x40210A, 0x9A4300)),
];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum TextSize {
    Small,
    Medium,
    Large,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub colors: Colors,
    pub size: TextSize,
    /// Done tasks in handwriting
    pub hand: bool,
    /// Percent, 60 to 100
    pub opacity: u8,
}

impl Default for Look {
    fn default() -> Look {
        Look { colors: THEMES[0].1, size: TextSize::Medium, hand: true, opacity: 100 }
    }
}

pub struct Palette {
    pub paper: u32,
    pub text: u32,
    pub accent: u32,
    pub on_accent: u32,
    pub muted: u32,
    pub line: u32,
    /// Behind past days and commands
    pub band: u32,
    pub late: u32,
}

pub fn palette(c: Colors) -> Palette {
    let (light, dark) = (0xFFFFFF, 0x1A1A1A);
    Palette {
        paper: c.paper,
        text: c.text,
        accent: c.accent,
        on_accent: if contrast(light, c.accent) > contrast(dark, c.accent) { light } else { dark },
        muted: mix(c.paper, c.text, 0.78),
        line: mix(c.paper, c.text, 0.18),
        band: mix(c.paper, c.text, 0.09),
        late: if luminance(c.paper) < 0.2 { 0xFF9A8A } else { 0xA31D16 },
    }
}

/// What makes these colors hard to read, if anything.
pub fn warning(c: Colors) -> Option<&'static str> {
    if contrast(c.paper, c.text) < 4.5 {
        Some("Chữ khó đọc trên nền này")
    } else if contrast(c.paper, c.accent) < 3.0 {
        Some("Màu nhấn quá gần màu giấy")
    } else {
        None
    }
}

fn channels(c: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| (c >> shift & 0xFF) as f32)
}

fn mix(a: u32, b: u32, part: f32) -> u32 {
    let (a, b) = (channels(a), channels(b));
    (0..3).fold(0, |c, i| c << 8 | (a[i] + (b[i] - a[i]) * part).round() as u32)
}

/// WCAG relative luminance
fn luminance(c: u32) -> f32 {
    let [r, g, b] = channels(c).map(|v| {
        let v = v / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_are_readable() {
        assert!((contrast(0, 0xFFFFFF) - 21.0).abs() < 0.01);
        for (name, c) in THEMES {
            let p = palette(c);
            assert_eq!(warning(c), None, "{name}");
            for (a, b) in [(p.paper, p.muted), (p.band, p.muted), (p.band, p.late), (p.accent, p.on_accent)] {
                assert!(contrast(a, b) >= 4.5, "{name}: {a:06X} {b:06X}");
            }
        }
    }

    #[test]
    fn warns_about_unreadable_colors() {
        assert!(warning(colors(0xFFFFFF, 0x999999, 0)).unwrap().starts_with("Chữ"));
        assert!(warning(colors(0xFFFFFF, 0, 0xFFFF00)).unwrap().starts_with("Màu nhấn"));
    }
}

//! Colours and the fixed theme palettes (studio/common.py PALETTES, studio/hydrogen.py PALETTE).

/// An 8-bit RGBA colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    pub const TRANSPARENT: Rgba = Rgba([0, 0, 0, 0]);

    pub const fn rgb(red: u8, green: u8, blue: u8) -> Rgba {
        Rgba([red, green, blue, 255])
    }

    pub const fn new(red: u8, green: u8, blue: u8, alpha: u8) -> Rgba {
        Rgba([red, green, blue, alpha])
    }

    /// `#rrggbb` (compile-time palette entries).
    pub const fn hex(text: &str) -> Rgba {
        let bytes = text.as_bytes();
        assert!(bytes.len() == 7 && bytes[0] == b'#', "palette colours are #rrggbb");
        Rgba([hex_byte(bytes[1], bytes[2]), hex_byte(bytes[3], bytes[4]), hex_byte(bytes[5], bytes[6]), 255])
    }

    pub const fn red(self) -> u8 {
        self.0[0]
    }
    pub const fn green(self) -> u8 {
        self.0[1]
    }
    pub const fn blue(self) -> u8 {
        self.0[2]
    }
    pub const fn alpha(self) -> u8 {
        self.0[3]
    }
    pub const fn rgb_array(self) -> [u8; 3] {
        [self.0[0], self.0[1], self.0[2]]
    }

    /// `#rrggbb` (alpha is left out, like the Python palette strings).
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0[0], self.0[1], self.0[2])
    }

    pub fn with_alpha(self, alpha: u8) -> Rgba {
        Rgba([self.0[0], self.0[1], self.0[2], alpha])
    }

    /// Pillow `ImageColor.getrgb` for the forms the studio stores: `#rgb`, `#rgba`, `#rrggbb`,
    /// `#rrggbbaa`, `rgb(r, g, b)` and `rgba(r, g, b, a)`. Colour names are not used by projects.
    pub fn parse(text: &str) -> Option<Rgba> {
        let text = text.trim();
        if let Some(hex) = text.strip_prefix('#') {
            if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            let nibble = |index: usize| u8::from_str_radix(&hex[index..=index], 16).ok().map(|value| value * 17);
            let byte = |index: usize| u8::from_str_radix(&hex[index..index + 2], 16).ok();
            return match hex.len() {
                3 => Some(Rgba([nibble(0)?, nibble(1)?, nibble(2)?, 255])),
                4 => Some(Rgba([nibble(0)?, nibble(1)?, nibble(2)?, nibble(3)?])),
                6 => Some(Rgba([byte(0)?, byte(2)?, byte(4)?, 255])),
                8 => Some(Rgba([byte(0)?, byte(2)?, byte(4)?, byte(6)?])),
                _ => None,
            };
        }
        let lower = text.to_ascii_lowercase();
        let (inner, count) = if let Some(rest) = lower.strip_prefix("rgba(") {
            (rest.strip_suffix(')')?, 4)
        } else {
            (lower.strip_prefix("rgb(")?.strip_suffix(')')?, 3)
        };
        let parts: Vec<u8> = inner.split(',').map(|part| part.trim().parse::<u8>().ok()).collect::<Option<_>>()?;
        match (parts.as_slice(), count) {
            ([red, green, blue], 3) => Some(Rgba([*red, *green, *blue, 255])),
            ([red, green, blue, alpha], 4) => Some(Rgba([*red, *green, *blue, *alpha])),
            _ => None,
        }
    }
}

const fn hex_digit(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => panic!("not a hex digit"),
    }
}

const fn hex_byte(high: u8, low: u8) -> u8 {
    hex_digit(high) * 16 + hex_digit(low)
}

/// A theme's fixed colours. Entries a theme does not define are `None`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub background: Rgba,
    pub cover_start: Rgba,
    pub cover_middle: Rgba,
    pub cover_end: Rgba,
    pub cover_ring: Rgba,
    pub cover_text: Rgba,
    pub cover_border: Option<Rgba>,
    pub title: Rgba,
    pub artist: Option<Rgba>,
    pub album: Option<Rgba>,
    pub muted: Rgba,
    pub empty: Rgba,
    pub progress: Rgba,
    pub active_text: Rgba,
    pub idle_text: Rgba,
    pub active_translation: Option<Rgba>,
    pub idle_translation: Option<Rgba>,
}

const HYDROGEN_WHITE: Rgba = Rgba::hex("#eff1f3");

/// hydrogen.PALETTE (also used by center-record).
pub const HYDROGEN: Palette = Palette {
    background: Rgba::hex("#14283b"),
    cover_start: Rgba::rgb(8, 20, 35),
    cover_middle: Rgba::rgb(31, 58, 78),
    cover_end: Rgba::rgb(89, 70, 54),
    cover_ring: Rgba::new(239, 241, 243, 100),
    cover_text: HYDROGEN_WHITE,
    cover_border: None,
    title: HYDROGEN_WHITE,
    artist: None,
    album: None,
    muted: Rgba::hex("#c4ced5"),
    empty: Rgba::hex("#becbd5"),
    progress: HYDROGEN_WHITE,
    active_text: Rgba::hex("#111820"),
    idle_text: HYDROGEN_WHITE,
    active_translation: None,
    idle_translation: None,
};

pub const VINYL: Palette = Palette {
    background: Rgba::hex("#102553"),
    cover_start: Rgba::rgb(30, 55, 101),
    cover_middle: Rgba::rgb(156, 85, 75),
    cover_end: Rgba::rgb(228, 196, 156),
    cover_ring: Rgba::new(255, 244, 224, 165),
    cover_text: Rgba::hex("#fff7e9"),
    cover_border: None,
    title: Rgba::hex("#fffaf4"),
    artist: Some(Rgba::hex("#d7e2f4")),
    album: Some(Rgba::hex("#c7d7f2")),
    muted: Rgba::hex("#c7d5ed"),
    empty: Rgba::hex("#d7e4f2"),
    progress: Rgba::hex("#f2d99f"),
    active_text: Rgba::hex("#fffaf4"),
    idle_text: Rgba::hex("#c9d5e7"),
    active_translation: Some(Rgba::hex("#f0e3cf")),
    idle_translation: Some(Rgba::hex("#b9cbe1")),
};

pub const FLOW: Palette = Palette {
    background: Rgba::hex("#493b46"),
    cover_start: Rgba::rgb(85, 58, 80),
    cover_middle: Rgba::rgb(152, 103, 125),
    cover_end: Rgba::rgb(208, 161, 155),
    cover_ring: Rgba::new(255, 245, 238, 128),
    cover_text: Rgba::hex("#fff6f0"),
    cover_border: Some(Rgba::hex("#e8d4d8")),
    title: Rgba::hex("#fff8f4"),
    artist: Some(Rgba::hex("#e0d2d1")),
    album: Some(Rgba::hex("#e7d9d4")),
    muted: Rgba::hex("#e0d3d4"),
    empty: Rgba::hex("#e1d6d6"),
    progress: Rgba::hex("#fff8f3"),
    active_text: Rgba::hex("#fffaf7"),
    idle_text: Rgba::hex("#c8b9bd"),
    active_translation: Some(Rgba::hex("#ded1d3")),
    idle_translation: Some(Rgba::hex("#a99ba1")),
};

/// PALETTES[theme]: the portrait themes draw their own colours and borrow the vinyl ones.
pub fn palette(theme: &str) -> &'static Palette {
    match theme {
        "center-record" | "hydrogen-player" => &HYDROGEN,
        "vinyl-player" | "immersive-lyrics" | "turntable-player" => &VINYL,
        _ => &FLOW,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pillow_colour_forms() {
        assert_eq!(Rgba::parse("#14283B"), Some(Rgba::rgb(0x14, 0x28, 0x3b)));
        assert_eq!(Rgba::parse("#fff"), Some(Rgba::rgb(255, 255, 255)));
        assert_eq!(Rgba::parse("#ff000080"), Some(Rgba::new(255, 0, 0, 128)));
        assert_eq!(Rgba::parse("rgb(1, 2, 3)"), Some(Rgba::rgb(1, 2, 3)));
        assert_eq!(Rgba::parse("#12345"), None);
        assert_eq!(Rgba::parse("#gggggg"), None);
        assert_eq!(Rgba::hex("#c4ced5").to_hex(), "#c4ced5");
    }

    #[test]
    fn portrait_themes_borrow_vinyl_colours() {
        assert_eq!(palette("turntable-player"), &VINYL);
        assert_eq!(palette("center-record"), &HYDROGEN);
        assert_eq!(palette("flow-player").cover_border, Some(Rgba::hex("#e8d4d8")));
    }
}

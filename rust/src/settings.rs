//! The `<Coords>` settings block: the values, their canonical names and
//! order (which is also the order they are written to the file), parsing
//! from text and formatting back to text.

use crate::offsets::DEFAULT_FONT;
use crate::parse::{fmt_hex8, ieq, parse_bool, parse_color, parse_sint, parse_uint};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VAlign {
    Bottom,
    Top,
    Center,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HAlign {
    Center,
    Left,
    Right,
}

impl VAlign {
    pub fn name(self) -> &'static str {
        match self {
            VAlign::Bottom => "bottom",
            VAlign::Top => "top",
            VAlign::Center => "center",
        }
    }
    fn parse(s: &[u8]) -> Option<VAlign> {
        [VAlign::Bottom, VAlign::Top, VAlign::Center]
            .into_iter()
            .find(|v| ieq(s, v.name().as_bytes()))
    }
}

impl HAlign {
    pub fn name(self) -> &'static str {
        match self {
            HAlign::Center => "center",
            HAlign::Left => "left",
            HAlign::Right => "right",
        }
    }
    fn parse(s: &[u8]) -> Option<HAlign> {
        [HAlign::Center, HAlign::Left, HAlign::Right]
            .into_iter()
            .find(|v| ieq(s, v.name().as_bytes()))
    }
}

/// Canonical setting names, in file order. The index into this array is the
/// setting's id everywhere else.
pub const KEYS: [&str; 15] = [
    "Enabled",
    "Font",
    "FontSize",
    "TextColor",
    "BackgroundColor",
    "X",
    "Y",
    "VAlign",
    "HAlign",
    "HideOnMap",
    "FollowOnMap",
    "MapX",
    "MapY",
    "MapW",
    "MapH",
];

pub const K_ENABLED: usize = 0;
pub const K_FONT: usize = 1;
pub const K_FONTSIZE: usize = 2;
pub const K_TEXTCOLOR: usize = 3;
pub const K_BGCOLOR: usize = 4;
pub const K_X: usize = 5;
pub const K_Y: usize = 6;
pub const K_VALIGN: usize = 7;
pub const K_HALIGN: usize = 8;
pub const K_HIDEONMAP: usize = 9;
pub const K_FOLLOWONMAP: usize = 10;
pub const K_MAPX: usize = 11;
pub const K_MAPY: usize = 12;
pub const K_MAPW: usize = 13;
pub const K_MAPH: usize = 14;

pub const MIN_FONT_SIZE: u32 = 1;
pub const MAX_FONT_SIZE: u32 = 72;
pub const MAX_FONT_NAME: usize = 63;

/// Screen rect of the 512 px map image inside the game's map window
/// (`MapX/MapY/MapW/MapH`), as calibrated by `coords mapcal`. Width or
/// height <= 0 means "not calibrated".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct MapRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl MapRect {
    pub fn is_calibrated(&self) -> bool {
        self.w > 0 && self.h > 0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Coords {
    pub enabled: bool,
    /// `None` = the engine default (Consolas).
    pub font: Option<String>,
    pub font_size: u32,
    pub text_color: u32,
    pub bg_color: u32,
    /// Signed offsets in UI units from the HAlign / VAlign edge.
    pub x: i32,
    pub y: i32,
    pub valign: VAlign,
    pub halign: HAlign,
    pub hide_on_map: bool,
    pub follow_on_map: bool,
    pub map_rect: MapRect,
}

impl Default for Coords {
    fn default() -> Self {
        Coords {
            enabled: false,
            font: None,
            font_size: 12,
            text_color: 0xffff_ffff,
            bg_color: 0xa020_2020,
            x: 0,
            y: 0,
            valign: VAlign::Bottom,
            halign: HAlign::Center,
            hide_on_map: true,
            follow_on_map: true,
            map_rect: MapRect::default(),
        }
    }
}

/// Why a value was rejected.
#[derive(Debug, PartialEq, Eq)]
pub struct BadValue;

impl Coords {
    /// Setting id for a name (case-insensitive), or None.
    pub fn find_key(name: &[u8]) -> Option<usize> {
        KEYS.iter().position(|k| ieq(name, k.as_bytes()))
    }

    pub fn font_name(&self) -> &str {
        self.font.as_deref().unwrap_or(DEFAULT_FONT)
    }

    /// Apply `value` to setting `idx`. Invalid values leave the setting as
    /// it was.
    pub fn set(&mut self, idx: usize, value: &[u8]) -> Result<(), BadValue> {
        match idx {
            K_ENABLED => self.enabled = parse_bool(value).ok_or(BadValue)?,
            K_FONT => {
                if value.is_empty() || value == DEFAULT_FONT.as_bytes() {
                    self.font = None; // the engine default; keeps file round trips exact
                } else if value.len() <= MAX_FONT_NAME
                    && value.iter().all(|c| (0x20..=0x7e).contains(c))
                {
                    self.font = Some(String::from_utf8(value.to_vec()).unwrap());
                } else {
                    return Err(BadValue);
                }
            }
            K_FONTSIZE => {
                let v = parse_uint(value).ok_or(BadValue)?;
                if !(MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&v) {
                    return Err(BadValue);
                }
                self.font_size = v;
            }
            K_TEXTCOLOR => self.text_color = parse_color(value).ok_or(BadValue)?,
            K_BGCOLOR => self.bg_color = parse_color(value).ok_or(BadValue)?,
            K_X => self.x = parse_sint(value).ok_or(BadValue)?,
            K_Y => self.y = parse_sint(value).ok_or(BadValue)?,
            K_VALIGN => self.valign = VAlign::parse(value).ok_or(BadValue)?,
            K_HALIGN => self.halign = HAlign::parse(value).ok_or(BadValue)?,
            K_HIDEONMAP => self.hide_on_map = parse_bool(value).ok_or(BadValue)?,
            K_FOLLOWONMAP => self.follow_on_map = parse_bool(value).ok_or(BadValue)?,
            K_MAPX => self.map_rect.x = parse_sint(value).ok_or(BadValue)?,
            K_MAPY => self.map_rect.y = parse_sint(value).ok_or(BadValue)?,
            K_MAPW => self.map_rect.w = parse_sint(value).ok_or(BadValue)?,
            K_MAPH => self.map_rect.h = parse_sint(value).ok_or(BadValue)?,
            _ => return Err(BadValue),
        }
        Ok(())
    }

    /// The setting as text: what the command shows and what the file holds.
    pub fn format(&self, idx: usize) -> String {
        let b = |v: bool| if v { "true" } else { "false" }.to_string();
        match idx {
            K_ENABLED => b(self.enabled),
            K_FONT => self.font_name().to_string(),
            K_FONTSIZE => self.font_size.to_string(),
            K_TEXTCOLOR => fmt_hex8(self.text_color),
            K_BGCOLOR => fmt_hex8(self.bg_color),
            K_X => self.x.to_string(),
            K_Y => self.y.to_string(),
            K_VALIGN => self.valign.name().to_string(),
            K_HALIGN => self.halign.name().to_string(),
            K_HIDEONMAP => b(self.hide_on_map),
            K_FOLLOWONMAP => b(self.follow_on_map),
            K_MAPX => self.map_rect.x.to_string(),
            K_MAPY => self.map_rect.y.to_string(),
            K_MAPW => self.map_rect.w.to_string(),
            K_MAPH => self.map_rect.h.to_string(),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_documented_file() {
        let c = Coords::default();
        let expect = [
            "false",
            "Consolas",
            "12",
            "#FFFFFFFF",
            "#A0202020",
            "0",
            "0",
            "bottom",
            "center",
            "true",
            "true",
            "0",
            "0",
            "0",
            "0",
        ];
        for (i, e) in expect.iter().enumerate() {
            assert_eq!(c.format(i), *e, "{}", KEYS[i]);
        }
        assert!(!c.map_rect.is_calibrated());
    }

    #[test]
    fn keys_are_case_insensitive_and_complete() {
        assert_eq!(Coords::find_key(b"enabled"), Some(K_ENABLED));
        assert_eq!(Coords::find_key(b"BACKGROUNDCOLOR"), Some(K_BGCOLOR));
        assert_eq!(Coords::find_key(b"maph"), Some(K_MAPH));
        assert_eq!(Coords::find_key(b"nope"), None);
        for (i, k) in KEYS.iter().enumerate() {
            assert_eq!(Coords::find_key(k.as_bytes()), Some(i));
        }
    }

    #[test]
    fn set_then_format_round_trips() {
        let mut c = Coords::default();
        let values: [&[u8]; 15] = [
            b"true",
            b"Arial",
            b"14",
            b"#80FF00FF",
            b"#00000000",
            b"-10",
            b"25",
            b"top",
            b"right",
            b"false",
            b"off",
            b"100",
            b"50",
            b"1024",
            b"1024",
        ];
        let shown = [
            "true",
            "Arial",
            "14",
            "#80FF00FF",
            "#00000000",
            "-10",
            "25",
            "top",
            "right",
            "false",
            "false",
            "100",
            "50",
            "1024",
            "1024",
        ];
        for (i, v) in values.iter().enumerate() {
            c.set(i, v)
                .unwrap_or_else(|_| panic!("{} rejected", KEYS[i]));
            assert_eq!(c.format(i), shown[i], "{}", KEYS[i]);
        }
        assert!(c.map_rect.is_calibrated());
        // and a second settings object fed the formatted text equals the first
        let mut d = Coords::default();
        for i in 0..KEYS.len() {
            d.set(i, c.format(i).as_bytes()).unwrap();
        }
        assert_eq!(c, d);
    }

    #[test]
    fn invalid_values_are_rejected_and_leave_state() {
        let mut c = Coords::default();
        assert_eq!(c.set(K_FONTSIZE, b"0"), Err(BadValue));
        assert_eq!(c.set(K_FONTSIZE, b"73"), Err(BadValue));
        assert_eq!(c.set(K_FONTSIZE, b"-5"), Err(BadValue));
        assert_eq!(c.font_size, 12);
        assert_eq!(c.set(K_TEXTCOLOR, b"red"), Err(BadValue));
        assert_eq!(c.set(K_VALIGN, b"middle"), Err(BadValue));
        assert_eq!(c.set(K_HALIGN, b"bottom"), Err(BadValue));
        assert_eq!(c.set(K_ENABLED, b"maybe"), Err(BadValue));
        assert_eq!(c.set(K_X, b"16384"), Err(BadValue));
        assert_eq!(c.set(K_FONT, b"bad\x01font"), Err(BadValue));
        assert_eq!(c.set(K_FONT, &[b'a'; 64]), Err(BadValue));
        assert_eq!(c.set(99, b"x"), Err(BadValue));
        assert_eq!(c, Coords::default());
    }

    #[test]
    fn font_edge_cases() {
        let mut c = Coords::default();
        c.set(K_FONT, &[b'a'; 63]).unwrap();
        assert_eq!(c.font.as_ref().unwrap().len(), 63);
        c.set(K_FONT, b"").unwrap();
        assert_eq!(c.font, None);
        assert_eq!(c.font_name(), "Consolas");
        c.set(K_FONT, b"Consolas").unwrap();
        assert_eq!(c.font, None, "naming the default is the default");
    }

    #[test]
    fn alignment_names_round_trip() {
        for v in [VAlign::Bottom, VAlign::Top, VAlign::Center] {
            assert_eq!(VAlign::parse(v.name().to_uppercase().as_bytes()), Some(v));
        }
        for h in [HAlign::Center, HAlign::Left, HAlign::Right] {
            assert_eq!(HAlign::parse(h.name().as_bytes()), Some(h));
        }
    }
}

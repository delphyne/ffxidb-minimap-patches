//! The patch's settings blocks (`<Coords>`, `<Track>`, `<Icons>` and `<Full>`): the values, their
//! canonical names and order (which is also the order they are written to
//! the file), parsing from text and formatting back to text. [`Block`] is
//! what the file reader/writer and the commands need from each.

use crate::offsets::DEFAULT_FONT;
use crate::parse::{
    fmt_hex8, fmt_hundredths, ieq, parse_bool, parse_color, parse_hex, parse_hundredths,
    parse_sint, parse_uint,
};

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

/// A nested settings block: `<NAME><Key>value</Key>...</NAME>`.
pub trait Block {
    /// The element name (compared case-insensitively on load).
    const NAME: &'static str;
    /// Canonical key names in file order; the index is the key id.
    const KEYS: &'static [&'static str];
    fn set(&mut self, idx: usize, value: &[u8]) -> Result<(), BadValue>;
    fn format(&self, idx: usize) -> String;
    /// A bare text child of the block itself (`<Coords>true</Coords>`, the
    /// pre-block flat key). Ignored unless a block overrides it.
    fn set_legacy_text(&mut self, _value: &[u8]) {}

    /// Key id for a name (case-insensitive), or None.
    fn key(name: &[u8]) -> Option<usize> {
        Self::KEYS.iter().position(|k| ieq(name, k.as_bytes()))
    }
}

impl Coords {
    /// Setting id for a name (case-insensitive), or None.
    pub fn find_key(name: &[u8]) -> Option<usize> {
        <Coords as Block>::key(name)
    }

    pub fn font_name(&self) -> &str {
        self.font.as_deref().unwrap_or(DEFAULT_FONT)
    }
}

impl Block for Coords {
    const NAME: &'static str = "Coords";
    const KEYS: &'static [&'static str] = &KEYS;

    fn set_legacy_text(&mut self, value: &[u8]) {
        let _ = self.set(K_ENABLED, value);
    }

    /// Apply `value` to setting `idx`. Invalid values leave the setting as
    /// it was.
    fn set(&mut self, idx: usize, value: &[u8]) -> Result<(), BadValue> {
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
    fn format(&self, idx: usize) -> String {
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

// ---------------------------------------------------------------------------
// <Track>: the wide-scan tracking marker on the minimap

pub const TRACK_KEYS: [&str; 3] = ["Enabled", "Color", "Size"];
pub const T_ENABLED: usize = 0;
pub const T_COLOR: usize = 1;
pub const T_SIZE: usize = 2;

/// Arm half-length limits, minimap units (the frame is 248 units across).
pub const MIN_TRACK_SIZE: u32 = 2;
pub const MAX_TRACK_SIZE: u32 = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub enabled: bool,
    /// ARGB of the plus; its alpha is also the outline's.
    pub color: u32,
    /// Arm half-length in minimap units.
    pub size: u32,
}

impl Default for Track {
    fn default() -> Self {
        Track {
            enabled: false,
            color: 0xffff_2020,
            size: 8,
        }
    }
}

impl Track {
    pub fn find_key(name: &[u8]) -> Option<usize> {
        <Track as Block>::key(name)
    }
}

impl Block for Track {
    const NAME: &'static str = "Track";
    const KEYS: &'static [&'static str] = &TRACK_KEYS;

    fn set(&mut self, idx: usize, value: &[u8]) -> Result<(), BadValue> {
        match idx {
            T_ENABLED => self.enabled = parse_bool(value).ok_or(BadValue)?,
            T_COLOR => self.color = parse_color(value).ok_or(BadValue)?,
            T_SIZE => {
                let v = parse_uint(value).ok_or(BadValue)?;
                if !(MIN_TRACK_SIZE..=MAX_TRACK_SIZE).contains(&v) {
                    return Err(BadValue);
                }
                self.size = v;
            }
            _ => return Err(BadValue),
        }
        Ok(())
    }

    fn format(&self, idx: usize) -> String {
        match idx {
            T_ENABLED => if self.enabled { "true" } else { "false" }.to_string(),
            T_COLOR => fmt_hex8(self.color),
            T_SIZE => self.size.to_string(),
            _ => String::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// <Icons>: the game's map points of interest on the minimap

pub const ICONS_KEYS: [&str; 9] = [
    "Enabled",
    "Size",
    "ShowLocked",
    "ShowExits",
    "Style",
    "Opacity",
    "Blink",
    "ZoomCurve",
    "ShrinkCurve",
];
pub const I_ENABLED: usize = 0;
pub const I_SIZE: usize = 1;
pub const I_SHOWLOCKED: usize = 2;
pub const I_SHOWEXITS: usize = 3;
pub const I_STYLE: usize = 4;
pub const I_OPACITY: usize = 5;
pub const I_BLINK: usize = 6;
pub const I_ZOOM_CURVE: usize = 7;
pub const I_SHRINK_CURVE: usize = 8;
/// The largest `ZoomCurve` or `ShrinkCurve`, hundredths (4: icons grow
/// with the fourth power of the zoom).
pub const MAX_ZOOM_CURVE: u32 = 400;

/// What the icons are drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconStyle {
    /// The client's own icon art, borrowed from its UI sprites; falls back
    /// to the glyphs when the client build is not matched.
    Game,
    /// The patch's glyphs.
    Glyph,
}

impl IconStyle {
    pub fn name(self) -> &'static str {
        match self {
            IconStyle::Game => "game",
            IconStyle::Glyph => "glyph",
        }
    }
    fn parse(s: &[u8]) -> Option<IconStyle> {
        [IconStyle::Game, IconStyle::Glyph]
            .into_iter()
            .find(|v| ieq(s, v.name().as_bytes()))
    }
}

/// Glyph half-size limits, minimap units.
pub const MIN_ICON_SIZE: u32 = 2;
pub const MAX_ICON_SIZE: u32 = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icons {
    pub enabled: bool,
    /// Glyph half-size in minimap units.
    pub size: u32,
    /// Draw points the game shows as unavailable (unregistered home points,
    /// unread guides), dimmed; off hides them.
    pub show_locked: bool,
    /// Draw zone lines and floor changes.
    pub show_exits: bool,
    pub style: IconStyle,
    /// 0..100, the icons' opacity.
    pub opacity: u32,
    /// Blink the locked points, as the game's map does.
    pub blink: bool,
    /// How the size follows the zoom: icons are `size × (zoom /
    /// reference) ^ curve`, the curve in hundredths (75 = 0.75, 0 = the
    /// size at every zoom); the reference is the stock zoom 1.0 on the
    /// minimap and the fit zoom on the full map. `zoom_curve` applies
    /// zoomed in past the reference, `shrink_curve` zoomed out of it
    /// (gentler, so the icons stay visible on a zoomed-out map).
    pub zoom_curve: u32,
    pub shrink_curve: u32,
}

impl Default for Icons {
    fn default() -> Self {
        Icons {
            enabled: false,
            size: 5,
            show_locked: true,
            show_exits: true,
            style: IconStyle::Game,
            opacity: 100,
            blink: true,
            zoom_curve: 75,
            shrink_curve: 35,
        }
    }
}

impl Icons {
    pub fn find_key(name: &[u8]) -> Option<usize> {
        <Icons as Block>::key(name)
    }
}

impl Block for Icons {
    const NAME: &'static str = "Icons";
    const KEYS: &'static [&'static str] = &ICONS_KEYS;

    fn set(&mut self, idx: usize, value: &[u8]) -> Result<(), BadValue> {
        match idx {
            I_ENABLED => self.enabled = parse_bool(value).ok_or(BadValue)?,
            I_SIZE => {
                let v = parse_uint(value).ok_or(BadValue)?;
                if !(MIN_ICON_SIZE..=MAX_ICON_SIZE).contains(&v) {
                    return Err(BadValue);
                }
                self.size = v;
            }
            I_SHOWLOCKED => self.show_locked = parse_bool(value).ok_or(BadValue)?,
            I_SHOWEXITS => self.show_exits = parse_bool(value).ok_or(BadValue)?,
            I_STYLE => self.style = IconStyle::parse(value).ok_or(BadValue)?,
            I_OPACITY => {
                let v = parse_uint(value).ok_or(BadValue)?;
                if v > 100 {
                    return Err(BadValue);
                }
                self.opacity = v;
            }
            I_BLINK => self.blink = parse_bool(value).ok_or(BadValue)?,
            I_ZOOM_CURVE | I_SHRINK_CURVE => {
                let v = parse_hundredths(value).ok_or(BadValue)?;
                if v > MAX_ZOOM_CURVE {
                    return Err(BadValue);
                }
                if idx == I_ZOOM_CURVE {
                    self.zoom_curve = v;
                } else {
                    self.shrink_curve = v;
                }
            }
            _ => return Err(BadValue),
        }
        Ok(())
    }

    fn format(&self, idx: usize) -> String {
        let b = |v: bool| if v { "true" } else { "false" }.to_string();
        match idx {
            I_ENABLED => b(self.enabled),
            I_SIZE => self.size.to_string(),
            I_SHOWLOCKED => b(self.show_locked),
            I_SHOWEXITS => b(self.show_exits),
            I_STYLE => self.style.name().to_string(),
            I_OPACITY => self.opacity.to_string(),
            I_BLINK => b(self.blink),
            I_ZOOM_CURVE => fmt_hundredths(self.zoom_curve),
            I_SHRINK_CURVE => fmt_hundredths(self.shrink_curve),
            _ => String::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// <Full>: the full-screen map

pub const FULL_KEYS: [&str; 8] = [
    "Zoom",
    "CloseKey",
    "CancelButton",
    "Opacity",
    "HoldButton",
    "IconSize",
    "Mask",
    "MovingOpacity",
];
pub const F_ZOOM: usize = 0;
pub const F_CLOSE_KEY: usize = 1;
pub const F_CANCEL_BUTTON: usize = 2;
pub const F_OPACITY: usize = 3;
pub const F_HOLD_BUTTON: usize = 4;
pub const F_ICON_SIZE: usize = 5;
pub const F_MASK: usize = 6;
pub const F_MOVING_OPACITY: usize = 7;
/// The `Mask` limits, hundredths of the screen height: 0.05 to 4.
pub const MIN_MASK: u32 = 5;
pub const MAX_MASK: u32 = 400;

/// The zoom the full-screen map opens with, screen px per map px, as a
/// percentage of the fit (0 = fit the whole map), and the key that closes
/// it (a DirectInput key code; 0 = none, default Escape), and the gamepad
/// button that closes it (a raw XInput button, a `pad::XINPUT_BUTTONS`
/// mask by name like `HoldButton`, 0 = `none`; `full pad` prints the
/// names as they are pressed), and the
/// opacity of the full map while the player stands still, as a percentage
/// (100 by default; `None` = `minimap`: whatever the minimap's own
/// `Opacity` is at the time), and the raw
/// XInput button the sticks pan and zoom the map behind (a
/// `pad::XINPUT_BUTTONS` mask, 0 = `none`: the sticks always do; the
/// right bumper by default), and the points of interest's size on the
/// full map (what `<Icons>` `Size` is on the minimap, the same units and
/// limits), and the mask: the side of the square the map is seen
/// through, as a fraction of the screen's height in hundredths (100 = the
/// full height, 50 = half of it, centred either way), apart from the zoom,
/// and the opacity while the player is moving, a percentage (50 by
/// default; the map fades between the two over `full::FADE_MS`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Full {
    pub zoom: u32,
    pub close_key: u32,
    pub cancel_button: u16,
    pub opacity: Option<u32>,
    pub hold_button: u16,
    pub icon_size: u32,
    pub mask: u32,
    pub moving_opacity: u32,
}

impl Default for Full {
    fn default() -> Self {
        Full {
            zoom: 0,
            close_key: crate::offsets::windower::DIK_ESCAPE,
            cancel_button: 0,
            opacity: Some(100),
            hold_button: crate::offsets::pad::DEFAULT_HOLD_BUTTON,
            icon_size: Icons::default().size,
            mask: 100,
            moving_opacity: 50,
        }
    }
}

impl Full {
    pub fn find_key(name: &[u8]) -> Option<usize> {
        <Full as Block>::key(name)
    }
}

impl Block for Full {
    const NAME: &'static str = "Full";
    const KEYS: &'static [&'static str] = &FULL_KEYS;

    fn set(&mut self, idx: usize, value: &[u8]) -> Result<(), BadValue> {
        match idx {
            F_ZOOM => {
                let v = parse_uint(value).ok_or(BadValue)?;
                if v > 10_000 {
                    return Err(BadValue);
                }
                self.zoom = v;
            }
            F_CLOSE_KEY => {
                // decimal, or the `0x..` form `full keys` prints
                let v = if value.len() >= 2 && value[0] == b'0' && (value[1] | 0x20) == b'x' {
                    parse_hex(&value[2..])
                } else {
                    parse_uint(value)
                }
                .ok_or(BadValue)?;
                if v > 0xff {
                    return Err(BadValue);
                }
                self.close_key = v;
            }
            F_CANCEL_BUTTON => {
                self.cancel_button = crate::pad::xinput_button(value).ok_or(BadValue)?;
            }
            F_OPACITY => {
                let lower = value.to_ascii_lowercase();
                self.opacity = if lower == b"minimap" {
                    None
                } else {
                    let v = parse_uint(value).ok_or(BadValue)?;
                    if v > 100 {
                        return Err(BadValue);
                    }
                    Some(v)
                };
            }
            F_HOLD_BUTTON => {
                self.hold_button = crate::pad::xinput_button(value).ok_or(BadValue)?;
            }
            F_ICON_SIZE => {
                let v = parse_uint(value).ok_or(BadValue)?;
                if !(MIN_ICON_SIZE..=MAX_ICON_SIZE).contains(&v) {
                    return Err(BadValue);
                }
                self.icon_size = v;
            }
            F_MASK => {
                let v = parse_hundredths(value).ok_or(BadValue)?;
                if !(MIN_MASK..=MAX_MASK).contains(&v) {
                    return Err(BadValue);
                }
                self.mask = v;
            }
            F_MOVING_OPACITY => {
                let v = parse_uint(value).ok_or(BadValue)?;
                if v > 100 {
                    return Err(BadValue);
                }
                self.moving_opacity = v;
            }
            _ => return Err(BadValue),
        }
        Ok(())
    }

    fn format(&self, idx: usize) -> String {
        match idx {
            F_ZOOM => self.zoom.to_string(),
            F_CLOSE_KEY => self.close_key.to_string(),
            F_CANCEL_BUTTON => crate::pad::xinput_button_name(self.cancel_button),
            F_OPACITY => match self.opacity {
                None => "minimap".to_string(),
                Some(v) => v.to_string(),
            },
            F_HOLD_BUTTON => crate::pad::xinput_button_name(self.hold_button),
            F_ICON_SIZE => self.icon_size.to_string(),
            F_MASK => fmt_hundredths(self.mask),
            F_MOVING_OPACITY => self.moving_opacity.to_string(),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_defaults_keys_and_round_trip() {
        let t = Track::default();
        assert_eq!(t.format(T_ENABLED), "false");
        assert_eq!(t.format(T_COLOR), "#FFFF2020");
        assert_eq!(t.format(T_SIZE), "8");
        assert_eq!(<Track as Block>::NAME, "Track");
        assert_eq!(Track::find_key(b"color"), Some(T_COLOR));
        assert_eq!(Track::find_key(b"SIZE"), Some(T_SIZE));
        assert_eq!(Track::find_key(b"font"), None);
        let mut u = Track::default();
        u.set(T_ENABLED, b"on").unwrap();
        u.set(T_COLOR, b"80FF00").unwrap();
        u.set(T_SIZE, b"12").unwrap();
        assert_eq!(
            u,
            Track {
                enabled: true,
                color: 0xff80_ff00,
                size: 12
            }
        );
        let mut v = Track::default();
        for i in 0..TRACK_KEYS.len() {
            v.set(i, u.format(i).as_bytes()).unwrap();
        }
        assert_eq!(u, v);
    }

    #[test]
    fn track_rejects_bad_values() {
        let mut t = Track::default();
        assert_eq!(t.set(T_SIZE, b"1"), Err(BadValue));
        assert_eq!(t.set(T_SIZE, b"65"), Err(BadValue));
        assert_eq!(t.set(T_SIZE, b"-8"), Err(BadValue));
        assert_eq!(t.set(T_COLOR, b"red"), Err(BadValue));
        assert_eq!(t.set(T_ENABLED, b"maybe"), Err(BadValue));
        assert_eq!(t.set(7, b"1"), Err(BadValue));
        assert_eq!(t, Track::default());
        t.set_legacy_text(b"true");
        assert_eq!(t, Track::default(), "no legacy form for this block");
    }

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

    #[test]
    fn icons_defaults_keys_and_round_trip() {
        let i = Icons::default();
        assert!(!i.enabled && i.show_locked && i.show_exits && i.blink);
        assert_eq!(i.size, 5);
        assert_eq!(<Icons as Block>::NAME, "Icons");
        assert_eq!(Icons::find_key(b"showlocked"), Some(I_SHOWLOCKED));
        assert_eq!(Icons::find_key(b"SIZE"), Some(I_SIZE));
        assert_eq!(Icons::find_key(b"color"), None);
        let mut u = Icons::default();
        u.set(I_ENABLED, b"true").unwrap();
        u.set(I_SIZE, b"12").unwrap();
        u.set(I_SHOWLOCKED, b"false").unwrap();
        u.set(I_SHOWEXITS, b"off").unwrap();
        u.set(I_STYLE, b"GLYPH").unwrap();
        u.set(I_OPACITY, b"70").unwrap();
        u.set(I_BLINK, b"off").unwrap();
        u.set(I_ZOOM_CURVE, b"1.5").unwrap();
        u.set(I_SHRINK_CURVE, b"0.5").unwrap();
        assert_eq!(
            u,
            Icons {
                enabled: true,
                size: 12,
                show_locked: false,
                show_exits: false,
                style: IconStyle::Glyph,
                opacity: 70,
                blink: false,
                zoom_curve: 150,
                shrink_curve: 50,
            }
        );
        assert_eq!(i.zoom_curve, 75);
        assert_eq!(i.shrink_curve, 35);
        assert_eq!(i.format(I_ZOOM_CURVE), "0.75");
        assert_eq!(i.format(I_SHRINK_CURVE), "0.35");
        assert_eq!(Icons::find_key(b"zoomcurve"), Some(I_ZOOM_CURVE));
        assert_eq!(Icons::find_key(b"shrinkcurve"), Some(I_SHRINK_CURVE));
        assert!(u.set(I_SHRINK_CURVE, b"4.01").is_err());
        let mut v = Icons::default();
        for k in 0..ICONS_KEYS.len() {
            v.set(k, u.format(k).as_bytes()).unwrap();
        }
        assert_eq!(v, u);
    }

    #[test]
    fn icons_reject_bad_values() {
        let mut i = Icons::default();
        assert!(i.set(I_SIZE, b"1").is_err());
        assert!(i.set(I_SIZE, b"33").is_err());
        assert!(i.set(I_SIZE, b"big").is_err());
        assert!(i.set(I_ENABLED, b"maybe").is_err());
        assert!(i.set(I_STYLE, b"png").is_err());
        assert!(i.set(I_OPACITY, b"101").is_err());
        assert!(i.set(I_ZOOM_CURVE, b"4.01").is_err());
        assert!(i.set(I_ZOOM_CURVE, b"-1").is_err());
        assert!(i.set(I_ZOOM_CURVE, b"curve").is_err());
        assert!(i.set(9, b"x").is_err());
        assert_eq!(i, Icons::default());
    }

    #[test]
    fn full_block() {
        let mut f = Full::default();
        assert_eq!(f.zoom, 0);
        assert_eq!(Full::find_key(b"ZOOM"), Some(F_ZOOM));
        assert_eq!(Full::find_key(b"size"), None);
        f.set(F_ZOOM, b"250").unwrap();
        assert_eq!(f.format(F_ZOOM), "250");
        assert!(f.set(F_ZOOM, b"10001").is_err());
        assert!(f.set(F_ZOOM, b"x").is_err());
        assert!(f.set(8, b"1").is_err());
        assert_eq!(f.zoom, 250);
        assert_eq!(f.close_key, 1, "Escape by default");
        assert_eq!(Full::find_key(b"closekey"), Some(F_CLOSE_KEY));
        f.set(F_CLOSE_KEY, b"0").unwrap();
        assert_eq!(f.format(F_CLOSE_KEY), "0");
        assert!(f.set(F_CLOSE_KEY, b"256").is_err());
        f.set(F_CLOSE_KEY, b"0x01").unwrap();
        assert_eq!(f.close_key, 1, "the form `full keys` prints");
        f.set(F_CLOSE_KEY, b"0X3b").unwrap();
        assert_eq!(f.close_key, 0x3b);
        assert!(f.set(F_CLOSE_KEY, b"0x").is_err());
        assert!(f.set(F_CLOSE_KEY, b"0x100").is_err());
        assert!(f.set(F_CLOSE_KEY, b"0xzz").is_err());
        assert_eq!(f.format(F_CANCEL_BUTTON), "none");
        f.set(F_CANCEL_BUTTON, b"B").unwrap();
        assert_eq!(f.cancel_button, 0x2000, "the same names as the hold button");
        assert_eq!(f.format(F_CANCEL_BUTTON), "b");
        assert!(
            f.set(F_CANCEL_BUTTON, b"9").is_err(),
            "the old bit-index form"
        );
        assert!(f.set(F_CANCEL_BUTTON, b"lt").is_err());
        assert_eq!(f.cancel_button, 0x2000, "a bad value leaves it alone");
        f.set(F_CANCEL_BUTTON, b"None").unwrap();
        assert_eq!(f.cancel_button, 0);
        assert_eq!(f.opacity, Some(100), "opaque while standing by default");
        assert_eq!(f.format(F_OPACITY), "100");
        assert_eq!(Full::find_key(b"opacity"), Some(F_OPACITY));
        f.set(F_OPACITY, b"60").unwrap();
        assert_eq!(f.opacity, Some(60));
        assert_eq!(f.format(F_OPACITY), "60");
        assert!(f.set(F_OPACITY, b"101").is_err());
        assert!(f.set(F_OPACITY, b"-1").is_err());
        assert_eq!(f.opacity, Some(60), "a bad value leaves it alone");
        f.set(F_OPACITY, b"Minimap").unwrap();
        assert_eq!(f.opacity, None);
        assert_eq!(f.format(F_OPACITY), "minimap");
        assert_eq!(f.moving_opacity, 50, "half strength on the move by default");
        assert_eq!(f.format(F_MOVING_OPACITY), "50");
        assert_eq!(Full::find_key(b"movingopacity"), Some(F_MOVING_OPACITY));
        f.set(F_MOVING_OPACITY, b"0").unwrap();
        assert_eq!(f.moving_opacity, 0);
        f.set(F_MOVING_OPACITY, b"100").unwrap();
        assert!(f.set(F_MOVING_OPACITY, b"101").is_err());
        assert!(f.set(F_MOVING_OPACITY, b"minimap").is_err());
        assert_eq!(f.moving_opacity, 100, "a bad value leaves it alone");
        assert_eq!(f.hold_button, 0x0200, "the right bumper by default");
        assert_eq!(f.format(F_HOLD_BUTTON), "rb");
        assert_eq!(Full::find_key(b"holdbutton"), Some(F_HOLD_BUTTON));
        f.set(F_HOLD_BUTTON, b"LB").unwrap();
        assert_eq!(f.hold_button, 0x0100);
        assert!(f.set(F_HOLD_BUTTON, b"lt").is_err());
        assert!(f.set(F_HOLD_BUTTON, b"0x200").is_err());
        assert_eq!(f.hold_button, 0x0100, "a bad value leaves it alone");
        f.set(F_HOLD_BUTTON, b"none").unwrap();
        assert_eq!(f.hold_button, 0);
        assert_eq!(f.format(F_HOLD_BUTTON), "none");
        assert_eq!(f.icon_size, 5, "the minimap's default");
        assert_eq!(Full::find_key(b"iconsize"), Some(F_ICON_SIZE));
        f.set(F_ICON_SIZE, b"12").unwrap();
        assert_eq!(f.format(F_ICON_SIZE), "12");
        assert!(f.set(F_ICON_SIZE, b"1").is_err());
        assert!(f.set(F_ICON_SIZE, b"33").is_err());
        assert_eq!(f.icon_size, 12);
        assert_eq!(f.mask, 100, "the whole height by default");
        assert_eq!(f.format(F_MASK), "1");
        assert_eq!(Full::find_key(b"mask"), Some(F_MASK));
        f.set(F_MASK, b".5").unwrap();
        assert_eq!(f.mask, 50);
        assert_eq!(f.format(F_MASK), "0.5");
        assert!(f.set(F_MASK, b"0").is_err());
        assert!(f.set(F_MASK, b"4.01").is_err());
        assert!(f.set(F_MASK, b"half").is_err());
        assert_eq!(f.mask, 50);
        // the block round-trips through its own text
        let mut g = Full::default();
        f.set(F_OPACITY, b"0").unwrap();
        for i in 0..FULL_KEYS.len() {
            g.set(i, f.format(i).as_bytes()).unwrap();
        }
        assert_eq!(g, f);
    }
}

//! `//ffxidb square|sq`, `//ffxidb coords|co ...` and `//ffxidb track|tr
//! ...`, reached from the stock dispatcher's unknown-command fallthrough. Returns whether the command was
//! ours; the shim then takes the dispatcher's success exit or runs the stock
//! "unknown subcommand" path.

use crate::full;
use crate::grid::cell_origin;
use crate::host::{Diag, Host};
use crate::mapcal::{Outcome, Sample};
use crate::overlay::Overlay;
use crate::parse::{ieq, parse_bool, parse_cell, parse_hex, parse_uint};
use crate::settings::{
    Block, Coords, Full, Icons, Track, FULL_KEYS, F_HOLD_BUTTON, F_ZOOM, ICONS_KEYS, I_ENABLED,
    KEYS, TRACK_KEYS, T_ENABLED,
};

/// Longest joined value accepted (the cave's buffer size, kept for parity).
pub const MAX_VALUE_LEN: usize = 78;

pub const MSG_HEADER: &str = "FFXIDB coords:";
pub const MSG_UNKNOWN: &str = "FFXIDB: unknown coords setting. Settings: enabled, font, fontsize, textcolor, backgroundcolor, x, y, valign, halign, hideonmap, followonmap, mapx, mapy, mapw, maph; or 'mapcal [<L-N>|reset]'.";
pub const MSG_BAD: &str = "FFXIDB: invalid value for that coords setting.";
pub const MSG_HOOK_ON: &str = "FFXIDB: coords drawn by the cave (hook on).";
pub const MSG_HOOK_OFF: &str = "FFXIDB: coords drawn by the engine (hook off).";
pub const MSG_MEM_ARMED: &str = "FFXIDB: coords mem armed; open the map and wait.";
pub const MSG_WATCH_ON: &str = "FFXIDB: coords watch on: open the map, pan, zoom, close it. Log: C:\\ffxidb_watch.txt. 'coords watch' again to stop.";
pub const MSG_WATCH_OFF: &str = "FFXIDB: coords watch off.";
pub const MSG_CAL1: &str = "FFXIDB: mapcal point 1 taken. Hover a second point (another cell corner or your marker) and run mapcal again.";
pub const MSG_CAL_CLOSE: &str = "FFXIDB: mapcal points too close or reversed; use points at least one cell apart in both directions.";
pub const MSG_CAL_RESET: &str = "FFXIDB: mapcal reset.";
pub const MSG_CAL_BAD: &str = "FFXIDB: mapcal usage: 'coords mapcal' with the pointer on your own marker, or 'coords mapcal <L-N>' with it on the top-left corner of that grid cell.";
pub const MSG_CAL_DONE: &str = "FFXIDB: mapcal done, map image rect (MapX MapY MapW MapH): ";
pub const MSG_TRACK_HEADER: &str = "FFXIDB track (wide-scan marker):";
pub const MSG_TRACK_UNKNOWN: &str = "FFXIDB: track usage: 'track' lists, 'track on|off' toggles, 'track <setting> [<value>]' with enabled, color, size; 'track debug'.";
pub const MSG_TRACK_BAD: &str = "FFXIDB: invalid value for that track setting.";
pub const MSG_ICONS_HEADER: &str = "FFXIDB icons (map points of interest):";
pub const MSG_ICONS_UNKNOWN: &str = "FFXIDB: icons usage: 'icons' lists, 'icons on|off' toggles, 'icons <setting> [<value>]' with enabled, size, showlocked, showexits, style, opacity, blink, zoomcurve, shrinkcurve; 'icons debug'.";
pub const MSG_ICONS_BAD: &str = "FFXIDB: invalid value for that icons setting.";
pub const MSG_FULL_UNKNOWN: &str = "FFXIDB: full usage: 'full' toggles, 'full on|off', 'full zoom <percent of fit>' (saved), 'full closekey <DirectInput key code, decimal or 0x.., 0 = none>' (saved; 1 = Escape), 'full cancelbutton <xinput button|none>' (saved; closes the map, the same names as holdbutton), 'full opacity <percent|minimap>' (saved; while standing still, 100 by default), 'full movingopacity <percent>' (saved; while walking, 50 by default; the map fades between the two over half a second), 'full holdbutton <xinput button|none>' (saved; the sticks pan and zoom only while it is held, rb by default), 'full iconsize <2..32>' (saved; the points of interest's size on the full map), 'full mask <0.05..4>' (saved; the side of the square the map is seen through, as a fraction of the screen height, 1 = the whole height), 'full pad' (print button presses), 'full zoom+|zoom-', 'full center' (the map), 'full player', 'full keys' (print key events), 'full debug'.";
pub const MSG_KEYS_ON: &str =
    "FFXIDB: printing key events (code, down/up, flags); 'full keys' again to stop.";
pub const MSG_KEYS_OFF: &str = "FFXIDB: key events no longer printed.";
pub const MSG_PAD_ON: &str = "FFXIDB: printing gamepad buttons as you press them (XInput names); note your cancel button, then 'full cancelbutton <name>'. 'full pad' again to stop.";
pub const MSG_PAD_OFF: &str = "FFXIDB: gamepad buttons no longer printed.";
pub const MSG_FULL_BAD: &str = "FFXIDB: invalid value for that full setting.";
pub const MSG_NO_MAP: &str = "FFXIDB: there is no map for this area.";
pub const MSG_NO_ART: &str = "FFXIDB: square frame art is not built into ffxidb_rs.dll (build it with FFXIDB_ART_DIR); the frame stays round.";

/// Tokens after the setting name, joined with single spaces and capped.
fn join_value(tokens: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if i > 0 {
            out.push(b' ');
        }
        out.extend_from_slice(t);
    }
    out.truncate(MAX_VALUE_LEN);
    out
}

/// `//ffxidb version`: which build of ffxidb_rs.dll the game is running,
/// so a rebuilt DLL that was not picked up by `//reload ffxidb` is told
/// from one that was.
pub fn version_line() -> String {
    format!(
        "FFXIDB: ffxidb_rs.dll {} (api {}).",
        crate::BUILD_STAMP,
        crate::api::API_VERSION
    )
}

impl Overlay {
    /// Handle `tokens` (token 0 is the sub-command; the `ffxidb` word is
    /// already stripped). Returns true when the command was ours.
    pub fn handle_command(&mut self, host: &mut impl Host, tokens: &[Vec<u8>]) -> bool {
        let Some(cmd) = tokens.first() else {
            return false;
        };
        if ieq(cmd, b"square") || ieq(cmd, b"sq") {
            let on = !host.square_flag();
            host.set_square_flag(on);
            host.settings_set_bool("Square", on);
            if on && !host.square_art_ready() {
                host.print(MSG_NO_ART);
            }
            return true;
        }
        if ieq(cmd, b"track") || ieq(cmd, b"tr") {
            self.track_command(host, &tokens[1..]);
            return true;
        }
        if ieq(cmd, b"icons") || ieq(cmd, b"ic") {
            self.icons_command(host, &tokens[1..]);
            return true;
        }
        if ieq(cmd, b"full") || ieq(cmd, b"fs") {
            self.full_command(host, &tokens[1..]);
            return true;
        }
        if ieq(cmd, b"stock") {
            host.diagnostic(Diag::Stock, &*self);
            return true;
        }
        if ieq(cmd, b"version") || ieq(cmd, b"ver") {
            host.print(&version_line());
            return true;
        }
        if !(ieq(cmd, b"coords") || ieq(cmd, b"co")) {
            return false;
        }

        if tokens.len() <= 1 {
            host.print(MSG_HEADER);
            for i in 0..KEYS.len() {
                self.show_line(host, i);
            }
            return true;
        }

        let name = &tokens[1];
        if let Some(idx) = Coords::find_key(name) {
            if tokens.len() > 2 {
                let value = join_value(&tokens[2..]);
                if self.coords.set(idx, &value).is_err() {
                    host.print(MSG_BAD);
                    return true;
                }
                host.el_apply_style(&self.style());
                host.save_settings();
            }
            self.show_line(host, idx);
            return true;
        }

        let lower = name.to_ascii_lowercase();
        match lower.as_slice() {
            b"mapcal" => self.mapcal(host, &tokens[2..]),
            b"debug" => host.diagnostic(Diag::Debug, &*self),
            b"hook" => {
                if tokens.len() > 2 {
                    match parse_bool(&join_value(&tokens[2..])) {
                        Some(v) => self.hook_on = v,
                        None => {
                            host.print(MSG_BAD);
                            return true;
                        }
                    }
                } else {
                    self.hook_on = !self.hook_on;
                }
                host.print(if self.hook_on {
                    MSG_HOOK_ON
                } else {
                    MSG_HOOK_OFF
                });
            }
            b"mem" => {
                if tokens.len() <= 2 {
                    host.diagnostic(Diag::MemNow, &*self);
                } else {
                    let arg = join_value(&tokens[2..]);
                    if arg.starts_with(b"#") || arg.starts_with(b"0x") {
                        match parse_hex(&arg) {
                            Some(a) => host.diagnostic(Diag::MemAt(a), &*self),
                            None => host.print(MSG_BAD),
                        }
                    } else {
                        match parse_uint(&arg) {
                            Some(n) if n > 0 => {
                                self.mem_delay = n;
                                host.print(MSG_MEM_ARMED);
                            }
                            _ => host.print(MSG_BAD),
                        }
                    }
                }
            }
            b"find" => host.diagnostic(Diag::Find, &*self),
            b"ptrs" => {
                if tokens.len() <= 2 {
                    host.print(MSG_BAD);
                } else {
                    match parse_hex(&join_value(&tokens[2..])) {
                        Some(a) => host.diagnostic(Diag::Ptrs(a), &*self),
                        None => host.print(MSG_BAD),
                    }
                }
            }
            b"dumpimg" => host.diagnostic(Diag::DumpImg, &*self),
            b"watch" => {
                self.watch = !self.watch;
                if self.watch {
                    host.diagnostic(Diag::WatchStart, &*self);
                    host.print(MSG_WATCH_ON);
                } else {
                    host.diagnostic(Diag::WatchStop, &*self);
                    host.print(MSG_WATCH_OFF);
                }
            }
            _ => host.print(MSG_UNKNOWN),
        }
        true
    }

    fn show_line(&self, host: &mut impl Host, idx: usize) {
        host.print(&format!("  {}: {}", KEYS[idx], self.coords.format(idx)));
    }

    fn show_track_line(&self, host: &mut impl Host, idx: usize) {
        host.print(&format!(
            "  {}: {}",
            TRACK_KEYS[idx],
            self.track.format(idx)
        ));
    }

    /// `track [on|off | <setting> [<value>] | debug]`
    fn track_command(&mut self, host: &mut impl Host, args: &[Vec<u8>]) {
        let Some(name) = args.first() else {
            host.print(MSG_TRACK_HEADER);
            for i in 0..TRACK_KEYS.len() {
                self.show_track_line(host, i);
            }
            return;
        };
        if let Some(on) = parse_bool(name) {
            self.track.enabled = on;
            host.save_settings();
            self.show_track_line(host, T_ENABLED);
            return;
        }
        if let Some(idx) = Track::find_key(name) {
            if args.len() > 1 {
                if self.track.set(idx, &join_value(&args[1..])).is_err() {
                    host.print(MSG_TRACK_BAD);
                    return;
                }
                host.save_settings();
            }
            self.show_track_line(host, idx);
            return;
        }
        if ieq(name, b"debug") {
            host.diagnostic(Diag::Track, &*self);
            return;
        }
        host.print(MSG_TRACK_UNKNOWN);
    }

    fn show_icons_line(&self, host: &mut impl Host, idx: usize) {
        host.print(&format!(
            "  {}: {}",
            ICONS_KEYS[idx],
            self.icons.format(idx)
        ));
    }

    /// `icons [on|off | <setting> [<value>] | debug]`
    fn icons_command(&mut self, host: &mut impl Host, args: &[Vec<u8>]) {
        let Some(name) = args.first() else {
            host.print(MSG_ICONS_HEADER);
            for i in 0..ICONS_KEYS.len() {
                self.show_icons_line(host, i);
            }
            return;
        };
        if let Some(on) = parse_bool(name) {
            self.icons.enabled = on;
            host.save_settings();
            self.show_icons_line(host, I_ENABLED);
            return;
        }
        if let Some(idx) = Icons::find_key(name) {
            if args.len() > 1 {
                if self.icons.set(idx, &join_value(&args[1..])).is_err() {
                    host.print(MSG_ICONS_BAD);
                    return;
                }
                host.save_settings();
            }
            self.show_icons_line(host, idx);
            return;
        }
        if ieq(name, b"debug") {
            host.diagnostic(Diag::Icons, &*self);
            return;
        }
        host.print(MSG_ICONS_UNKNOWN);
    }

    /// Opening and closing print nothing: a chat line makes the console
    /// flash up over the map with whatever else is in its buffer.
    pub fn set_full(&mut self, host: &mut impl Host, on: bool) {
        if on {
            self.full_enter(host);
        } else {
            self.full_exit(host);
        }
    }

    /// `full [on|off | zoom <percent>|zoom+|zoom- | center | debug]`
    fn full_command(&mut self, host: &mut impl Host, args: &[Vec<u8>]) {
        let Some(name) = args.first() else {
            let on = !self.full.on;
            self.set_full(host, on);
            return;
        };
        if let Some(on) = parse_bool(name) {
            self.set_full(host, on);
            return;
        }
        let lower = name.to_ascii_lowercase();
        match lower.as_slice() {
            b"zoom+" | b"zoom-" => {
                if self.full.on {
                    let f = if lower[4] == b'+' {
                        full::CMD_STEP
                    } else {
                        1.0 / full::CMD_STEP
                    };
                    let at = self.full.view.map_or((0.0, 0.0), |v| v.center);
                    self.full.zoom_about(f, at);
                }
                host.print(&format!("  zoom now: {:.2} px per map px", self.full.zoom));
            }
            b"center" | b"centre" => self.full.center_map(),
            b"player" | b"me" => self.full.center_player(host.player_map_pos()),
            b"keys" => {
                self.key_watch = !self.key_watch;
                host.print(if self.key_watch {
                    MSG_KEYS_ON
                } else {
                    MSG_KEYS_OFF
                });
            }
            b"pad" => {
                self.pad_watch = !self.pad_watch;
                host.pad_listen();
                self.pad_prev = host.pad_buttons();
                host.print(if self.pad_watch {
                    MSG_PAD_ON
                } else {
                    MSG_PAD_OFF
                });
            }
            b"debug" => host.diagnostic(Diag::Full, &*self),
            _ => {
                if let Some(idx) = Full::find_key(name) {
                    if args.len() > 1 {
                        if self.full_cfg.set(idx, &join_value(&args[1..])).is_err() {
                            host.print(MSG_FULL_BAD);
                            return;
                        }
                        host.save_settings();
                        if self.full.on && idx == F_ZOOM {
                            let z = self.opening_zoom_pub(host);
                            if z > 0.0 {
                                self.full.set_zoom(z);
                            }
                        }
                        if self.full.on && idx == F_HOLD_BUTTON {
                            host.pad_capture(true, self.full_cfg.hold_button);
                        }
                    }
                    host.print(&format!(
                        "  {}: {}",
                        FULL_KEYS[idx],
                        self.full_cfg.format(idx)
                    ));
                } else {
                    host.print(MSG_FULL_UNKNOWN);
                }
            }
        }
    }

    /// `coords mapcal [<L-N> | reset]`
    fn mapcal(&mut self, host: &mut impl Host, args: &[Vec<u8>]) {
        let map = if args.is_empty() {
            // the pointer is on the player's own marker
            self.last.map_pos
        } else {
            let arg = join_value(args);
            if ieq(&arg, b"reset") {
                self.cal.reset();
                host.print(MSG_CAL_RESET);
                return;
            }
            match parse_cell(&arg) {
                Some((letter, number)) => cell_origin(letter, number),
                None => {
                    host.print(MSG_CAL_BAD);
                    return;
                }
            }
        };
        match self.cal.add(Sample {
            mouse: host.mouse(),
            map,
        }) {
            Outcome::FirstTaken => host.print(MSG_CAL1),
            Outcome::TooClose => host.print(MSG_CAL_CLOSE),
            Outcome::Rect(r) => {
                self.coords.map_rect = r;
                host.save_settings();
                host.print(&format!("{MSG_CAL_DONE}{} {} {} {}", r.x, r.y, r.w, r.h));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::tests::MockHost;
    use crate::settings::{MapRect, VAlign};

    fn toks(s: &str) -> Vec<Vec<u8>> {
        s.split(' ').map(|t| t.as_bytes().to_vec()).collect()
    }

    #[test]
    fn unrelated_commands_are_not_ours() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        assert!(!o.handle_command(&mut h, &toks("zoom 50")));
        assert!(!o.handle_command(&mut h, &[]));
        assert!(h.printed.is_empty());
    }

    #[test]
    fn square_toggles_and_persists() {
        let mut o = Overlay::default();
        let mut h = MockHost {
            art_ready: true,
            ..MockHost::typical()
        };
        assert!(o.handle_command(&mut h, &toks("square")));
        assert!(h.square);
        assert_eq!(h.bools.get("Square"), Some(&true));
        assert!(o.handle_command(&mut h, &toks("SQ")));
        assert!(!h.square);
        assert_eq!(h.bools.get("Square"), Some(&false));
        assert!(h.printed.is_empty());
    }

    #[test]
    fn square_without_art_warns() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        o.handle_command(&mut h, &toks("sq"));
        assert_eq!(h.printed, vec![MSG_NO_ART.to_string()]);
        assert!(
            h.square,
            "the flag is still set; the texture choice falls back to round"
        );
    }

    #[test]
    fn track_lists_toggles_sets_and_reports() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        assert!(o.handle_command(&mut h, &toks("track")));
        assert_eq!(
            h.printed,
            vec![
                MSG_TRACK_HEADER.to_string(),
                "  Enabled: false".to_string(),
                "  Color: #FFFF2020".to_string(),
                "  Size: 8".to_string(),
            ]
        );
        assert_eq!(h.saves, 0);
        h.printed.clear();
        assert!(o.handle_command(&mut h, &toks("tr on")));
        assert!(o.track.enabled);
        assert_eq!(h.printed, vec!["  Enabled: true"]);
        assert_eq!(h.saves, 1);
        assert!(o.handle_command(&mut h, &toks("TRACK off")));
        assert!(!o.track.enabled);
        o.handle_command(&mut h, &toks("tr enabled true"));
        assert!(o.track.enabled);
        h.printed.clear();
        o.handle_command(&mut h, &toks("tr color #8000FF00"));
        assert_eq!(o.track.color, 0x8000_ff00);
        assert_eq!(h.printed, vec!["  Color: #8000FF00"]);
        h.printed.clear();
        o.handle_command(&mut h, &toks("tr size"));
        assert_eq!(h.printed, vec!["  Size: 8"]);
        let saves = h.saves;
        o.handle_command(&mut h, &toks("tr size 99"));
        assert_eq!(h.printed.last().unwrap(), MSG_TRACK_BAD);
        assert_eq!(o.track.size, 8);
        assert_eq!(h.saves, saves, "a rejected value is not saved");
        o.handle_command(&mut h, &toks("tr bogus"));
        assert_eq!(h.printed.last().unwrap(), MSG_TRACK_UNKNOWN);
        o.handle_command(&mut h, &toks("tr debug"));
        assert_eq!(h.diags.last().unwrap(), &Diag::Track);
    }

    #[test]
    fn coords_alone_lists_every_setting() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        assert!(o.handle_command(&mut h, &toks("coords")));
        assert_eq!(h.printed.len(), 1 + KEYS.len());
        assert_eq!(h.printed[0], MSG_HEADER);
        assert_eq!(h.printed[1], "  Enabled: false");
        assert_eq!(h.printed[5], "  BackgroundColor: #A0202020");
        assert_eq!(h.printed[15], "  MapH: 0");
        assert_eq!(h.saves, 0);
    }

    #[test]
    fn show_one_set_one() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        assert!(o.handle_command(&mut h, &toks("co fontsize")));
        assert_eq!(h.printed, vec!["  FontSize: 12"]);
        h.printed.clear();
        assert!(o.handle_command(&mut h, &toks("co FontSize 18")));
        assert_eq!(o.coords.font_size, 18);
        assert_eq!(h.printed, vec!["  FontSize: 18"]);
        assert_eq!(h.saves, 1, "set saves the file");
        assert_eq!(h.styles.len(), 1, "set restyles the element");
        assert_eq!(h.styles[0].font_size, 18.0);
    }

    #[test]
    fn multi_word_values_are_joined() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        o.handle_command(&mut h, &toks("co font Times New Roman"));
        assert_eq!(o.coords.font.as_deref(), Some("Times New Roman"));
        o.handle_command(&mut h, &toks("co y - 1"));
        assert_eq!(o.coords.y, -1, "a split sign still parses");
        o.handle_command(&mut h, &toks("co valign Top"));
        assert_eq!(o.coords.valign, VAlign::Top);
    }

    #[test]
    fn bad_values_report_and_do_not_save() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        o.handle_command(&mut h, &toks("co fontsize 99"));
        assert_eq!(h.printed, vec![MSG_BAD]);
        assert_eq!(o.coords.font_size, 12);
        assert_eq!(h.saves, 0);
        h.printed.clear();
        o.handle_command(&mut h, &toks("co nosuchkey 1"));
        assert_eq!(h.printed, vec![MSG_UNKNOWN]);
    }

    #[test]
    fn enable_disable() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        o.handle_command(&mut h, &toks("co enabled true"));
        assert!(o.coords.enabled);
        o.handle_command(&mut h, &toks("co enabled off"));
        assert!(!o.coords.enabled);
        assert_eq!(h.saves, 2);
    }

    #[test]
    fn hook_subcommand() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        o.handle_command(&mut h, &toks("co hook"));
        assert!(!o.hook_on);
        assert_eq!(h.printed.last().unwrap(), MSG_HOOK_OFF);
        o.handle_command(&mut h, &toks("co hook on"));
        assert!(o.hook_on);
        assert_eq!(h.printed.last().unwrap(), MSG_HOOK_ON);
        o.handle_command(&mut h, &toks("co hook maybe"));
        assert_eq!(h.printed.last().unwrap(), MSG_BAD);
    }

    #[test]
    fn diagnostics_dispatch() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        assert!(o.handle_command(&mut h, &toks("stock")));
        assert_eq!(h.diags, vec![Diag::Stock]);
        h.diags.clear();
        assert!(o.handle_command(&mut h, &toks("version")));
        assert_eq!(h.printed.last().unwrap(), &version_line());
        assert!(h
            .printed
            .last()
            .unwrap()
            .starts_with("FFXIDB: ffxidb_rs.dll "));
        assert!(o.handle_command(&mut h, &toks("ver")));
        o.handle_command(&mut h, &toks("co debug"));
        o.handle_command(&mut h, &toks("co mem"));
        o.handle_command(&mut h, &toks("co mem #1a2b"));
        o.handle_command(&mut h, &toks("co find"));
        o.handle_command(&mut h, &toks("co ptrs 0xdead"));
        o.handle_command(&mut h, &toks("co dumpimg"));
        assert_eq!(
            h.diags,
            vec![
                Diag::Debug,
                Diag::MemNow,
                Diag::MemAt(0x1a2b),
                Diag::Find,
                Diag::Ptrs(0xdead),
                Diag::DumpImg
            ]
        );
        o.handle_command(&mut h, &toks("co mem 5"));
        assert_eq!(o.mem_delay, 5);
        assert_eq!(h.printed.last().unwrap(), MSG_MEM_ARMED);
        o.handle_command(&mut h, &toks("co ptrs"));
        assert_eq!(h.printed.last().unwrap(), MSG_BAD);
        o.handle_command(&mut h, &toks("co mem 0"));
        assert_eq!(h.printed.last().unwrap(), MSG_BAD);
        o.handle_command(&mut h, &toks("co watch"));
        assert!(o.watch);
        assert_eq!(h.diags.last().unwrap(), &Diag::WatchStart);
        assert_eq!(h.printed.last().unwrap(), MSG_WATCH_ON);
        o.handle_command(&mut h, &toks("co watch"));
        assert!(!o.watch);
        assert_eq!(h.diags.last().unwrap(), &Diag::WatchStop);
        assert_eq!(h.printed.last().unwrap(), MSG_WATCH_OFF);
    }

    #[test]
    fn mapcal_two_cells_saves_the_rect() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        // the image is drawn at (100, 50) scaled 2x
        let at = |m: (f32, f32)| (100.0 + m.0 * 2.0, 50.0 + m.1 * 2.0);
        h.mouse = at(cell_origin(1, 2));
        o.handle_command(&mut h, &toks("co mapcal B-2"));
        assert_eq!(h.printed.last().unwrap(), MSG_CAL1);
        h.mouse = at(cell_origin(14, 15));
        o.handle_command(&mut h, &toks("co mapcal O-15"));
        assert_eq!(
            o.coords.map_rect,
            MapRect {
                x: 100,
                y: 50,
                w: 1024,
                h: 1024
            }
        );
        assert_eq!(h.saves, 1);
        assert_eq!(
            h.printed.last().unwrap(),
            &format!("{MSG_CAL_DONE}100 50 1024 1024")
        );
    }

    #[test]
    fn mapcal_on_the_player_marker_and_reset() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        o.last.map_pos = (200.0, 300.0);
        h.mouse = (600.0, 650.0); // 1:1 at (400, 350)
        o.handle_command(&mut h, &toks("co mapcal"));
        assert_eq!(o.cal.samples_taken(), 1);
        o.handle_command(&mut h, &toks("co mapcal reset"));
        assert_eq!(o.cal.samples_taken(), 0);
        assert_eq!(h.printed.last().unwrap(), MSG_CAL_RESET);
        o.handle_command(&mut h, &toks("co mapcal"));
        h.mouse = (416.0, 366.0);
        o.handle_command(&mut h, &toks("co mapcal A-1"));
        assert_eq!(
            o.coords.map_rect,
            MapRect {
                x: 400,
                y: 350,
                w: 512,
                h: 512
            }
        );
    }

    #[test]
    fn mapcal_rejects_bad_cells_and_close_points() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        o.handle_command(&mut h, &toks("co mapcal Q-99"));
        assert_eq!(h.printed.last().unwrap(), MSG_CAL_BAD);
        h.mouse = (0.0, 0.0);
        o.handle_command(&mut h, &toks("co mapcal A-1"));
        o.handle_command(&mut h, &toks("co mapcal A-2"));
        assert_eq!(h.printed.last().unwrap(), MSG_CAL_CLOSE);
        assert_eq!(h.saves, 0);
    }

    #[test]
    fn icons_lists_toggles_sets_and_reports() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        assert!(o.handle_command(&mut h, &toks("icons")));
        assert_eq!(h.printed.len(), 1 + ICONS_KEYS.len());
        assert_eq!(h.printed[0], MSG_ICONS_HEADER);
        assert!(o.handle_command(&mut h, &toks("ic on")));
        assert!(o.icons.enabled);
        assert_eq!(h.saves, 1);
        assert!(o.handle_command(&mut h, &toks("icons size 9")));
        assert_eq!(o.icons.size, 9);
        assert_eq!(h.saves, 2);
        assert_eq!(h.printed.last().unwrap(), "  Size: 9");
        assert!(o.handle_command(&mut h, &toks("icons size 99")));
        assert_eq!(o.icons.size, 9);
        assert_eq!(h.saves, 2);
        assert_eq!(h.printed.last().unwrap(), MSG_ICONS_BAD);
        assert!(o.handle_command(&mut h, &toks("icons showexits false")));
        assert!(!o.icons.show_exits);
        assert!(o.handle_command(&mut h, &toks("icons ShowLocked")));
        assert_eq!(h.printed.last().unwrap(), "  ShowLocked: true");
        assert!(o.handle_command(&mut h, &toks("icons debug")));
        assert_eq!(h.diags.last(), Some(&Diag::Icons));
        assert!(o.handle_command(&mut h, &toks("icons bogus")));
        assert_eq!(h.printed.last().unwrap(), MSG_ICONS_UNKNOWN);
        assert!(o.handle_command(&mut h, &toks("icons off")));
        assert!(!o.icons.enabled);
    }

    #[test]
    fn full_toggles_zooms_and_reports() {
        let mut o = Overlay::default();
        let mut h = MockHost::typical();
        h.screen = Some((1000.0, 500.0));
        h.view.ppu = 1.0; // a stock view to grow: the geometry is known
        h.minimap = Some(crate::marker::Minimap {
            center: (500.0, 250.0),
            u_per_map_px: 1.0 / 512.0,
            u_per_screen_px: 1.0 / 1024.0,
            player_uv: (0.0, 0.0),
            radius_px: 500.0,
        });
        let printed = h.printed.len();
        assert!(o.handle_command(&mut h, &toks("full")));
        assert!(o.full.on);
        assert_eq!(h.printed.len(), printed, "opening is silent");
        let z = o.full.zoom;
        assert!(o.handle_command(&mut h, &toks("full zoom+")));
        assert!((o.full.zoom - z * full::CMD_STEP).abs() < 1e-4);
        assert!(o.handle_command(&mut h, &toks("fs zoom-")));
        assert!((o.full.zoom - z).abs() < 1e-4);
        assert!(o.handle_command(&mut h, &toks("full player")));
        assert_eq!(o.full.center, (256.0, 256.0), "at the fit there is no room");
        assert!(o.handle_command(&mut h, &toks("full zoom 200")));
        assert_eq!(o.full_cfg.zoom, 200);
        assert_eq!(h.saves, 1);
        assert!((o.full.zoom - 2.0 * z).abs() < 1e-4, "applies while on");
        o.full.center = (3.0, 4.0);
        assert!(o.handle_command(&mut h, &toks("full player")));
        assert_eq!(o.full.center, (300.6, 180.2), "the player's map position");
        assert!(o.handle_command(&mut h, &toks("full center")));
        assert_eq!(o.full.center, (256.0, 256.0));
        assert!(o.handle_command(&mut h, &toks("full zoom 99999")));
        assert_eq!(h.printed.last().unwrap(), MSG_FULL_BAD);
        assert!(o.handle_command(&mut h, &toks("full debug")));
        assert_eq!(h.diags.last(), Some(&Diag::Full));
        assert!(o.handle_command(&mut h, &toks("full closekey 0")));
        assert_eq!(o.full_cfg.close_key, 0);
        assert_eq!(h.saves, 2);
        assert!(o.handle_command(&mut h, &toks("full keys")));
        assert!(o.key_watch);
        assert_eq!(h.printed.last().unwrap(), MSG_KEYS_ON);
        assert!(o.handle_command(&mut h, &toks("full pad")));
        assert!(o.pad_watch);
        assert_eq!(h.listens, 1, "the intercept is put in place to read from");
        assert_eq!(h.printed.last().unwrap(), MSG_PAD_ON);
        assert!(o.handle_command(&mut h, &toks("full cancelbutton B")));
        assert_eq!(o.full_cfg.cancel_button, 0x2000);
        assert_eq!(h.printed.last().unwrap(), "  CancelButton: b");
        assert!(o.handle_command(&mut h, &toks("full bogus")));
        assert_eq!(h.printed.last().unwrap(), MSG_FULL_UNKNOWN);
        let printed = h.printed.len();
        assert!(o.handle_command(&mut h, &toks("full off")));
        assert!(!o.full.on);
        assert_eq!(h.printed.len(), printed, "closing is silent");
        assert!(o.handle_command(&mut h, &toks("full on")));
        assert!(o.full.on);
    }
}

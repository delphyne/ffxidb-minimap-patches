//! Value parsers for the command line and the settings file. Behaviour is
//! the one the hand-written cave routines had (and that the in-game tests
//! were run against), including the Shift-JIS dash tolerance that the chat
//! input made necessary.

/// ASCII case-insensitive equality.
pub fn ieq(a: &[u8], b: &[u8]) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// `#AARRGGBB`, `AARRGGBB`, `#RRGGBB` or `RRGGBB` -> ARGB (6 digits imply
/// alpha FF). Anything else -> None.
pub fn parse_color(s: &[u8]) -> Option<u32> {
    let s = s.strip_prefix(b"#").unwrap_or(s);
    let mut v: u32 = match s.len() {
        8 => 0,
        6 => 0xff,
        _ => return None,
    };
    for &c in s {
        v = (v << 4) | (c as char).to_digit(16)?;
    }
    Some(v)
}

/// Largest value any numeric setting accepts.
pub const MAX_INT: u32 = 16383;

/// Non-negative integer, 0..=16383. Needs a leading digit; stops at the first
/// non-digit (trailing junk is tolerated). A leading `-` is rejected here;
/// see [`parse_sint`].
pub fn parse_uint(s: &[u8]) -> Option<u32> {
    let mut it = s.iter();
    let first = *it.next()?;
    if !first.is_ascii_digit() {
        return None;
    }
    let mut v = (first - b'0') as u32;
    for &c in it {
        if !c.is_ascii_digit() {
            break;
        }
        v = v * 10 + (c - b'0') as u32;
        if v > MAX_INT {
            return None;
        }
    }
    Some(v)
}

/// A non-negative decimal with up to two places, in hundredths: `0.75`,
/// `.75` and `1` give 75, 75 and 100. More places, a sign, or anything
/// else is None.
pub fn parse_hundredths(s: &[u8]) -> Option<u32> {
    let (whole, frac) = match s.iter().position(|&c| c == b'.') {
        Some(i) => (&s[..i], &s[i + 1..]),
        None => (s, &b""[..]),
    };
    if whole.is_empty() && frac.is_empty() || frac.len() > 2 {
        return None;
    }
    let digits = |d: &[u8]| -> Option<u32> {
        d.iter().try_fold(0u32, |v, &c| {
            c.is_ascii_digit().then(|| v * 10 + (c - b'0') as u32)
        })
    };
    let w = if whole.is_empty() { 0 } else { digits(whole)? };
    if w > MAX_INT / 100 {
        return None;
    }
    let f = digits(frac)? * if frac.len() == 1 { 10 } else { 1 };
    Some(w * 100 + f)
}

/// Hundredths as a decimal: 75 is `0.75`, 100 is `1`, 150 is `1.5`.
pub fn fmt_hundredths(v: u32) -> String {
    match (v / 100, v % 100) {
        (w, 0) => w.to_string(),
        (w, f) if f % 10 == 0 => format!("{w}.{}", f / 10),
        (w, f) => format!("{w}.{f:02}"),
    }
}

/// Is `s` a dash the game's chat input may have substituted for `-`:
/// ASCII `-`, or Shift-JIS `81 5B`..`81 5D` / `81 7C`. Returns its length.
fn dash_len(s: &[u8]) -> usize {
    match s {
        [b'-', ..] => 1,
        [0x81, 0x5b..=0x5d, ..] | [0x81, 0x7c, ..] => 2,
        _ => 0,
    }
}

/// Signed integer, |v| <= 16383. Spaces between a sign and the digits are
/// skipped (a split `- 1` works).
pub fn parse_sint(s: &[u8]) -> Option<i32> {
    let d = dash_len(s);
    let mut rest = &s[d..];
    if d > 0 {
        while let [b' ', tail @ ..] = rest {
            rest = tail;
        }
    }
    let v = parse_uint(rest)? as i32;
    Some(if d > 0 { -v } else { v })
}

/// true/on/1, false/off/0, any case.
pub fn parse_bool(s: &[u8]) -> Option<bool> {
    if ieq(s, b"true") || ieq(s, b"on") || s == b"1" {
        Some(true)
    } else if ieq(s, b"false") || ieq(s, b"off") || s == b"0" {
        Some(false)
    } else {
        None
    }
}

/// `#hex`, `0xhex` or bare hex, 1..=8 digits.
pub fn parse_hex(s: &[u8]) -> Option<u32> {
    let s = if let Some(r) = s.strip_prefix(b"#") {
        r
    } else if s.len() >= 2 && (s[0] == b'0' && s[1] == b'x') {
        &s[2..]
    } else {
        s
    };
    if s.is_empty() || s.len() > 8 {
        return None;
    }
    let mut v = 0u32;
    for &c in s {
        v = (v << 4) | (c as char).to_digit(16)?;
    }
    Some(v)
}

/// A grid cell name `L-N` (letter A..Z either case, any dash bytes, number
/// 1..=32) -> (letter index 0..=25, number).
pub fn parse_cell(s: &[u8]) -> Option<(u8, u32)> {
    let (&first, mut rest) = s.split_first()?;
    let letter = (first | 0x20).wrapping_sub(b'a');
    if letter > 25 {
        return None;
    }
    while let Some((&c, tail)) = rest.split_first() {
        if c.is_ascii_digit() {
            break;
        }
        rest = tail;
    }
    let n = parse_uint(rest)?;
    if !(1..=32).contains(&n) {
        return None;
    }
    Some((letter, n))
}

/// `#AARRGGBB` for an ARGB value.
pub fn fmt_hex8(v: u32) -> String {
    format!("#{v:08X}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(parse_color(b"#A0202020"), Some(0xa0202020));
        assert_eq!(parse_color(b"a0202020"), Some(0xa0202020));
        assert_eq!(parse_color(b"#FFFFFF"), Some(0xffffffff));
        assert_eq!(parse_color(b"123456"), Some(0xff123456));
        assert_eq!(parse_color(b"#12345"), None);
        assert_eq!(parse_color(b"#1234567"), None);
        assert_eq!(parse_color(b"#GG000000"), None);
        assert_eq!(parse_color(b""), None);
        assert_eq!(fmt_hex8(0xa0202020), "#A0202020");
    }

    #[test]
    fn unsigned_ints() {
        assert_eq!(parse_uint(b"0"), Some(0));
        assert_eq!(parse_uint(b"72"), Some(72));
        assert_eq!(parse_uint(b"16383"), Some(16383));
        assert_eq!(parse_uint(b"16384"), None);
        assert_eq!(
            parse_uint(b"12abc"),
            Some(12),
            "stops at the first non-digit"
        );
        assert_eq!(parse_uint(b"-1"), None);
        assert_eq!(parse_uint(b""), None);
        assert_eq!(parse_uint(b" 5"), None);
    }

    #[test]
    fn signed_ints_and_chat_dashes() {
        assert_eq!(parse_sint(b"-1"), Some(-1));
        assert_eq!(parse_sint(b"- 1"), Some(-1), "split sign");
        assert_eq!(parse_sint(b"40"), Some(40));
        assert_eq!(parse_sint(b"\x81\x5c10"), Some(-10), "Shift-JIS dash");
        assert_eq!(parse_sint(b"\x81\x7c7"), Some(-7));
        assert_eq!(parse_sint(b"\x81\x5a7"), None, "not a dash");
        assert_eq!(parse_sint(b"-"), None);
        assert_eq!(parse_sint(b"- "), None);
        assert_eq!(parse_sint(b"-16384"), None);
        assert_eq!(parse_sint(b" 5"), None, "spaces only after a sign");
    }

    #[test]
    fn bools() {
        for t in [&b"true"[..], b"TRUE", b"on", b"On", b"1"] {
            assert_eq!(parse_bool(t), Some(true), "{:?}", std::str::from_utf8(t));
        }
        for f in [&b"false"[..], b"False", b"off", b"OFF", b"0"] {
            assert_eq!(parse_bool(f), Some(false));
        }
        assert_eq!(parse_bool(b"yes"), None);
        assert_eq!(parse_bool(b""), None);
    }

    #[test]
    fn hex() {
        assert_eq!(parse_hex(b"#1a2b"), Some(0x1a2b));
        assert_eq!(parse_hex(b"0x1A2B"), Some(0x1a2b));
        assert_eq!(parse_hex(b"deadbeef"), Some(0xdeadbeef));
        assert_eq!(parse_hex(b"deadbeef0"), None);
        assert_eq!(parse_hex(b"#"), None);
        assert_eq!(parse_hex(b"0x"), None);
        assert_eq!(parse_hex(b"xyz"), None);
    }

    #[test]
    fn cells() {
        assert_eq!(parse_cell(b"B-2"), Some((1, 2)));
        assert_eq!(parse_cell(b"o-15"), Some((14, 15)));
        assert_eq!(parse_cell(b"A\x81\x5c1"), Some((0, 1)), "Shift-JIS dash");
        assert_eq!(parse_cell(b"Z32"), Some((25, 32)));
        assert_eq!(parse_cell(b"A-0"), None);
        assert_eq!(parse_cell(b"A-33"), None);
        assert_eq!(parse_cell(b"[-1"), None);
        assert_eq!(parse_cell(b"A-"), None);
        assert_eq!(parse_cell(b""), None);
    }

    #[test]
    fn case_insensitive_eq() {
        assert!(ieq(b"Coords", b"coords"));
        assert!(ieq(b"", b""));
        assert!(!ieq(b"coord", b"coords"));
        assert!(!ieq(b"x", b"y"));
    }
}

#[cfg(test)]
mod hundredths_tests {
    use super::*;

    #[test]
    fn hundredths_parse_and_print() {
        assert_eq!(parse_hundredths(b"0.75"), Some(75));
        assert_eq!(parse_hundredths(b".75"), Some(75));
        assert_eq!(parse_hundredths(b"1"), Some(100));
        assert_eq!(parse_hundredths(b"1."), Some(100));
        assert_eq!(parse_hundredths(b"1.5"), Some(150));
        assert_eq!(parse_hundredths(b"0.05"), Some(5));
        assert_eq!(parse_hundredths(b"0"), Some(0));
        assert_eq!(parse_hundredths(b"0.751"), None, "too many places");
        assert_eq!(parse_hundredths(b"-1"), None);
        assert_eq!(parse_hundredths(b""), None);
        assert_eq!(parse_hundredths(b"."), None);
        assert_eq!(parse_hundredths(b"x"), None);
        assert_eq!(parse_hundredths(b"1.x"), None);
        assert_eq!(parse_hundredths(b"99999999"), None);
        assert_eq!(fmt_hundredths(75), "0.75");
        assert_eq!(fmt_hundredths(100), "1");
        assert_eq!(fmt_hundredths(150), "1.5");
        assert_eq!(fmt_hundredths(5), "0.05");
        assert_eq!(fmt_hundredths(0), "0");
        for v in [0, 5, 50, 75, 100, 125, 400] {
            assert_eq!(parse_hundredths(fmt_hundredths(v).as_bytes()), Some(v));
        }
    }
}

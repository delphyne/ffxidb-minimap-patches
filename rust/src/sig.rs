//! Byte-pattern signatures in the Windower style (`"A1????????85C0"`: hex
//! pairs, `??` for a wildcard byte), matched over a copy of a module image.
//! This is how LuaCore and the stock plugin find game addresses that move
//! between client builds; the patch uses it for FFXiMain's wide-scan state.

/// A parsed pattern: `bytes[i]` matters only where `mask[i]` is true.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub bytes: Vec<u8>,
    pub mask: Vec<bool>,
}

impl Pattern {
    /// Even number of hex digits, `??` wildcards, at least one fixed byte.
    pub fn parse(text: &str) -> Option<Pattern> {
        let t = text.as_bytes();
        if t.is_empty() || !t.len().is_multiple_of(2) {
            return None;
        }
        let mut bytes = Vec::with_capacity(t.len() / 2);
        let mut mask = Vec::with_capacity(t.len() / 2);
        for pair in t.chunks(2) {
            if pair == b"??" {
                bytes.push(0);
                mask.push(false);
            } else {
                let hi = (pair[0] as char).to_digit(16)?;
                let lo = (pair[1] as char).to_digit(16)?;
                bytes.push((hi * 16 + lo) as u8);
                mask.push(true);
            }
        }
        if !mask.iter().any(|&m| m) {
            return None;
        }
        Some(Pattern { bytes, mask })
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn matches_at(&self, hay: &[u8], at: usize) -> bool {
        if at + self.len() > hay.len() {
            return false;
        }
        self.bytes
            .iter()
            .zip(&self.mask)
            .zip(&hay[at..])
            .all(|((&b, &m), &h)| !m || b == h)
    }

    /// Offsets of every match, in order, at most `max` of them.
    pub fn find_all(&self, hay: &[u8], max: usize) -> Vec<usize> {
        let mut out = Vec::new();
        if self.is_empty() || hay.len() < self.len() || max == 0 {
            return out;
        }
        // skip quickly to the first fixed byte
        let first = self.mask.iter().position(|&m| m).unwrap_or(0);
        let fb = self.bytes[first];
        let last_start = hay.len() - self.len();
        let mut at = 0usize;
        while at <= last_start {
            match hay[at + first..=last_start + first]
                .iter()
                .position(|&h| h == fb)
            {
                None => break,
                Some(skip) => {
                    at += skip;
                    if self.matches_at(hay, at) {
                        out.push(at);
                        if out.len() >= max {
                            break;
                        }
                    }
                    at += 1;
                }
            }
        }
        out
    }

    /// The offset of the match, when there is exactly one.
    pub fn find_unique(&self, hay: &[u8]) -> Option<usize> {
        let hits = self.find_all(hay, 2);
        if hits.len() == 1 {
            Some(hits[0])
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_and_wildcards() {
        let p = Pattern::parse("A1????????85C0").unwrap();
        assert_eq!(p.len(), 7);
        assert_eq!(p.bytes, vec![0xa1, 0, 0, 0, 0, 0x85, 0xc0]);
        assert_eq!(p.mask, vec![true, false, false, false, false, true, true]);
        assert_eq!(Pattern::parse(""), None);
        assert_eq!(Pattern::parse("A1?"), None, "odd length");
        assert_eq!(Pattern::parse("ZZ"), None, "not hex");
        assert_eq!(Pattern::parse("????"), None, "nothing fixed");
        assert!(Pattern::parse("a1b2").is_some(), "lower case is fine");
    }

    #[test]
    fn finds_matches_with_wildcards() {
        let p = Pattern::parse("A1????????85C0").unwrap();
        let mut hay = vec![0x90u8; 64];
        hay[10..17].copy_from_slice(&[0xa1, 1, 2, 3, 4, 0x85, 0xc0]);
        hay[40..47].copy_from_slice(&[0xa1, 9, 9, 9, 9, 0x85, 0xc0]);
        hay[50..57].copy_from_slice(&[0xa1, 9, 9, 9, 9, 0x85, 0xc1]); // last byte off
        assert_eq!(p.find_all(&hay, 10), vec![10, 40]);
        assert_eq!(p.find_all(&hay, 1), vec![10]);
        assert_eq!(p.find_unique(&hay), None, "two hits is not unique");
        hay[40] = 0;
        assert_eq!(p.find_unique(&hay), Some(10));
        assert!(!p.matches_at(&hay, 60), "no room at the end");
        assert!(
            p.find_all(&hay[..5], 10).is_empty(),
            "haystack shorter than the pattern"
        );
    }

    #[test]
    fn matches_at_the_very_end() {
        let p = Pattern::parse("0102").unwrap();
        assert_eq!(p.find_all(&[0, 0, 1, 2], 10), vec![2]);
        assert_eq!(p.find_all(&[1, 2], 10), vec![0]);
    }

    #[test]
    fn the_wide_scan_signature_parses() {
        let p = Pattern::parse(crate::offsets::widescan::TRACK_SIG).unwrap();
        assert_eq!(p.len(), 11);
        assert_eq!(p.bytes[0], 0xa1);
        assert_eq!(&p.bytes[5..], &[0x85, 0xc0, 0x74, 0x2a, 0xf7, 0x80]);
    }
}

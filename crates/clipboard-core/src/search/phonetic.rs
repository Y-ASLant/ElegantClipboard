use pinyin::{PinyinMulti, ToPinyinMulti};
use std::ops::Range;

pub(crate) fn eligible(search: &str) -> bool {
    search.len() >= 2 && search.bytes().all(|b| b.is_ascii_alphabetic())
}

/// Each Han character consumes either a whole syllable or its initial. Keep
/// competing parses (including polyphones) rather than greedily taking a syllable.
pub(crate) fn ranges<'a>(
    text: &'a str,
    search: &'a str,
) -> impl Iterator<Item = Range<usize>> + 'a {
    let needle = search.as_bytes();
    let mut chars = text.char_indices();
    let mut active = Vec::<(usize, usize)>::new();
    let mut next = Vec::new();
    std::iter::from_fn(move || {
        for (offset, ch) in chars.by_ref() {
            let Some(readings) = ch.to_pinyin_multi() else {
                active.clear();
                continue;
            };
            let mut matched = None;
            for (used, start) in active.drain(..).chain(std::iter::once((0, offset))) {
                let rest = &needle[used..];
                for reading in readings {
                    let syllable = reading.plain().as_bytes();
                    if !syllable[0].eq_ignore_ascii_case(&rest[0]) {
                        continue;
                    }
                    let full = rest
                        .get(..syllable.len())
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(syllable));
                    if rest.len() == 1 || (full && rest.len() == syllable.len()) {
                        matched = Some(matched.map_or(start, |earlier: usize| earlier.min(start)));
                        break;
                    }
                    next.push((used + 1, start));
                    if full && syllable.len() > 1 {
                        next.push((used + syllable.len(), start));
                    }
                }
            }
            if let Some(start) = matched {
                next.clear();
                return Some(start..offset + ch.len_utf8());
            }
            // Equal offsets have identical futures; retain only the earliest start.
            next.sort_unstable();
            next.dedup_by_key(|state| state.0);
            std::mem::swap(&mut active, &mut next);
        }
        None
    })
}

/// Index adjacent letter pairs, not every combination of full/short readings.
/// The index only selects candidates; `ranges` verifies order and boundaries.
#[derive(Default)]
struct Pairs {
    seen: [u32; 26],
    terms: String,
}

impl Pairs {
    fn add(&mut self, a: u8, b: u8) {
        if !a.is_ascii_lowercase() || !b.is_ascii_lowercase() {
            return;
        }
        let bits = &mut self.seen[usize::from(a - b'a')];
        let mask = 1 << (b - b'a');
        if *bits & mask == 0 {
            *bits |= mask;
            self.terms.push(char::from(a));
            self.terms.push(char::from(b));
            self.terms.push(' ');
        }
    }

    fn index_field(&mut self, text: &str) {
        if text.is_ascii() {
            return;
        }
        let mut previous: Option<PinyinMulti> = None;
        for ch in text.chars() {
            let Some(readings) = ch.to_pinyin_multi() else {
                previous = None;
                continue;
            };
            for reading in readings {
                let syllable = reading.plain().as_bytes();
                for pair in syllable.windows(2) {
                    self.add(pair[0], pair[1]);
                }
                if let Some(before) = previous {
                    for prev in before {
                        let bytes = prev.plain().as_bytes();
                        self.add(bytes[0], syllable[0]);
                        self.add(bytes[bytes.len() - 1], syllable[0]);
                    }
                }
            }
            previous = Some(readings);
        }
    }
}

pub(crate) fn index_terms<'a>(fields: impl Iterator<Item = &'a str>) -> String {
    let mut pairs = Pairs::default();
    for field in fields {
        pairs.index_field(field);
    }
    pairs.terms
}

pub(crate) fn query_terms(search: &str) -> Option<String> {
    if !eligible(search) {
        return None;
    }
    let mut pairs = Pairs::default();
    for pair in search.as_bytes().windows(2) {
        pairs.add(pair[0].to_ascii_lowercase(), pair[1].to_ascii_lowercase());
    }
    Some(pairs.terms)
}

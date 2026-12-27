//! The languages of the interface. English texts are the keys; `text/vi.rs` has the Vietnamese ones.
//!
//! `t("Speed")` gives a text in the current language. If one English text needs several translations, a
//! context tells them apart: `t("wheel|Speed")`. `tf!("{} of {}", a, b)` fills in values; a translation may
//! use `{0}` and `{1}` if it needs another order.

mod vi;

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    English,
    Vietnamese,
}

static NOW: AtomicU8 = AtomicU8::new(0);
static MACOS: AtomicU8 = AtomicU8::new(0);
static VI: LazyLock<HashMap<&'static str, &'static str>> =
    LazyLock::new(|| vi::ALL.iter().copied().collect());

pub fn set(l: Lang) {
    NOW.store(l as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    if NOW.load(Ordering::Relaxed) == 0 { Lang::English } else { Lang::Vietnamese }
}

/// The language that macOS itself shows, which may be another one.
pub fn set_macos(l: Lang) {
    MACOS.store(l as u8, Ordering::Relaxed);
}

/// The text in the current language.
pub fn t(key: &'static str) -> &'static str {
    text_in(lang(), key)
}

/// The name of something in macOS, such as a button in System Settings. It has to be the one that people
/// see there, whatever the language of mou is.
pub fn mac(key: &'static str) -> &'static str {
    text_in(if MACOS.load(Ordering::Relaxed) == 0 { Lang::English } else { Lang::Vietnamese }, key)
}

/// The text with a capital letter at the start.
pub fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |first| first.to_uppercase().chain(c).collect())
}

fn text_in(l: Lang, key: &'static str) -> &'static str {
    if l == Lang::Vietnamese
        && let Some(v) = VI.get(key)
    {
        return v;
    }
    plain(key)
}

/// The English text without its context.
fn plain(key: &str) -> &str {
    key.split_once('|').map_or(key, |(_, text)| text)
}

/// Fills in the values, one for each `{}`, or by number.
pub fn fill(pattern: &str, values: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut rest = pattern;
    let mut next = 0;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((number, after)) = after.split_once('}') else { break };
        let i = number.parse().unwrap_or(next);
        next += 1;
        if let Some(v) = values.get(i) {
            out += &v.to_string();
        }
        rest = after;
    }
    out + rest
}

/// Like `format!`, in the current language.
#[macro_export]
macro_rules! tf {
    ($key:literal $(, $value:expr)* $(,)?) => {
        $crate::text::fill($crate::text::t($key), &[$(&$value),*])
    };
}

/// A number as people of the current language write it.
pub fn number(v: f64, decimals: usize) -> String {
    let n = format!("{v:.decimals$}");
    if lang() == Lang::Vietnamese { n.replace('.', ",") } else { n }
}

/// All translated texts, for tests.
pub fn vietnamese() -> &'static [(&'static str, &'static str)] {
    vi::ALL
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_filled_in() {
        assert_eq!(fill("{} of {}", &[&1, &"x"]), "1 of x");
        assert_eq!(fill("{1}, {0}.", &[&1, &"x"]), "x, 1.");
        assert_eq!(fill("none", &[&1]), "none");
        assert_eq!(t("wheel|Speed"), "Speed");
    }

    #[test]
    fn translations_keep_their_placeholders() {
        let marks = |s: &str| s.matches('{').count();
        let mut seen = std::collections::HashSet::new();
        for (en, vi) in vi::ALL {
            assert!(seen.insert(en), "twice: {en}");
            assert_eq!(marks(en), marks(vi), "{en}");
            assert_eq!(en.ends_with('…'), vi.ends_with('…'), "{en}");
            assert_eq!(en.ends_with('.'), vi.ends_with('.'), "{en}");
            assert!(!vi.trim().is_empty() && vi.trim() == *vi, "{en}");
        }
    }
}

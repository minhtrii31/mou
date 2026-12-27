//! Every text of the interface has a Vietnamese translation, and no translation is left over.

use mou_core::action::Command;
use mou_core::config::{AutoScrollMode, BackForward, DebounceMode, Language, Smoothing, UpdateInterval};
use mou_core::hidpp::control_name;
use mou_core::wheel::WheelKind;
use mou_sys::private::Feature;
use std::collections::BTreeSet;
use std::path::Path;

/// The texts in `t("…")` and `tf!("…", …)`, without those in tests.
fn keys_in(source: &str, out: &mut BTreeSet<String>) {
    let source = source.split("#[cfg(test)]").next().unwrap_or_default();
    for call in ["t(", "tf!(", "mac("] {
        for (at, _) in source.match_indices(call) {
            let before = source[..at].chars().next_back().unwrap_or(' ');
            if before.is_alphanumeric() || "_.!\"".contains(before) {
                continue;
            }
            let Some(rest) = source[at + call.len()..].trim_start().strip_prefix('"') else { continue };
            let mut text = String::new();
            let mut chars = rest.chars();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => text.extend(chars.next()),
                    c => text.push(c),
                }
            }
            out.insert(text);
        }
    }
}

fn scan(folder: &Path, out: &mut BTreeSet<String>) {
    for e in std::fs::read_dir(folder).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            scan(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("text.rs") && !p.ends_with("vi.rs")
        {
            keys_in(&std::fs::read_to_string(p).unwrap(), out);
        }
    }
}

#[test]
fn everything_is_translated() {
    let mut keys = BTreeSet::new();
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for e in std::fs::read_dir(crates).unwrap().flatten() {
        scan(&e.path().join("src"), &mut keys);
    }
    assert!(keys.len() > 400, "the scan found only {} texts", keys.len());

    // Texts that reach `t` through a function.
    let mut more: Vec<&str> = Vec::new();
    for c in Command::ALL {
        more.extend([c.title(), c.group()]);
    }
    for i in mou_core::ideas::IDEAS {
        more.extend([i.title, i.group]);
    }
    more.extend(Smoothing::ALL.iter().map(|x| x.title()));
    more.extend(DebounceMode::ALL.iter().map(|x| x.title()));
    more.extend(BackForward::ALL.iter().map(|x| x.title()));
    more.extend(AutoScrollMode::ALL.iter().map(|x| x.title()));
    more.extend(Language::ALL.iter().map(|x| x.title()));
    more.extend(UpdateInterval::ALL.iter().map(|x| x.title()));
    more.extend(Feature::ALL.iter().map(|x| x.title()));
    more.extend((0..=u16::MAX).filter_map(control_name));
    for k in [WheelKind::Notched, WheelKind::FreeSpinning, WheelKind::HighResolution] {
        more.extend([k.title(), k.reason(), k.suggestion().1]);
    }
    keys.extend(more.into_iter().map(String::from));

    let known: BTreeSet<String> =
        mou_core::text::vietnamese().iter().map(|(en, _)| (*en).to_string()).collect();
    let missing: Vec<_> = keys.difference(&known).collect();
    let unused: Vec<_> = known.difference(&keys).collect();
    assert!(missing.is_empty() && unused.is_empty(), "missing: {missing:#?}\nunused: {unused:#?}");
}

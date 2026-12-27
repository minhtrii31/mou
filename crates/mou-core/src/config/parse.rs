//! Reading the config file, with errors that point to a line.

use super::Config;
use crate::action::Action;
use crate::tf;
use std::fmt;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError {
    pub message: String,
    /// Counted from 1.
    pub line: usize,
    pub column: usize,
    /// The text of that line.
    pub source: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&tf!("Line {}, column {}: {}", self.line, self.column, self.message))
    }
}

impl std::error::Error for ConfigError {}

impl ConfigError {
    fn at(text: &str, span: Option<Range<usize>>, message: impl Into<String>) -> Self {
        let mut offset = span.map_or(0, |s| s.start).min(text.len());
        while !text.is_char_boundary(offset) {
            offset -= 1;
        }
        let before = &text[..offset];
        let start = before.rfind('\n').map_or(0, |i| i + 1);
        Self {
            message: message.into(),
            line: before.matches('\n').count() + 1,
            column: text[start..offset].chars().count() + 1,
            source: text[start..].lines().next().unwrap_or("").to_string(),
        }
    }
}

pub fn parse(text: &str) -> Result<Config, ConfigError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let config: Config =
        toml::from_str(text).map_err(|e| ConfigError::at(text, e.span(), one_line(e.message())))?;
    check_references(text, &config)?;
    Ok(config)
}

fn one_line(message: &str) -> String {
    message.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("; ")
}

enum Step {
    Key(&'static str),
    Index(usize),
}

/// Finds the position of a value in the text.
fn locate(text: &str, path: &[Step]) -> Option<Range<usize>> {
    let doc = toml_edit::Document::parse(text).ok()?;
    let mut span = None;
    let mut item = doc.as_item();
    for step in path {
        item = match step {
            Step::Key(k) => item.get(k)?,
            Step::Index(i) => {
                if let Some(aot) = item.as_array_of_tables() {
                    // A table inside an array is not an `Item`, so take one more step from it.
                    let table = aot.get(*i)?;
                    span = table.span();
                    let rest = &path[path.iter().position(|s| std::ptr::eq(s, step))? + 1..];
                    return locate_in(table, rest).or(span);
                }
                item.get(*i)?
            }
        };
        span = item.span().or(span);
    }
    span
}

fn locate_in(table: &toml_edit::Table, path: &[Step]) -> Option<Range<usize>> {
    let [Step::Key(k), rest @ ..] = path else { return table.span() };
    let mut item = table.get(k)?;
    for (n, step) in rest.iter().enumerate() {
        item = match step {
            Step::Key(k) => item.get(k)?,
            Step::Index(i) => match item.as_array_of_tables() {
                Some(aot) => return locate_in(aot.get(*i)?, &rest[n + 1..]),
                None => item.get(*i)?,
            },
        };
    }
    item.span()
}

/// Checks that need the whole file.
fn check_references(text: &str, c: &Config) -> Result<(), ConfigError> {
    use Step::{Index, Key};
    let fail = |path: &[Step], message: String| Err(ConfigError::at(text, locate(text, path), message));
    let known = |name: &str| c.profiles.iter().any(|p| p.name == name);

    for (i, p) in c.profiles.iter().enumerate() {
        if c.profiles[..i].iter().any(|o| o.name == p.name) {
            return fail(
                &[Key("profile"), Index(i), Key("name")],
                tf!("there are two profiles named `{}`", p.name),
            );
        }
        if let Some(s) = &p.shortcut {
            let same = |o: &crate::keys::Combo| o.as_hotkey() == s.as_hotkey();
            if same(&c.general.panic_shortcut)
                || c.profiles[..i].iter().filter_map(|o| o.shortcut.as_ref()).any(same)
            {
                return fail(
                    &[Key("profile"), Index(i), Key("shortcut")],
                    tf!("the shortcut `{}` is used twice", s),
                );
            }
        }
    }
    for (i, r) in c.rules.iter().enumerate() {
        if let Some(p) = r.when.profile.as_ref().filter(|p| !known(p)) {
            return fail(
                &[Key("rule"), Index(i), Key("when"), Key("profile")],
                tf!("there is no profile named `{}`", p),
            );
        }
        for (j, m) in r.buttons.map.iter().flat_map(|m| m.0.iter().enumerate()) {
            let actions = [
                ("press", &m.press),
                ("click", &m.click),
                ("long", &m.long),
                ("swipe-up", &m.swipe_up),
                ("swipe-down", &m.swipe_down),
                ("swipe-left", &m.swipe_left),
                ("swipe-right", &m.swipe_right),
                ("action", &m.action),
            ];
            for (key, a) in actions {
                if let Some(Action::Profile(p)) = a
                    && !known(p)
                {
                    return fail(
                        &[Key("rule"), Index(i), Key("buttons"), Key("map"), Index(j), Key(key)],
                        tf!("there is no profile named `{}`", p),
                    );
                }
            }
        }
    }
    Ok(())
}

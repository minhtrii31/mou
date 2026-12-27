//! Writing the config file. Only values that changed are touched, so comments and order survive.

use super::Config;
use toml_edit::{ArrayOfTables, DocumentMut, InlineTable, Item, Table, Value};

const HEADER: &str = "\
# mou settings. You can edit this file; mou reloads it when you save.
# Rules apply from top to bottom, and a later rule overrides an earlier one.
# If something is wrong here, mou keeps the previous settings and shows the line.

";

/// Groups that read best on one line.
const INLINE: [&str; 2] = ["device", "curve"];

/// The config as a new file.
pub fn render(config: &Config) -> String {
    let mut doc = document(config);
    renumber(doc.as_table_mut());
    format!("{HEADER}{doc}")
}

/// Puts `config` into an existing file, keeping its comments and layout. Only the differences between what
/// the file says now and `config` are written.
pub fn update_text(old: &str, config: &Config) -> String {
    let (Ok(mut doc), Ok(before)) = (old.parse::<DocumentMut>(), super::parse(old)) else {
        return render(config);
    };
    if before == *config {
        return old.to_string();
    }
    merge_table(doc.as_table_mut(), document(&before).as_table(), document(config).as_table());
    renumber(doc.as_table_mut());
    let text = doc.to_string();
    // The edited text must mean exactly the same. If it does not, a clean file is better than a wrong one.
    if super::parse(&text).as_ref() == Ok(config) { text } else { render(config) }
}

fn document(config: &Config) -> DocumentMut {
    let flat = toml_edit::ser::to_document(config).expect("a config always serializes");
    let mut doc = DocumentMut::new();
    for (k, v) in flat.iter() {
        if let Some(item) = expand(k, v.clone()) {
            doc.insert(k, item);
        }
    }
    doc
}

/// Turns inline tables into `[tables]`, and drops empty ones.
fn expand(key: &str, item: Item) -> Option<Item> {
    match item {
        Item::Value(Value::InlineTable(t)) => {
            if t.is_empty() {
                return None;
            }
            if INLINE.contains(&key) {
                return Some(Item::Value(Value::InlineTable(hex_ids(t))));
            }
            let table = expand_table(t);
            (!table.is_empty()).then_some(Item::Table(table))
        }
        Item::Table(t) => expand(key, Item::Value(Value::InlineTable(t.into_inline_table()))),
        Item::Value(Value::Array(a)) if !a.is_empty() && a.iter().all(Value::is_inline_table) => {
            let mut out = ArrayOfTables::new();
            for v in a {
                if let Value::InlineTable(t) = v {
                    out.push(expand_table(t));
                }
            }
            Some(Item::ArrayOfTables(out))
        }
        Item::Value(Value::Array(a)) if a.is_empty() => None,
        other => Some(other),
    }
}

fn expand_table(t: InlineTable) -> Table {
    let mut out = Table::new();
    for (k, v) in t {
        if let Some(item) = expand(&k, Item::Value(v)) {
            out.insert(&k, item);
        }
    }
    // `[rule.scroll]` without own values would only be noise above `[rule.scroll.vertical]`.
    out.set_implicit(true);
    out
}

/// Vendor and product numbers are known in hexadecimal.
fn hex_ids(mut t: InlineTable) -> InlineTable {
    for key in ["vendor", "product", "port"] {
        if let Some(v) = t.get_mut(key)
            && let Some(n) = v.as_integer()
        {
            *v = format!("0x{n:04x}").parse().expect("a hexadecimal number is valid TOML");
            v.decor_mut().set_prefix(" ");
        }
    }
    t.fmt();
    t
}

/// What identifies an entry of `[[rule]]`, `[[profile]]`, and `[[rule.buttons.map]]`.
fn identity(t: &Table) -> Option<&str> {
    t.get("trigger").or_else(|| t.get("name")).and_then(Item::as_str)
}

/// `before` is what `old` means, written the way mou writes it.
fn merge_table(old: &mut Table, before: &Table, new: &Table) {
    for (k, _) in before.iter().filter(|(k, _)| !new.contains_key(k)) {
        old.remove(k);
    }
    for (k, item) in new.iter() {
        match (old.get_mut(k), before.get(k)) {
            (Some(o), Some(b)) => merge_item(o, b, item),
            (Some(o), None) => *o = item.clone(),
            (None, Some(b)) if same(b, item) => {}
            (None, _) => {
                old.insert(k, item.clone());
            }
        }
    }
}

fn merge_item(old: &mut Item, before: &Item, new: &Item) {
    if same(before, new) {
        return;
    }
    match (&mut *old, before, new) {
        (Item::Table(o), Item::Table(b), Item::Table(n)) => merge_table(o, b, n),
        (Item::ArrayOfTables(o), Item::ArrayOfTables(b), Item::ArrayOfTables(n)) if o.len() == b.len() => {
            *o = merge_list(o, b, n);
        }
        (Item::Value(o), _, Item::Value(n)) => {
            let decor = o.decor().clone();
            *o = n.clone();
            *o.decor_mut() = decor;
        }
        // The user wrote `scroll = { … }` where mou writes a table, or the other way round.
        _ => *old = new.clone(),
    }
}

/// Equal in meaning, given that both were written by mou.
fn same(a: &Item, b: &Item) -> bool {
    a.to_string() == b.to_string() && a.is_table() == b.is_table() && {
        match (a, b) {
            (Item::Table(a), Item::Table(b)) => same_table(a, b),
            (Item::ArrayOfTables(a), Item::ArrayOfTables(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same_table(a, b))
            }
            _ => true,
        }
    }
}

fn same_table(a: &Table, b: &Table) -> bool {
    a.len() == b.len() && a.iter().all(|(k, x)| b.get(k).is_some_and(|y| same(x, y)))
}

fn merge_list(old: &ArrayOfTables, before: &ArrayOfTables, new: &ArrayOfTables) -> ArrayOfTables {
    let mut unused: Vec<Option<(&Table, &Table)>> = old.iter().zip(before.iter()).map(Some).collect();
    // First pair entries with the same name, then use what is left in order.
    let mut pairs: Vec<Option<(&Table, &Table)>> = new
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let id = identity(n);
            let same =
                |t: &Option<(&Table, &Table)>| id.is_some() && t.is_some_and(|(_, b)| identity(b) == id);
            let at = if unused.get(i).is_some_and(same) { Some(i) } else { unused.iter().position(same) };
            at.and_then(|at| unused[at].take())
        })
        .collect();
    if new.len() == old.len() {
        for (i, p) in pairs.iter_mut().enumerate() {
            if p.is_none() {
                *p = unused[i].take();
            }
        }
    }
    let mut out = ArrayOfTables::new();
    for (n, pair) in new.iter().zip(pairs) {
        out.push(match pair {
            Some((o, b)) => {
                let mut t = o.clone();
                merge_table(&mut t, b, n);
                t
            }
            None => n.clone(),
        });
    }
    out
}

/// Gives tables positions in the order they appear, so moved and new entries land in the right place.
fn renumber(root: &mut Table) {
    fn walk(t: &mut Table, next: &mut isize) {
        for (_, item) in t.iter_mut() {
            match item {
                Item::Table(t) => {
                    t.set_position(Some(*next));
                    *next += 1;
                    walk(t, next);
                }
                Item::ArrayOfTables(a) => {
                    for t in a.iter_mut() {
                        t.set_position(Some(*next));
                        *next += 1;
                        walk(t, next);
                    }
                }
                _ => {}
            }
        }
    }
    walk(root, &mut 0);
}

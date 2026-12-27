//! Import and export of settings.

use crate::app::App;
use mou_core::config::{Config, render};
use mou_core::import::import;
use mou_core::text::t;
use mou_core::tf;
use mou_sys::ui::{self, Answer, TextArea};
use std::path::Path;

/// Reads the JSON settings of another app, shows what does not fit, and asks before it replaces anything.
pub fn import_json(app: &App) {
    let text = t("Choose the JSON file with your settings. mou only reads it.");
    let Some(file) = ui::choose_file(text, None) else { return };
    import_file(app, &file);
}

fn import_file(app: &App, file: &Path) {
    let result = std::fs::read_to_string(file)
        .map_err(|e| tf!("The file cannot be read: {}", e))
        .and_then(|text| import(&text));
    let i = match result {
        Ok(i) => i,
        Err(e) => {
            ui::alert(t("The import did not work"), &e, &[t("OK")], false, None);
            return;
        }
    };
    let lost = i.notes.iter().filter(|n| n.lost).count();
    let near = i.notes.len() - lost;
    let text = match (lost, near) {
        (0, 0) => t("Everything could be converted.").to_string(),
        _ => tf!(
            "{} settings could not be converted, and {} work a little differently. They are listed below.",
            lost,
            near
        ),
    };
    let list: Vec<String> = i
        .notes
        .iter()
        .map(|n| format!("{} {n}", if n.lost { t("Not converted:") } else { t("Different:") }))
        .collect();
    let area = TextArea::new(t("Settings that were not converted exactly"));
    area.set(&list.join("\n\n"), false);
    let view = area.view();
    let extra = (!list.is_empty()).then_some((&view, 520.0, 220.0));
    let answer = ui::alert(
        &tf!("Import {} rules?", i.config.rules.len()),
        &format!(
            "{text} {}",
            t("Your current settings are replaced; you can go back to them on the History page.")
        ),
        &[t("Import"), t("Cancel")],
        false,
        extra,
    );
    if answer == Answer(0)
        && accepts_programs(&i.config)
        && let Err(e) = app.replace_config(render(&i.config))
    {
        ui::alert(t("The import did not work"), &e, &[t("OK")], false, None);
    }
}

/// Saves a copy of the config file.
pub fn export(app: &App) {
    app.save_now();
    let Some(to) = ui::choose_save(t("Save a copy of mou's settings"), "mou-config.toml") else { return };
    let from = app.store.borrow().paths().config();
    if let Err(e) = std::fs::copy(from, to) {
        ui::alert(t("The export did not work"), &e.to_string(), &[t("OK")], false, None);
    }
}

/// A config from somebody else can start programs with a click. The user sees them before that.
fn accepts_programs(c: &Config) -> bool {
    let programs = c.programs();
    if programs.is_empty() {
        return true;
    }
    let area = TextArea::new(t("What the file can start"));
    area.set(&programs.join("\n"), false);
    let view = area.view();
    let answer = ui::alert(
        t("This file can start programs"),
        t(
            "Its buttons run the shell commands and open the files below. Use the file only if you know what they do.",
        ),
        &[t("Cancel"), t("Use the File")],
        true,
        Some((&view, 520.0, 160.0)),
    );
    answer == Answer(1)
}

/// Uses a config file of mou.
pub fn import_mou(app: &App) {
    let Some(file) = ui::choose_file(t("Choose a config file of mou."), None) else { return };
    let r = std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|text| {
        if let Ok(c) = mou_core::config::parse(&text)
            && !accepts_programs(&c)
        {
            return Ok(());
        }
        app.replace_config(text)
    });
    if let Err(e) = r {
        ui::alert(t("The file was not used"), &e, &[t("OK")], false, None);
    }
}

//! Goes back to earlier settings.

use crate::app::App;
use mou_core::text::t;
use mou_store::config::Version;
use mou_sys::ui;

/// With a broken file, the newest version is the one from before the mistake. Otherwise it is the one in use.
fn before(a: &App) -> usize {
    usize::from(a.store.borrow().error().is_none())
}

/// Whether there are settings from before the last change.
pub fn can_undo(a: &App) -> bool {
    a.store.borrow().versions().len() > before(a)
}

pub fn restore(a: &App, v: &Version) {
    let r = a.store.borrow_mut().restore(v);
    match r {
        Ok(()) => a.settings_replaced(),
        Err(e) => {
            ui::alert(t("This version cannot be used"), &e, &[t("OK")], false, None);
        }
    }
}

/// Goes back to the settings from before the last change.
pub fn undo(a: &App) {
    // Text that is still being typed is the last change.
    a.interface.finish_editing();
    a.save_now();
    let versions = a.store.borrow().versions();
    if let Some(v) = versions.get(before(a)) {
        restore(a, v);
    }
}

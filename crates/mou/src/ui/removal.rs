//! Asks before mou is removed, and then hands over to the uninstaller, which outlives the app.

use crate::app::App;
use crate::ui::{setup, transfer};
use mou_core::text::{self, Lang, t};
use mou_store::Paths;
use mou_store::journal::Journal;
use mou_sys::ui::{self, Answer, TextArea};
use mou_uninstall::outside;
use mou_uninstall::plan::{Places, Plan};
use mou_uninstall::run::describe;

pub fn uninstall(app: &App) {
    let bundle = setup::bundle().filter(|b| b.join("Contents/Helpers").join(mou_uninstall::HELPER).is_file());
    let (Some(bundle), Some(places)) = (bundle, Places::of_this_mac()) else {
        ui::alert(t("mou cannot remove itself"), t("It does not run as an app."), &[t("OK")], false, None);
        return;
    };
    let paths = Paths { data: places.data() };
    let journals = [Journal::open(&paths.journal()).0, Journal::open(&paths.hardware_journal()).0];
    let area = TextArea::new(t("What will be removed"));
    area.set(&describe(&Plan::new(&places), &[&journals[0], &journals[1]], places.project.as_deref()));
    loop {
        let view = area.view();
        let answer = ui::alert(
            t("Uninstall mou?"),
            t("This cannot be undone. Your pointer goes back to how it was before mou."),
            &[t("Uninstall"), t("Export Settings…"), t("Cancel")],
            true,
            Some((&view, 420.0, 220.0)),
        );
        match answer {
            Answer(0) => break,
            Answer(1) => transfer::export(app),
            _ => return,
        }
    }
    let started = outside::copy(&bundle).and_then(|helper| {
        std::process::Command::new(helper)
            .args(["--yes", "--window"])
            .args((text::lang() == Lang::Vietnamese).then_some("--vietnamese"))
            .spawn()
    });
    match started {
        Ok(_) => ui::quit(),
        Err(e) => {
            let _ = outside::remove();
            ui::alert(t("The uninstaller did not start"), &e.to_string(), &[t("OK")], true, None);
        }
    }
}

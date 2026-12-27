//! The steps of the uninstallation, in order.

use crate::BUNDLE_ID;
use crate::plan::{Item, Places, Plan};
use crate::remove::delete;
use mou_core::text::{mac, t};
use mou_core::tf;
use mou_store::Paths;
use mou_store::journal::Journal;
use mou_store::undo::{Outcome, setting_name};
use std::path::{Path, PathBuf};

/// Everything that is not a file. Tests replace it.
pub trait System {
    /// Asks mou to end. Returns false if it still runs.
    fn quit_mou(&mut self, apps: &[PathBuf]) -> bool;
    fn restore_pointers(&mut self, journal: &mut Journal) -> Outcome;
    fn restore_hardware(&mut self, journal: &mut Journal) -> Outcome;
    fn unregister_login_item(&mut self, app: Option<&Path>) -> Result<String, String>;
    /// Only the entries of mou. `app` is any copy of it, which macOS needs to find them.
    fn reset_permissions(&mut self, app: Option<&Path>) -> Result<String, String>;
    fn open_permission_settings(&mut self);
    fn forget_app(&mut self, app: &Path) -> Result<(), String>;
    /// Gives macOS a moment to write what it still wants to write.
    fn wait_for_macos(&mut self);
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub done: Vec<String>,
    /// Something that is left over. Makes the uninstaller end with an error.
    pub remaining: Vec<String>,
    /// Things to know that are not a failure.
    pub notes: Vec<String>,
}

impl Report {
    pub fn is_clean(&self) -> bool {
        self.remaining.is_empty()
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        for (title, list) in
            [(t("Done"), &self.done), (t("Still there"), &self.remaining), (t("Good to know"), &self.notes)]
        {
            if !list.is_empty() {
                heading(&mut out, title);
                list.iter().for_each(|l| point(&mut out, l));
            }
        }
        out
    }
}

fn unreadable(folder: &Path) -> String {
    tf!(
        "macOS did not let the uninstaller look into {}. If a copy of mou is in there, delete it in Finder.",
        folder.display()
    )
}

fn heading(out: &mut String, title: &str) {
    *out += &format!("{title}:\n");
}

fn point(out: &mut String, text: &str) {
    *out += &format!("  - {text}\n");
}

/// What the uninstaller would do, for `--dry-run` and the confirmation.
pub fn describe(plan: &Plan, journals: &[&Journal], project: Option<&Path>) -> String {
    let mut out = String::new();
    if journals.iter().any(|j| !j.content().is_empty()) {
        heading(&mut out, t("Settings that go back to their original values"));
    }
    for j in journals {
        for e in &j.content().pointer {
            point(&mut out, &tf!("{} of {}", setting_name(&e.property), e.device.name));
        }
        for e in &j.content().hardware {
            point(&mut out, &tf!("{} of {}", setting_name(&e.setting), e.device.name));
        }
    }
    heading(&mut out, t("Files that will be deleted"));
    if plan.is_empty() {
        point(&mut out, t("none were found"));
    }
    for i in &plan.data {
        point(&mut out, &format!("{} ({})", i.path.display(), i.what));
    }
    for a in &plan.apps {
        point(&mut out, &format!("{} ({})", a.display(), t("the app")));
    }
    heading(&mut out, t("Also removed"));
    point(&mut out, t("the login item"));
    point(&mut out, &tf!("permission entries of {}, and of no other app", BUNDLE_ID));
    point(&mut out, t("the registration of the app with macOS"));
    for u in &plan.unreadable {
        out += &format!("{}\n", unreadable(u));
    }
    out += t("Not touched: other apps, their settings, and their permissions.");
    out += "\n";
    if let Some(p) = project.filter(|p| p.exists()) {
        out += &tf!("The project folder stays: {}", p.display());
        out += "\n";
    }
    out
}

/// The folder a path must be in. `None` for places where the uninstaller does not delete.
fn root_of<'a>(places: &'a Places, path: &Path) -> Option<&'a Path> {
    let roots = [&places.home, &places.applications];
    roots.into_iter().chain(&places.temporary).map(PathBuf::as_path).find(|r| path.starts_with(r))
}

fn remove(places: &Places, path: &Path, r: &mut Report) {
    let result = match root_of(places, path) {
        Some(root) => delete(root, path).map_err(|e| e.to_string()),
        None => Err(t("it is in an unexpected place, please delete it by hand").into()),
    };
    match result {
        Ok(()) => r.done.push(tf!("deleted {}", path.display())),
        Err(e) => r.remaining.push(format!("{}: {e}", path.display())),
    }
}

/// Removes mou. Can be run again after an interruption: every step first looks at what is there.
pub fn uninstall(places: &Places, sys: &mut dyn System) -> Report {
    let mut r = Report::default();
    let plan = Plan::new(places);
    let all_apps: Vec<PathBuf> = plan.apps.iter().chain(&plan.project_apps).cloned().collect();

    // While mou runs, it would change settings again. If it does not stop, nothing else may happen.
    if !sys.quit_mou(&all_apps) {
        r.remaining.push(t("mou is still running. Quit it and start the uninstaller again.").into());
        return r;
    }
    r.done.push(t("mou has quit").into());

    let paths = Paths { data: places.data() };
    let (mut pointers, problem) = Journal::open(&paths.journal());
    r.remaining.extend(problem);
    let (mut hardware, problem) = Journal::open(&paths.hardware_journal());
    r.remaining.extend(problem);
    for o in [sys.restore_pointers(&mut pointers), sys.restore_hardware(&mut hardware)] {
        r.done.extend(o.restored.into_iter().map(|s| tf!("restored: {}", s)));
        r.remaining.extend(o.remaining);
    }

    // These two need the app, so they come before deleting it.
    match sys.unregister_login_item(all_apps.first().map(PathBuf::as_path)) {
        Ok(t) => r.done.push(t),
        Err(e) => r.remaining.push(tf!("login item: {}", e)),
    }
    match sys.reset_permissions(all_apps.first().map(PathBuf::as_path)) {
        Ok(t) => r.done.push(t),
        Err(e) => {
            r.remaining.push(tf!(
                "permission entries could not be reset ({}). Remove mou by hand in System Settings: {} > {}.",
                e,
                mac("Privacy & Security"),
                mac("System & App Protection Override")
            ));
            sys.open_permission_settings();
        }
    }

    // macOS writes some files only after mou has quit, such as empty preferences. So the list is made anew,
    // until nothing comes back.
    for _ in 0..3 {
        let now = Plan::new(places).data;
        let untried = |i: &&Item| !r.remaining.iter().any(|l| l.starts_with(&i.path.display().to_string()));
        let open: Vec<Item> = now.iter().filter(untried).cloned().collect();
        if open.is_empty() {
            break;
        }
        for i in &open {
            remove(places, &i.path, &mut r);
        }
        sys.wait_for_macos();
    }
    for a in &all_apps {
        if let Err(e) = sys.forget_app(a) {
            r.notes.push(tf!("macOS may still list {} for a while: {}", a.display(), e));
        }
    }
    for a in &plan.apps {
        remove(places, a, &mut r);
    }

    // Look again instead of trusting the steps above.
    let after = Plan::new(places);
    for p in after.data.iter().map(|i| &i.path).chain(&after.apps) {
        let text = p.display().to_string();
        if !r.remaining.iter().any(|l| l.starts_with(&text)) {
            r.remaining.push(tf!("{}: it is still there", text));
        }
    }
    for a in &after.locked_apps {
        r.remaining.push(tf!(
            "{}: macOS does not let the uninstaller look into it. If this is mou, delete it in Finder.",
            a.display()
        ));
    }
    r.notes.extend(after.unreadable.iter().map(|u| unreadable(u)));
    r.notes.push(t("The macOS system log may still contain lines about mou. They cannot be removed one by one and expire on their own.").into());
    r.notes.push(
        t("Time Machine backups keep copies of mou's files until the backups themselves are deleted.").into(),
    );
    if let Some(p) = places.project.as_ref().filter(|p| p.exists()) {
        r.notes.push(tf!("The project folder is still there: {}. It holds the source code, the tools, and the built app. You can delete it.", p.display()));
    }
    r
}

//! The uninstaller as a program. mou starts it from its settings window, and `uninstall.sh` in a terminal.
#![forbid(unsafe_code)]

use mou_core::config::{Language, parse};
use mou_core::text::{self, Lang, t};
use mou_core::tf;
use mou_store::Paths;
use mou_store::journal::Journal;
use mou_sys::ui::{self, TextArea};
use mou_uninstall::outside;
use mou_uninstall::plan::{Places, Plan};
use mou_uninstall::run::{describe, uninstall};
use mou_uninstall::system::Mac;
use std::io::{IsTerminal, Write};

/// The language of mou, and otherwise the one of macOS. mou passes its own along.
fn language(paths: &Paths, vietnamese: bool) -> Lang {
    let config =
        std::fs::read_to_string(paths.config()).ok().and_then(|t| parse(&t).ok()).unwrap_or_default();
    match config.general.language {
        _ if vietnamese => Lang::Vietnamese,
        Language::Vietnamese => Lang::Vietnamese,
        Language::English => Lang::English,
        Language::System => ui::system_language(),
    }
}

/// “yes” always works, whatever the language is.
fn agreed(answer: &str) -> bool {
    let a = answer.to_lowercase();
    a == "yes" || (text::lang() == Lang::Vietnamese && ["có", "co"].contains(&a.as_str()))
}

const HELP: &str = "Removes mou from this Mac.
  --dry-run   only list what would be removed
  --yes       do not ask
  --window    show the result in a window
  --vietnamese  speak Vietnamese, whatever the settings say";

fn ask(question: &str) -> String {
    print!("{question} ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    line.trim().to_string()
}

/// Offers to save the settings. Returns false if that did not work.
fn export(paths: &Paths) -> bool {
    if !paths.config().is_file() {
        return true;
    }
    let to = ask(t("Save a copy of your settings first? Type a file name, or press Return to skip:"));
    if to.is_empty() {
        return true;
    }
    // Never replaces a file.
    let copy = std::fs::read(paths.config()).and_then(|t| std::fs::File::create_new(&to)?.write_all(&t));
    match &copy {
        Ok(()) => println!("{}", tf!("Saved to {}", to)),
        Err(e) => eprintln!("{}", tf!("{}: {}. Nothing was removed.", to, e)),
    }
    copy.is_ok()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    if let Some(a) =
        args.iter().find(|a| !["--dry-run", "--yes", "--window", "--vietnamese"].contains(&a.as_str()))
    {
        let help = a == "--help";
        println!("{HELP}");
        std::process::exit(if help { 0 } else { 2 });
    }
    let Some(places) = Places::of_this_mac() else {
        eprintln!("{}", t("The home folder is unknown."));
        std::process::exit(2);
    };
    let paths = Paths { data: places.data() };
    text::set(language(&paths, has("--vietnamese")));
    text::set_macos(ui::macos_language());
    if !has("--yes") || has("--dry-run") {
        let (pointers, hardware) =
            (Journal::open(&paths.journal()).0, Journal::open(&paths.hardware_journal()).0);
        println!("{}", describe(&Plan::new(&places), &[&pointers, &hardware], places.project.as_deref()));
        if has("--dry-run") {
            println!("{}", t("Nothing was changed."));
            return;
        }
        if !std::io::stdin().is_terminal() {
            eprintln!("{}", t("Nothing was removed. Start this in a terminal, or add --yes."));
            std::process::exit(2);
        }
        if !export(&paths) || !agreed(&ask(t("Remove mou? Type yes:"))) {
            println!("{}", t("Nothing was removed."));
            std::process::exit(2);
        }
    }
    // Read now, because the app is gone when the window opens.
    ui::use_icon(&outside::icon());
    let report = uninstall(&places, &mut Mac);
    println!("{}", report.text());
    if has("--window") {
        let area = TextArea::new(t("What was removed"));
        area.set(&report.text());
        let title =
            if report.is_clean() { t("mou was removed") } else { t("Some parts of mou are still there") };
        ui::alert(title, "", &[t("OK")], !report.is_clean(), Some((&area.view(), 420.0, 220.0)));
    }
    // This program may be the copy that mou made for the window. It is the last thing to go.
    if let Err(e) = outside::remove() {
        eprintln!("{}: {e}", outside::folder().display());
    }
    std::process::exit(i32::from(!report.is_clean()));
}

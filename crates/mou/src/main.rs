//! Starts mou.
#![forbid(unsafe_code)]

use mou::app::on_event;
use mou::rehearsal;
use mou_store::Paths;
use mou_sys::{signal, ui};
use std::time::Duration;

/// Makes sure that only one mou changes events. The lock is on the data folder itself, so it leaves no file.
fn only_one(updating: bool) -> Option<std::fs::File> {
    let folder = Paths::from_env()?.data;
    std::fs::create_dir_all(&folder).ok()?;
    let f = std::fs::File::open(&folder).ok()?;
    // During an update the previous process waits for all buttons to be released.
    // Stop waiting if the old process rolled back in the meantime.
    for attempt in 0.. {
        match f.try_lock() {
            Ok(()) => return Some(f),
            Err(std::fs::TryLockError::Error(_)) => break,
            Err(std::fs::TryLockError::WouldBlock) => {}
        }
        if updating && !mou::update::installed_here() || !updating && attempt >= 49 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

/// Prints the JSON settings of another app as a config for mou, and what could not be converted. Only reads the file.
fn convert(file: &str) -> i32 {
    let result = std::fs::read_to_string(file)
        .map_err(|e| e.to_string())
        .and_then(|t| mou_core::import::import(&t).map_err(|e| e.to_string()));
    match result {
        Ok(i) => {
            println!("{}", mou_core::config::render(&i.config));
            for n in &i.notes {
                eprintln!("{} {n}", if n.lost { "not converted:" } else { "different:" });
            }
            0
        }
        Err(e) => {
            eprintln!("{file}: {e}");
            1
        }
    }
}

/// Looks for mistakes in a config file, without starting anything.
fn check(file: &str) -> i32 {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{file}: {e}");
            return 2;
        }
    };
    match mou_core::config::parse(&text) {
        Ok(_) => {
            println!("{file}: no mistakes");
            0
        }
        Err(e) => {
            eprintln!("{file}:{}:{}: {}\n  {}", e.line, e.column, e.message, e.source.trim());
            1
        }
    }
}

/// Removes the login item. Only the app itself can do that, so the uninstaller starts it for this.
fn unregister_login_item() -> i32 {
    use mou_sys::login::{LoginItem, set, status};
    if matches!(status(), LoginItem::Off | LoginItem::Unavailable) {
        println!("there was no login item");
        return 0;
    }
    let result = set(false);
    if matches!(status(), LoginItem::On | LoginItem::NeedsApproval) {
        eprintln!("{}", result.err().unwrap_or_else(|| "macOS still lists it".into()));
        return 1;
    }
    println!("the login item was removed");
    0
}

const HELP: &str =
    "mou changes how your mouse scrolls, points, and clicks. Without options, it opens the app.
  --check FILE    look for mistakes in a config file
  --convert FILE  print JSON settings with `schemes` as a config for mou
  --version       print the version
  --help          print this text";

/// Marks a copy that was opened by another one, so that this can never go on forever.
const OPENED: &str = "--opened";

/// Opens the app like the Finder does. Started from a terminal, it would lack its own permission.
fn open_properly() -> bool {
    mou::ui::bundle().is_some_and(|b| {
        let mut c = std::process::Command::new("/usr/bin/open");
        c.arg(b).args(["--args", OPENED]).status().is_ok_and(|s| s.success())
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--version") {
        println!("mou {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    match &args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--check", file] => std::process::exit(check(file)),
        ["--convert", file] => std::process::exit(convert(file)),
        [mou_uninstall::system::UNREGISTER] => std::process::exit(unregister_login_item()),
        [mou::update::RELAUNCH] => {}
        ["--help" | "-h"] => return println!("{HELP}"),
        // macOS adds options of its own, which start with a single dash.
        [o, ..] if o.starts_with("--") && ![OPENED, mou::ui::AGAIN].contains(o) => {
            eprintln!("{HELP}");
            std::process::exit(2);
        }
        _ => {}
    }
    let development = std::env::var_os("MOU_HOME").is_some();
    let updating = args.first().is_some_and(|a| a == mou::update::RELAUNCH);
    if !development
        && !updating
        && !args.iter().any(|a| a == OPENED)
        && mou_sys::permission::counts_as_another_app()
        && open_properly()
    {
        return;
    }
    // Threads inherit blocked signals, so this has to come first.
    signal::on_terminate(|| ui::on_main(ui::quit));
    if updating && !mou::update::acknowledge() {
        return;
    }
    let Some(_lock) = only_one(updating) else {
        eprintln!("mou is already running");
        std::process::exit(1);
    };
    if updating && !mou::update::installed_here() {
        // The previous process had to roll back while this copy was starting.
        return;
    }
    // Both switches exist for automated checks and do nothing in a normal start.
    #[cfg(debug_assertions)]
    let snapshots = std::env::var_os("MOU_SNAPSHOTS").filter(|_| development).map(std::path::PathBuf::from);
    let rehearse = development && std::env::var_os("MOU_REHEARSE").is_some();
    ui::run(move |e| {
        on_event(e);
        if e == ui::Event::Started && rehearse {
            rehearsal::start();
        }
        #[cfg(debug_assertions)]
        if let (ui::Event::Started, Some(folder)) = (e, &snapshots) {
            mou::app::with(|a| a.interface.snapshots(a, folder));
            ui::quit();
        }
    });
}

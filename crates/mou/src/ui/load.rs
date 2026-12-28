//! What the windows cost in CPU time and memory. Only in development builds.

use super::{Interface, window};
use crate::app::App;
use crate::threads::News;
use mou_core::engine::Trace;
use mou_core::types::{MS, Ns, SEC};
use mou_sys::prefs::{instructions, resources};
use mou_sys::{runloop, time};

/// How long each part is watched.
const WHILE: Ns = 3 * SEC;

/// Lets the interface work, and calls `f` every 8 ms, as often as a usual mouse reports.
fn run(during: Ns, mut f: impl FnMut(u32)) {
    let start = time::now();
    let mut i = 0;
    while time::now() - start < during {
        let next = start + Ns::from(i + 1) * 8 * MS;
        runloop::tidily(|| {
            while time::now() < next {
                runloop::run_for(next.saturating_sub(time::now()));
            }
            f(i);
        });
        i += 1;
    }
}

impl Interface {
    /// One line for each part: its share of one CPU core, which depends much on the kind of core, its work, and the memory
    /// after it.
    pub fn measure(&self, app: &App, file: &std::path::Path) {
        let mut out: Vec<String> = Vec::new();
        let mut part = |name: &str, during: Ns, first: &dyn Fn(), f: &mut dyn FnMut(u32)| {
            let ((_, before), work) = (resources(), instructions());
            let start = time::now();
            runloop::tidily(first);
            let opened = resources().1 - before;
            run(during, f);
            let (memory, after) = resources();
            let work = (instructions() - work) as f64 / 1e6;
            let share = (after - before) as f64 / (time::now() - start) as f64 * 100.0;
            let line = format!(
                "{name:<34} {share:>5.1} %   {work:>7.0} M instructions   first {:>6.1} ms   {:>6.1} MB",
                opened as f64 / 1e6,
                memory as f64 / 1_048_576.0
            );
            out.push(line);
            // At once, to see from outside which part is running.
            let _ = std::fs::write(file, out.join("\n"));
        };
        part("no window", SEC, &|| (), &mut |_| ());
        part("the window opens", 2 * SEC, &|| self.show_window(app, Some("scrolling")), &mut |_| ());
        let Some(main) = self.main.borrow().clone() else { return };
        part("nothing happens", WHILE, &|| (), &mut |_| ());
        for page in window::PAGES {
            part(page, SEC, &|| self.show_window(app, Some(page)), &mut |_| ());
        }
        for round in 1..=3 {
            let all = || {
                for page in window::PAGES.repeat(4) {
                    runloop::tidily(|| self.show_window(app, Some(page)));
                    run(30 * MS, |_| ());
                }
            };
            part(&format!("all pages, 4 times, round {round}"), SEC, &all, &mut |_| ());
        }
        let refresh = || (0..100).for_each(|_| runloop::tidily(|| app.refresh()));
        part("100 updates of a page", SEC, &refresh, &mut |_| ());
        let slide = || {
            runloop::tidily(|| self.show_window(app, Some("pointer")));
            for i in 0..100 {
                runloop::tidily(|| {
                    app.edit(|c| {
                        if let Some(r) = c.rules.first_mut() {
                            r.pointer.slow_factor = Some(0.2 + f64::from(i) / 200.0);
                        }
                    });
                });
                run(2 * MS, |_| ());
            }
        };
        part("100 steps of a slider", SEC, &slide, &mut |_| ());

        part(
            "the path of a notch, repeated",
            WHILE,
            &|| self.show_window(app, Some("scrolling")),
            &mut |i| {
                if i % 125 == 0 {
                    main.window().click("Turn One Notch");
                }
            },
        );
        let pictures = runloop::tidily(|| {
            self.show_window(app, Some("pointer"));
            main.window().pictures()
        });
        part("the pointer trail", WHILE, &|| (), &mut |i| {
            let a = f64::from(i) / 25.0;
            let (x, y) = (260.0 + 200.0 * a.sin(), 84.0 + 60.0 * (a * 1.7).cos());
            pictures.iter().for_each(|p| p.point_at(x, y));
        });
        drop(pictures);
        part("the trail is gone", WHILE, &|| run(2 * SEC, |_| ()), &mut |_| ());
        part(
            "the inspector, turning the wheel",
            WHILE,
            &|| self.show_window(app, Some("inspector")),
            &mut |i| {
                // The event thread collects them for a tenth of a second.
                if i % 12 == 0 {
                    app.news(News::Traces((0..4).map(|n| made_up(i + n)).collect()));
                }
            },
        );
        part("the inspector, nothing happens", WHILE, &|| (), &mut |_| ());
        part("the settings of mou", SEC, &|| self.show_settings(app, None), &mut |_| ());
        drop(main);
        let close = || {
            let (main, prefs) = (self.main.borrow().clone(), self.prefs.borrow().clone());
            prefs.iter().for_each(|p| p.window().close());
            main.iter().for_each(|m| m.window().close());
        };
        part("all windows are closed", 3 * SEC, &close, &mut |_| ());
        part("100 updates without a window", SEC, &refresh, &mut |_| ());
        for round in 1..=3 {
            let all = || {
                for page in window::PAGES {
                    self.show_window(app, Some(page));
                    run(30 * MS, |_| ());
                }
                self.show_settings(app, None);
                run(30 * MS, |_| ());
            };
            part(&format!("opened again, round {round}"), SEC / 2, &all, &mut |_| ());
            part("  and closed", 2 * SEC, &close, &mut |_| ());
        }
    }
}

fn made_up(i: u32) -> Trace {
    Trace {
        t: time::now(),
        device: None,
        input: format!("wheel vertical {:+} notches, {:+.1} lines", 1 + i % 3, f64::from(i % 7)),
        rules: vec![0],
        output: format!("scrolls {} px vertical", i % 90),
    }
}

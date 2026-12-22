mod apps;
mod geometry;
#[cfg(test)]
mod gui_test;
mod history;
mod i18n;
mod ipc;
mod kdl;
mod lists;
mod look;
mod monitors;
mod noctalia;
mod profiles;
mod spec;
mod store;
mod theme;
mod tools;
mod transfer;
mod ui;

use adw::prelude::*;
use i18n::t;
use std::path::Path;
use std::process::ExitCode;

pub const APP_ID: &str = "dev.niri.Settings";

fn help() -> &'static str {
    t(
        "niri-settings [--page NAME]\n\nWithout a window, e.g. on a fresh system:\n  --export FILE.tar.gz        pack the niri config (with Noctalia settings, fonts and icons)\n  --import FILE [--screens]   import; --screens also takes the screen settings\n  --check                     look for problems\n  --watch                     switch screen profiles in the background (started by the app)\n  --version",
        "niri-settings [--page NAME]\n\nOhne Fenster, z. B. auf einem frischen System:\n  --export DATEI.tar.gz        niri-Config (mit Noctalia-Einstellungen, Schrift und Icons) packen\n  --import DATEI [--screens]   importieren; --screens übernimmt auch die Bildschirme\n  --check                      nach Problemen suchen\n  --watch                      Bildschirm-Profile im Hintergrund umschalten (startet die App selbst)\n  --version",
    )
}

fn cli(a: &[String]) -> Option<Result<(), String>> {
    let root = store::config_home().join("niri");
    let file = || a.get(1).filter(|f| !f.starts_with("--")).ok_or_else(|| help().to_string());
    Some(match a.first()?.as_str() {
        "--version" => {
            println!("niri-settings {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "--watch" => profiles::watch(),
        "--help" | "-h" => {
            println!("{}", help());
            Ok(())
        }
        "--export" => file().and_then(|f| transfer::export(&root, Path::new(f), true, look::export().as_deref())).map(|n| println!("{n} {}", t("files saved", "Dateien gespeichert"))),
        "--import" => file().and_then(|f| {
            let stamp = ui::stamp();
            let p = transfer::plan(Path::new(f), &root)?;
            let b = transfer::run(&p, &root, a.iter().any(|x| x == "--screens"), true, &stamp)?;
            if let Some(b) = b {
                println!("{} {}", t("Backup:", "Sicherung:"), transfer::describe(&b));
            }
            println!("{}", t("Imported", "Importiert"));
            if let Some(v) = &p.look {
                look::apply(v, &stamp).iter().for_each(|e| println!("- {e}"));
                look::missing(v).iter().for_each(|m| println!("- {}: {m}", t("Font or theme missing", "Schrift oder Design fehlt")));
            }
            // Der Helfer liegt hier vielleicht woanders.
            let mut st = store::Store::open(root.clone());
            if profiles::autostart(&mut st, !profiles::Book::load(&root).0.is_empty()) && st.flush().is_ok() {
                st.save();
            }
            tools::report(&store::Store::open(root.clone())).iter().for_each(|l| println!("- {l}"));
            Ok(())
        }),
        "--check" => {
            let r = tools::report(&store::Store::open(root));
            r.iter().for_each(|l| println!("- {l}"));
            if r.is_empty() {
                println!("{}", t("Everything looks good", "Alles in Ordnung"));
                Ok(())
            } else {
                Err(String::new())
            }
        }
        _ => return None,
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(r) = cli(&args) {
        return match r {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                if !e.is_empty() {
                    eprintln!("{e}");
                }
                ExitCode::FAILURE
            }
        };
    }
    let want = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).cloned();
    let start = ui::NAV.iter().flat_map(|g| g.1).map(|p| p.0).find(|p| Some(*p) == want.as_deref()).unwrap_or("monitors");
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(move |app| match app.active_window() {
        Some(w) => w.present(),
        None => {
            ui::build(app, start);
        }
    });
    app.run_with_args::<&str>(&[]).into()
}

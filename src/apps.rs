//! Fehlende Programme durch installierte ersetzen.
use crate::i18n::t;
use crate::kdl::Node;
use crate::store::{Loc, Store, find_program};
use crate::transfer;
use crate::ui::{U, info_row};
use adw::prelude::*;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub name: String,
    pub cmd: Vec<String>,
    pub cats: Vec<String>,
}

const GROUPS: &[(&str, &[&str])] = &[
    ("WebBrowser", &["firefox", "firefox-bin", "brave", "brave-bin", "brave-browser", "brave-browser-stable", "chromium", "google-chrome-stable", "librewolf", "vivaldi", "zen", "zen-browser", "floorp", "epiphany", "falkon", "qutebrowser"]),
    ("TerminalEmulator", &["ghostty", "foot", "footclient", "kitty", "alacritty", "wezterm", "konsole", "gnome-terminal", "kgx", "ptyxis", "xterm", "rio", "xfce4-terminal"]),
    ("FileManager", &["thunar", "nautilus", "dolphin", "luciole", "nemo", "pcmanfm", "pcmanfm-qt", "caja", "cosmic-files"]),
    ("TextEditor", &["gedit", "kate", "kwrite", "gnome-text-editor", "mousepad", "code", "codium", "zeditor"]),
    ("Audio", &["spotify", "rhythmbox", "strawberry", "elisa", "amberol"]),
    ("InstantMessaging", &["discord", "vesktop", "telegram-desktop", "signal-desktop", "element-desktop"]),
];
fn category(prog: &str) -> Option<&'static str> {
    let p = prog.rsplit('/').next().unwrap_or(prog).to_lowercase();
    GROUPS.iter().find(|g| g.1.contains(&p.as_str())).map(|g| g.0)
}

/// Befehl ohne die Platzhalter %U, %f …
fn command(exec: &str) -> Option<Vec<String>> {
    let v: Vec<String> = shlex::split(exec)?.into_iter().filter(|w| !(w.len() == 2 && w.starts_with('%')) && !w.starts_with("@@")).map(|w| w.replace("%%", "%")).collect();
    (!v.is_empty()).then_some(v)
}
fn parse(text: &str) -> Option<App> {
    let mut m: HashMap<&str, &str> = HashMap::new();
    let mut here = false;
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') {
            here = l == "[Desktop Entry]";
        } else if let Some((k, v)) = l.split_once('=').filter(|_| here) {
            m.entry(k.trim()).or_insert(v.trim());
        }
    }
    let yes = |k: &str| m.get(k) == Some(&"true");
    if yes("NoDisplay") || yes("Hidden") || yes("Terminal") || m.get("Type").is_some_and(|t| *t != "Application") {
        return None;
    }
    let cmd = command(m.get("Exec")?)?;
    find_program(&cmd[0])?;
    Some(App { name: m.get("Name")?.to_string(), cmd, cats: m.get("Categories").unwrap_or(&"").split(';').map(String::from).collect() })
}
fn dirs() -> Vec<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let mut v = vec![std::env::var_os("XDG_DATA_HOME").filter(|x| !x.is_empty()).map_or_else(|| home.join(".local/share"), PathBuf::from)];
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    v.extend(data.split(':').chain(["/usr/local/share", "/usr/share", "/var/lib/flatpak/exports/share"]).filter(|d| !d.is_empty()).map(PathBuf::from));
    // Im AppImage steht dessen eigener Ordner mit in der Liste.
    let own = std::env::var_os("APPDIR").filter(|d| !d.is_empty()).map(PathBuf::from);
    v.retain(|d| own.as_ref().is_none_or(|o| !d.starts_with(o)));
    v.into_iter().map(|d| d.join("applications")).collect()
}
pub fn installed(dirs: &[PathBuf]) -> Vec<App> {
    let mut v: Vec<App> = vec![];
    for d in dirs {
        for p in std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "desktop")) {
            if let Some(a) = std::fs::read_to_string(&p).ok().as_deref().and_then(parse) {
                if !v.iter().any(|b| b.cmd == a.cmd) {
                    v.push(a);
                }
            }
        }
    }
    v.sort_by_key(|a| a.name.to_lowercase());
    v
}

/// Alle Stellen, die `old` starten, auf `app` umstellen. Gibt die Anzahl zurück.
pub fn replace(st: &mut Store, old: &str, app: &App, page: &'static str) -> usize {
    fn go(nodes: &[Node], old: &str, parent: Option<&Node>, out: &mut Vec<(Node, Option<Node>)>) {
        for n in nodes.iter().filter(|n| !n.disabled) {
            if n.name.starts_with("spawn") {
                let mut v = vec![];
                transfer::commands(std::slice::from_ref(n), "x", &mut v);
                if v.iter().any(|x| x.0 == old) {
                    out.push((n.clone(), parent.cloned()));
                }
            } else if let Some(c) = &n.children {
                go(c, old, Some(n), out);
            }
        }
    }
    let mut n = 0;
    // Nach jeder Änderung verschieben sich die Positionen, deshalb immer neu suchen.
    while n < 200 {
        let hit = st.tops(&["binds", "spawn-at-startup", "spawn-sh-at-startup", "switch-events"]).into_iter().filter(|l| st.modifiable(l.doc)).find_map(|l| {
            let mut v = vec![];
            go(std::slice::from_ref(&l.node), old, None, &mut v);
            v.into_iter().next().map(|(a, b)| (l.doc, a, b))
        });
        let Some((doc, node, bind)) = hit else { break };
        let desc = format!("{old} → {}", app.name);
        let args: Vec<String> = node.args.iter().map(|a| a.value.text()).collect();
        let new: Vec<String> = if node.name.starts_with("spawn-sh") {
            let cmd = shlex::try_join(app.cmd.iter().map(String::as_str)).unwrap_or_else(|_| app.cmd[0].clone());
            vec![args[0].replacen(old, &cmd, 1)]
        } else {
            // Optionen gehören zum alten Programm, Adressen und Dateien können bleiben.
            app.cmd.iter().cloned().chain(args[1..].iter().filter(|a| !a.starts_with('-')).cloned()).collect()
        };
        st.set_args(&Loc { doc, node }, &new.iter().map(|a| a.as_str().into()).collect::<Vec<_>>(), page, &desc);
        // Beschriftung in der Kürzel-Übersicht nachziehen; sie steht vor dem Befehl.
        if let Some((l, title)) = bind.and_then(|b| st.at(doc, b.start)).and_then(|l| { let x = l.node.prop("hotkey-overlay-title")?.text(); Some((l, x)) }) {
            let low = title.to_lowercase();
            if let Some(p) = low.find(&old.to_lowercase()).filter(|_| low.len() == title.len()) {
                let x = format!("{}{}{}", &title[..p], app.name, &title[p + old.len()..]);
                st.set_prop(&l, "hotkey-overlay-title", x.as_str().into(), page, &desc);
            }
        }
        n += 1;
        // Startet das neue Programm genauso, würde die Suche nie enden.
        if app.cmd[0] == old {
            break;
        }
    }
    n
}

pub fn dialog(ui: &U, old: &str) {
    let all = installed(&dirs());
    let cat = category(old);
    let (best, rest): (Vec<App>, Vec<App>) = all.into_iter().partition(|a| cat.is_some_and(|c| a.cats.iter().any(|x| x == c)));
    let d = ui.dialog(&format!("{old} {}", t("is not installed", "ist nicht installiert")), t("Which program should be used instead?", "Welches Programm soll stattdessen benutzt werden?"), &[("cancel", t("Cancel", "Abbrechen"))]);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let search = gtk::SearchEntry::builder().placeholder_text(t("Search…", "Suchen …")).build();
    b.append(&search);
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 18);
    let mut rows = vec![];
    for (title, apps) in [(t("Suggestions", "Passend"), best), (t("All programs", "Alle Programme"), rest)] {
        if apps.is_empty() {
            continue;
        }
        let g = adw::PreferencesGroup::builder().title(title).build();
        for a in apps {
            let r = info_row(&a.name, &a.cmd.join(" "));
            r.set_subtitle_lines(1);
            r.set_activatable(true);
            let key = format!("{} {}", a.name, a.cmd.join(" ")).to_lowercase();
            let (u, d, old) = (ui.clone(), d.clone(), old.to_string());
            r.connect_activated(move |_| {
                let mut n = 0;
                u.act(|s| n = replace(s, &old, &a, "check"));
                u.toast(&if n > 0 { format!("{old} → {} ({n}×)", a.name) } else { t("Nothing could be changed, the file is read-only", "Nichts geändert, die Datei ist schreibgeschützt").into() });
                u.rebuild("check");
                d.close();
            });
            g.add(&r);
            rows.push((r, key));
        }
        inner.append(&g);
    }
    if rows.is_empty() {
        inner.append(&gtk::Label::new(Some(t("No programs found", "Keine Programme gefunden"))));
    }
    b.append(&gtk::ScrolledWindow::builder().child(&inner).min_content_height(340).min_content_width(380).hscrollbar_policy(gtk::PolicyType::Never).build());
    search.connect_search_changed(move |e| {
        let q = e.text().to_lowercase();
        rows.iter().for_each(|(r, k)| r.set_visible(k.contains(&q)));
    });
    d.set_extra_child(Some(&b));
    d.present(Some(&ui.win));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn desktop_files() {
        let d = std::env::temp_dir().join(format!("ns-apps-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let w = |n: &str, x: &str| fs::write(d.join(n), format!("[Desktop Entry]\nType=Application\n{x}\n[Desktop Action new]\nName=Neu\nExec=sh neu\n")).unwrap();
        w("a.desktop", "Name=Brave\nExec=/bin/sh --x %U\nCategories=Network;WebBrowser;");
        w("b.desktop", "Name=Weg\nExec=gibtsnicht");
        w("c.desktop", "Name=Versteckt\nExec=sh\nNoDisplay=true");
        let v = installed(&[d]);
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].name.as_str(), v[0].cmd.join(" ").as_str()), ("Brave", "/bin/sh --x"));
        assert_eq!(category("firefox"), Some("WebBrowser"));
    }
    #[test]
    fn replace_everywhere() {
        let d = std::env::temp_dir().join(format!("ns-repl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("config.kdl"), "spawn-sh-at-startup \"firefox --headless && true\"\nspawn-at-startup \"foot\"\nbinds {\n    Mod+B hotkey-overlay-title=\"Open Browser: firefox\" repeat=false { spawn \"firefox\"; }\n    Mod+N { spawn \"firefox\" \"--new-window\" \"https://niri.dev\"; }\n}\ninclude \"niri-settings.kdl\"\n").unwrap();
        fs::write(d.join("niri-settings.kdl"), "").unwrap();
        let mut st = Store::with(d.clone(), true, d.join("j"));
        let a = App { name: "Brave".into(), cmd: vec!["brave-browser".into(), "--ozone".into()], cats: vec![] };
        assert_eq!(replace(&mut st, "firefox", &a, "check"), 3);
        st.flush().unwrap();
        st.validate().unwrap();
        let x = fs::read_to_string(d.join("config.kdl")).unwrap();
        assert!(!x.contains("firefox"), "{x}");
        for w in ["title=\"Open Browser: Brave\" repeat=false { spawn \"brave-browser\" \"--ozone\"; }", "spawn \"brave-browser\" \"--ozone\" \"https://niri.dev\"", "\"brave-browser --ozone --headless && true\"", "spawn-at-startup \"foot\""] {
            assert!(x.contains(w), "{w}\n{x}");
        }
        st.discard().unwrap();
        assert!(fs::read_to_string(d.join("config.kdl")).unwrap().contains("Open Browser: firefox"));
    }
}

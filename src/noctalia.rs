//! niri so einstellen, wie es die Noctalia-Doku (v5) empfiehlt.
use crate::i18n::t;
use crate::ipc;
use crate::kdl::Node;
use crate::lists::{bind_key, set_bind};
use crate::spec::Kind;
use crate::store::{Loc, Store, find_program};
use crate::ui::{U, combo, esc, group, info_row, spin, text_btn};
use adw::prelude::*;
use gtk::{gio, glib};
use std::time::Duration;

const PG: &str = "noctalia";
const BINDS: &[(&str, &str, &str, &str, bool)] = &[
    ("Mod+Space", "Launcher", "Programmstarter", "panel-toggle launcher", false),
    ("Mod+S", "Control center", "Kontrollzentrum", "panel-toggle control-center", false),
    ("Mod+Comma", "Noctalia settings", "Noctalia-Einstellungen", "settings-toggle", false),
    ("XF86AudioRaiseVolume", "Volume up", "Lauter", "volume-up", true),
    ("XF86AudioLowerVolume", "Volume down", "Leiser", "volume-down", true),
    ("XF86AudioMute", "Mute", "Stumm", "volume-mute", true),
    ("XF86MonBrightnessUp", "Brightness up", "Heller", "brightness-up", true),
    ("XF86MonBrightnessDown", "Brightness down", "Dunkler", "brightness-down", true),
];
const BLUR_NS: &str = r##"^noctalia-(bar-[^"]+|notification|dock|panel|attached-panel|osd)$"##;

fn ns(n: &Node, f: impl Fn(&str) -> bool) -> bool {
    n.kids_named("match").any(|m| m.prop("namespace").is_some_and(|v| f(&v.text())))
}
fn bare(n: &Node) -> bool {
    n.child("match").is_none()
}
fn round(n: &Node) -> bool {
    bare(n) && n.child("geometry-corner-radius").is_some()
}
fn radius(s: &Store) -> f64 {
    rules(s, "window-rule", round).last().and_then(|l| l.node.child("geometry-corner-radius")?.arg0()?.num()).unwrap_or(0.)
}
fn floating(n: &Node) -> bool {
    n.kids_named("match").any(|m| m.prop("app-id").is_some_and(|v| v.text().contains("dev.noctalia.Noctalia")))
}
fn blur_window(n: &Node) -> bool {
    bare(n) && n.child("background-effect").is_some()
}
fn blur_bar(n: &Node) -> bool {
    ns(n, |s| s.starts_with("^noctalia-(bar-"))
}
fn wallpaper(n: &Node) -> bool {
    ns(n, |s| s.starts_with("^noctalia-wallpaper"))
}
fn backdrop(n: &Node) -> bool {
    ns(n, |s| s.starts_with("^noctalia-backdrop"))
}
type Pred = fn(&Node) -> bool;
type Spec = (&'static str, Pred, String);
fn rules(s: &Store, kind: &str, p: Pred) -> Vec<Loc> {
    s.tops(&[kind]).into_iter().filter(|l| p(&l.node)).collect()
}
fn drop_rules(s: &mut Store, kind: &str, p: Pred, desc: &str) {
    while let Some(l) = rules(s, kind, p).into_iter().find(|l| s.modifiable(l.doc)) {
        s.delete(l.doc, &l.node, PG, desc);
    }
}
fn rule_switch(ui: &U, title: &'static str, sub: &str, specs: Vec<Spec>) -> adw::SwitchRow {
    let on = { let s = ui.store.borrow(); specs.iter().any(|x| !rules(&s, x.0, x.1).is_empty()) };
    let w = adw::SwitchRow::builder().title(title).subtitle(esc(sub)).active(on).build();
    let u = ui.clone();
    w.connect_active_notify(move |w| {
        let on = w.is_active();
        u.act(|s| {
            for (kind, p, body) in &specs {
                if !on {
                    drop_rules(s, kind, *p, title);
                } else if rules(s, kind, *p).is_empty() {
                    s.add_top(kind, &[], Some(body), PG, title);
                }
            }
        });
        u.rebuild(PG);
    });
    w
}
fn starts(s: &Store) -> Vec<Loc> {
    s.tops(&["spawn-at-startup", "spawn-sh-at-startup"]).into_iter()
        .filter(|l| l.node.arg_text().split_whitespace().any(|w| w.rsplit('/').next() == Some("noctalia"))).collect()
}
fn running() -> bool {
    std::fs::read_dir("/proc").into_iter().flatten().flatten().any(|e| std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim() == "noctalia"))
}
fn wp_mode(s: &Store) -> usize {
    if !rules(s, "layer-rule", backdrop).is_empty() { 1 }
    else if !rules(s, "layer-rule", wallpaper).is_empty() { 2 }
    else if s.find("overview/backdrop-color").is_some() { 3 }
    else { 0 }
}
fn set_wp(s: &mut Store, mode: usize) -> Vec<String> {
    let d = t("Overview style", "Stil der Übersicht");
    let mut left = vec![];
    for (m, p, name) in [(1, backdrop as Pred, "^noctalia-backdrop"), (2, wallpaper as Pred, "^noctalia-wallpaper")] {
        if m != mode {
            drop_rules(s, "layer-rule", p, d);
        } else if rules(s, "layer-rule", p).is_empty() {
            s.add_top("layer-rule", &[], Some(&format!("match namespace=\"{name}\"\nplace-within-backdrop true")), PG, d);
        }
    }
    if mode == 2 {
        s.set("layout/background-color", "transparent", PG, d);
        s.set_section("overview/workspace-shadow", false, PG, d);
    } else {
        if s.text("layout/background-color") == "transparent" {
            left.extend(s.remove("layout/background-color", PG, d));
        }
        if !s.section_on("overview/workspace-shadow", true) {
            s.set_section("overview/workspace-shadow", true, PG, d);
        }
    }
    if mode == 3 {
        if s.find("overview/backdrop-color").is_none() {
            s.set("overview/backdrop-color", "#26233a", PG, d);
        }
    } else {
        left.extend(s.remove("overview/backdrop-color", PG, d));
    }
    left
}

pub fn page(ui: &U) -> gtk::Widget {
    let pg = adw::PreferencesPage::new();
    let exe = find_program("noctalia");
    let g = group(&pg, "Noctalia", t("Prepares niri for Noctalia v5. Bar, widgets and colors are set in Noctalia itself.", "Bereitet niri auf Noctalia v5 vor. Leiste, Widgets und Farben stellst du in Noctalia selbst ein."));
    let run = running();
    let r = info_row(match (&exe, run) {
        (None, _) => t("Not installed", "Nicht installiert"),
        (_, true) => t("Running", "Läuft"),
        _ => t("Not running", "Läuft nicht"),
    }, &exe.as_ref().map(|p| p.display().to_string()).unwrap_or_default());
    if exe.is_some() {
        if run {
            let u = ui.clone();
            r.add_suffix(&text_btn(t("Settings", "Einstellungen"), false, move || {
                if let Err(e) = ipc::spawn(&["noctalia", "msg", "settings-toggle"]) {
                    u.toast(&e);
                }
            }));
        } else {
            let u = ui.clone();
            r.add_suffix(&text_btn(t("Start", "Starten"), false, move || {
                if let Err(e) = ipc::spawn(&["noctalia"]) {
                    u.toast(&e);
                }
                let u = u.clone();
                glib::timeout_add_local_once(Duration::from_millis(1500), move || u.rebuild(PG));
            }));
        }
    } else {
        r.add_suffix(&text_btn(t("Instructions", "Anleitung"), false, || {
            let _ = gio::AppInfo::launch_default_for_uri("https://docs.noctalia.dev/", gio::AppLaunchContext::NONE);
        }));
    }
    g.add(&r);
    let w = adw::SwitchRow::builder().title(t("Start with niri", "Mit niri starten")).active(!starts(&ui.store.borrow()).is_empty()).build();
    let u = ui.clone();
    w.connect_active_notify(move |w| {
        let d = t("Start with niri", "Mit niri starten");
        u.act(|s| if w.is_active() {
            s.add_top("spawn-at-startup", &["noctalia".into()], None, PG, d);
        } else {
            while let Some(l) = starts(s).into_iter().find(|l| s.modifiable(l.doc)) {
                s.delete(l.doc, &l.node, PG, d);
            }
        });
        u.rebuild(PG);
    });
    g.add(&w);

    let g = group(&pg, t("Windows", "Fenster"), "");
    let w = adw::SwitchRow::builder().title(t("Rounded corners", "Runde Ecken")).active(radius(&ui.store.borrow()) > 0.).build();
    let u = ui.clone();
    w.connect_active_notify(move |w| {
        let d = t("Rounded corners", "Runde Ecken");
        u.act(|s| {
            let l = rules(s, "window-rule", round).into_iter().last();
            match (w.is_active(), l.and_then(|l| l.node.child("geometry-corner-radius").cloned().map(|n| Loc { doc: l.doc, node: n }))) {
                (true, Some(n)) if s.modifiable(n.doc) => s.set_args(&n, &[12.into()], PG, d),
                (true, _) => s.add_top("window-rule", &[], Some("geometry-corner-radius 12\nclip-to-geometry true"), PG, d),
                _ => drop_rules(s, "window-rule", round, d),
            }
        });
        u.rebuild(PG);
    });
    g.add(&w);
    let loc = rules(&ui.store.borrow(), "window-rule", round).into_iter().last();
    if let Some(l) = loc.filter(|_| radius(&ui.store.borrow()) > 0.) {
        let v = l.node.child("geometry-corner-radius").and_then(|n| n.arg0()?.num()).unwrap_or(0.);
        let r = spin(t("Corner radius", "Eckenradius"), "", v, 0., 64., 1., 0);
        r.set_sensitive(ui.store.borrow().modifiable(l.doc));
        let u = ui.clone();
        r.connect_value_notify(move |r| {
            let l = rules(&u.store.borrow(), "window-rule", round).into_iter().last();
            let Some(l) = l else { return };
            let Some(n) = l.node.child("geometry-corner-radius").cloned() else { return };
            u.act(|s| s.set_args(&Loc { doc: l.doc, node: n }, &[(r.value() as i64).into()], PG, t("Corner radius", "Eckenradius")));
        });
        g.add(&r);
    }
    g.add(&rule_switch(ui, t("Noctalia settings as floating window", "Noctalia-Einstellungen schwebend öffnen"), "1080 × 920", vec![("window-rule", floating,
        "match app-id=\"dev.noctalia.Noctalia\"\nopen-floating true\ndefault-column-width { fixed 1080; }\ndefault-window-height { fixed 920; }".into())]));
    g.add(&ui.simple(PG, ("Clicking notifications brings up the window", "Klick auf Benachrichtigung öffnet das Fenster"), ("", ""), "debug/honor-xdg-activation-with-invalid-serial", Kind::Flag));

    let g = group(&pg, t("Wallpaper and overview", "Hintergrundbild und Übersicht"), t("„Blurred“ needs the backdrop turned on in Noctalia, the others need it off.", "„Verschwommen“ braucht in Noctalia den eingeschalteten Backdrop, die anderen den ausgeschalteten."));
    let mode = wp_mode(&ui.store.borrow());
    let w = combo(t("Overview style", "Stil der Übersicht"), "", &[t("Not set", "Nicht festgelegt"), t("Blurred wallpaper", "Verschwommenes Hintergrundbild"), t("Fixed wallpaper", "Feststehendes Hintergrundbild"), t("Single color", "Einfarbig")], mode);
    let u = ui.clone();
    w.connect_selected_notify(move |w| {
        u.act_files(|s| set_wp(s, w.selected() as usize));
        u.rebuild(PG);
    });
    g.add(&w);
    if mode == 3 {
        g.add(&ui.simple(PG, ("Color", "Farbe"), ("", ""), "overview/backdrop-color", Kind::Color("#26233a")));
    }

    let old = ipc::version().filter(|v| *v < (26, 4));
    let g = group(&pg, t("Blur", "Unschärfe"), &old.map(|v| format!("{} {}.{:02}", t("Needs niri 26.04, you have", "Braucht niri 26.04, du hast"), v.0, v.1)).unwrap_or_default());
    g.set_sensitive(old.is_none());
    let fx = "background-effect {\n    blur true\n    xray false\n}";
    g.add(&rule_switch(ui, t("Blur behind windows and Noctalia", "Hinter Fenstern und Noctalia"), t("Only visible behind transparent areas", "Nur hinter durchsichtigen Flächen sichtbar"), vec![
        ("window-rule", blur_window, fx.into()),
        ("layer-rule", blur_bar, format!("match namespace=r#\"{BLUR_NS}\"#\n{fx}")),
    ]));
    for (en, de, p, lo, hi, st, dg, def) in [
        ("Passes", "Durchgänge", "blur/passes", 1., 8., 1., 0, 3.), ("Strength", "Stärke", "blur/offset", 0.5, 12., 0.5, 1, 3.),
        ("Noise", "Rauschen", "blur/noise", 0., 0.2, 0.01, 2, 0.02), ("Saturation", "Sättigung", "blur/saturation", 0., 3., 0.1, 1, 1.5),
    ] {
        g.add(&ui.simple(PG, (en, de), ("", ""), p, Kind::Spin(lo, hi, st, dg, def)));
    }

    let g = group(&pg, "Laptop", "");
    const LID: &str = "switch-events/lid-close";
    let (ours, other) = {
        let s = ui.store.borrow();
        let l = s.find(LID);
        let ours = l.as_ref().is_some_and(|l| l.node.child("spawn").is_some_and(|n| n.arg_text() == "noctalia"));
        (ours, l.is_some() && !ours)
    };
    let w = adw::SwitchRow::builder().title(t("Lock and suspend when closing the lid", "Beim Zuklappen sperren und schlafen")).active(ours).sensitive(!other)
        .subtitle(if other { t("Your config already does something else here", "In deiner Config ist hier schon etwas anderes eingestellt") } else { t("Set HandleLidSwitch=ignore in logind.conf so it does not happen twice", "In logind.conf HandleLidSwitch=ignore setzen, damit es nicht doppelt passiert") }).build();
    let u = ui.clone();
    w.connect_active_notify(move |w| {
        let d = t("Lid", "Deckel");
        u.act_files(|s| if w.is_active() {
            s.set_block(LID, vec!["spawn \"noctalia\" \"msg\" \"session\" \"lock-and-suspend\"".into()], PG, d);
            vec![]
        } else {
            s.remove(LID, PG, d)
        });
        u.rebuild(PG);
    });
    g.add(&w);

    let g = group(&pg, t("Keys for Noctalia", "Tasten für Noctalia"), t("If a key already does something else, it is replaced.", "Macht eine Taste schon etwas anderes, wird sie ersetzt."));
    let all = crate::lists::binds(ui);
    for (key, en, de, msg, locked) in BINDS {
        let act = format!("spawn-sh \"noctalia msg {msg}\"");
        let cur = all.iter().rev().find(|l| bind_key(&l.node.name) == bind_key(key));
        let text = cur.map(|l| crate::lists::action_text(ui, l));
        // Dieselbe Aktion kann auch auf einer anderen Taste liegen.
        let elsewhere = all.iter().find(|l| crate::lists::action_text(ui, l) == act && bind_key(&l.node.name) != bind_key(key)).map(|l| l.node.name.clone());
        let on = text.as_deref() == Some(&act);
        let sub = match (&text, elsewhere) {
            (_, Some(k)) if !on => format!("{} {k}", t("Already on", "Liegt schon auf")),
            (Some(x), _) if !on => format!("{} {x}", t("Currently:", "Bisher:")),
            _ => key.to_string(),
        };
        let w = adw::SwitchRow::builder().title(esc(&format!("{}  ({key})", t(en, de)))).subtitle(esc(&sub)).active(on).build();
        let (u, loc) = (ui.clone(), cur.map(|l| (l.doc, l.node.start)));
        w.connect_active_notify(move |w| {
            u.act(|s| {
                let l = loc.and_then(|(d, st)| s.at(d, st)).filter(|l| s.modifiable(l.doc));
                if !w.is_active() {
                    if let Some(l) = l {
                        s.delete(l.doc, &l.node, PG, key);
                    }
                } else if l.is_some() || !locked {
                    set_bind(s, l.as_ref(), key, &act, PG);
                } else {
                    s.add_child("binds", &format!("{key} allow-when-locked=true {{ {act}; }}"), PG, key);
                }
            });
            u.rebuild(PG);
        });
        g.add(&w);
    }
    pg.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rules_are_valid() {
        let d = std::env::temp_dir().join(format!("ns-noc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("niri")).unwrap();
        std::fs::write(d.join("niri/config.kdl"), "layout {\n    background-color \"transparent\"\n}\ninclude \"niri-settings.kdl\"\n").unwrap();
        std::fs::write(d.join("niri/niri-settings.kdl"), "").unwrap();
        let mut s = Store::with(d.join("niri"), true, d.join("j"));
        for m in [1, 2, 3, 0, 2, 1] {
            assert!(set_wp(&mut s, m).is_empty());
            s.flush().unwrap();
            assert_eq!(wp_mode(&s), m);
        }
        s.add_top("layer-rule", &[], Some(&format!("match namespace=r#\"{BLUR_NS}\"#\nbackground-effect {{\n    blur true\n    xray false\n}}")), PG, "x");
        s.set_block("switch-events/lid-close", vec!["spawn \"noctalia\" \"msg\"".into()], PG, "lid");
        s.flush().unwrap();
        assert_eq!(rules(&s, "layer-rule", blur_bar).len(), 1);
        assert!(s.remove("switch-events/lid-close", PG, "lid").is_empty());
        s.flush().unwrap();
        s.validate().unwrap();
    }
}

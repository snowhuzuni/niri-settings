//! Bedient die echte Oberfläche mit zwei simulierten Bildschirmen.
//! Braucht eine Wayland-Sitzung und ein eigenes XDG_CONFIG_HOME: siehe tests/gui.sh
use crate::{ipc, theme, ui};
use adw::prelude::*;
use gtk::glib;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::time::{Duration, Instant};

/// Nachgestelltes niri: Bildschirme lassen sich schalten und abziehen, Ereignisse gehen an den Helfer.
struct Niri {
    outs: serde_json::Map<String, serde_json::Value>,
    logical: serde_json::Map<String, serde_json::Value>,
    streams: Vec<std::os::unix::net::UnixStream>,
}
type N = std::sync::Arc<std::sync::Mutex<Niri>>;
impl Niri {
    fn event(&mut self) {
        self.streams.retain_mut(|s| s.write_all(b"{\"WorkspacesChanged\":{\"workspaces\":[]}}\n").is_ok());
    }
    fn on(&self, c: &str) -> bool {
        self.outs[c]["logical"].is_object()
    }
}
fn mock() -> N {
    let p = std::env::temp_dir().join(format!("ns-sock-{}", std::process::id()));
    let _ = std::fs::remove_file(&p);
    let l = std::os::unix::net::UnixListener::bind(&p).unwrap();
    // Einziger Thread zu diesem Zeitpunkt, der die Umgebung liest.
    unsafe { std::env::set_var("NIRI_SOCKET", &p) };
    let o = |make: &str, model: &str, modes: &[(i32, i32, i64)], x: i32, phys: [i32; 2]| {
        let m: Vec<_> = modes.iter().enumerate().map(|(i, m)| json!({"width":m.0,"height":m.1,"refresh_rate":m.2,"is_preferred":i==0})).collect();
        json!({"make":make,"model":model,"serial":null,"physical_size":phys,"modes":m,"current_mode":0,"is_custom_mode":false,"vrr_supported":true,"vrr_enabled":false,
            "logical":{"x":x,"y":0,"width":modes[0].0,"height":modes[0].1,"scale":1.0,"transform":"Normal"}})
    };
    let mut outs = serde_json::Map::new();
    outs.insert("eDP-1".into(), o("Lenovo Group Limited", "0x40A9", &[(1920, 1080, 60008), (1920, 1080, 48002), (1280, 720, 60008)], 0, [310, 170]));
    outs.insert("HDMI-A-1".into(), o("Dell Inc.", "U2723QE", &[(3840, 2160, 60000), (2560, 1440, 143912), (2560, 1440, 59951), (3840, 2160, 120000)], 1920, [598, 336]));
    let logical = outs.iter().map(|(k, v)| (k.clone(), v["logical"].clone())).collect();
    let n: N = std::sync::Arc::new(std::sync::Mutex::new(Niri { outs, logical, streams: vec![] }));
    let m = n.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut line = String::new();
            let _ = BufReader::new(&s).read_line(&mut line);
            let v: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
            let mut g = m.lock().unwrap();
            let r = if v == "Outputs" {
                json!({"Ok":{"Outputs":g.outs}})
            } else if v == "Windows" {
                json!({"Ok":{"Windows":[{"app_id":"firefox","title":"x"}]}})
            } else if v == "Version" {
                json!({"Ok":{"Version":"26.04 (8ed0da4)"}})
            } else if let Some(c) = v["Output"]["output"].as_str() {
                let l = g.logical[c].clone();
                g.outs[c]["logical"] = if v["Output"]["action"] == "On" { l } else { json!(null) };
                g.event();
                json!({"Ok":{"OutputConfigChanged":"Applied"}})
            } else if let Some(c) = v["Action"]["Spawn"]["command"].as_array() {
                assert_eq!(c[1], "--watch");
                std::thread::spawn(|| crate::profiles::watch().unwrap());
                json!({"Ok":"Handled"})
            } else {
                json!({"Ok":"Handled"})
            };
            let _ = writeln!(&s, "{r}");
            if v == "EventStream" {
                g.streams.push(s);
            }
        }
    });
    n
}
fn spin_for(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    let c = glib::MainContext::default();
    while Instant::now() < end {
        while c.iteration(false) {}
        std::thread::sleep(Duration::from_millis(4));
    }
}
fn wait(what: &str, ms: u64, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_millis(ms);
    while !f() {
        assert!(Instant::now() < end, "Zeit abgelaufen: {what}");
        spin_for(15);
    }
}
fn all<T: IsA<gtk::Widget>>(w: &impl IsA<gtk::Widget>) -> Vec<T> {
    let mut v = vec![];
    let mut c = w.as_ref().first_child();
    while let Some(x) = c {
        if let Some(t) = x.downcast_ref::<T>() {
            v.push(t.clone());
        }
        v.extend(all::<T>(&x));
        c = x.next_sibling();
    }
    v
}
fn button(w: &impl IsA<gtk::Widget>, label: &str) -> gtk::Button {
    all::<gtk::Button>(w).into_iter().find(|b| b.label().is_some_and(|l| l == label) && b.is_mapped()).unwrap_or_else(|| panic!("Knopf fehlt: {label}"))
}
fn combos(w: &impl IsA<gtk::Widget>, title: &str) -> Vec<adw::ComboRow> {
    all::<adw::ComboRow>(w).into_iter().filter(|r| r.title() == title && r.is_mapped()).collect()
}

#[test]
#[ignore = "braucht eine Anzeige, siehe tests/gui.sh"]
fn drive() {
    let niri = mock();
    adw::init().unwrap();
    let app = adw::Application::builder().application_id("dev.niri.Settings.Test").flags(gtk::gio::ApplicationFlags::NON_UNIQUE).build();
    app.register(gtk::gio::Cancellable::NONE).unwrap();
    let u = ui::build(&app, "monitors");
    u.win.set_default_size(1100, 900);
    let root = u.store.borrow().root.clone();
    let read = |f: &str| std::fs::read_to_string(root.join(f)).unwrap();
    let display = read("cfg/display.kdl");
    spin_for(600);
    assert_eq!(ipc::outputs().unwrap().len(), 2);

    // --- Bildschirme: ändern, anwenden, nichts tun -> nach 15 s alles zurück
    let res = combos(&u.win, "Auflösung");
    assert_eq!(res.len(), 2);
    let ext = u.mon.borrow().mons.iter().position(|m| m.out.id.connector == "HDMI-A-1").unwrap();
    res[ext].set_selected(2); // 2560 × 1440
    combos(&u.win, "Drehung")[ext].set_selected(1);
    spin_for(300);
    assert!(u.mon.borrow().pending());
    assert_eq!(read("cfg/display.kdl"), display, "vor dem Anwenden darf nichts geschrieben werden");
    let shot = |n: &str| {
        let _ = std::process::Command::new("grim").arg(std::env::temp_dir().join(format!("gui-{n}.png"))).env("WAYLAND_DISPLAY", std::env::var("WAYLAND_DISPLAY").unwrap_or_default()).status();
    };
    shot("entwurf");
    button(&u.win, "Anwenden").emit_clicked();
    spin_for(400);
    shot("frage");
    let cfg = || read("cfg/display.kdl") + &read("cfg/niri-settings.kdl");
    assert!(cfg().contains("mode \"2560x1440@143.912\"") && cfg().contains("transform \"90\"") && cfg().contains("position x=1920 y=0"), "{}", cfg());
    let before = Instant::now();
    wait("automatisch zurück", 18000, || !cfg().contains("2560x1440"));
    assert!(before.elapsed() > Duration::from_secs(12));
    assert_eq!(read("cfg/display.kdl"), display);
    spin_for(900);
    assert!(!u.store.borrow().dirty() && !u.mon.borrow().pending());

    // --- Hz direkt aus „Automatisch" wählen
    let hz = combos(&u.win, "Bildwiederholrate");
    let int = 1 - ext;
    assert_eq!(hz[int].selected(), 0);
    hz[int].set_selected(1);
    spin_for(100);
    assert_eq!(combos(&u.win, "Auflösung")[int].selected(), 1);
    assert!(matches!(u.mon.borrow().mons[int].draft.mode, crate::monitors::ModeSel::Fixed(m) if m.hz == 48002));
    button(&u.win, "Zurücksetzen").emit_clicked();
    spin_for(300);
    assert!(!u.mon.borrow().pending());
    let pm = all::<gtk::Label>(&u.win).into_iter().filter(|l| l.has_css_class("plus-minus") && l.is_mapped()).count();
    assert!(pm >= 4, "Plus/Minus fehlen: {pm}");

    // --- dasselbe mit Behalten
    combos(&u.win, "Auflösung")[ext].set_selected(2);
    spin_for(100);
    button(&u.win, "Anwenden").emit_clicked();
    spin_for(400);
    let d = u.win.visible_dialog().expect("Rückfrage");
    button(&d, "Behalten").emit_clicked();
    spin_for(1200);
    assert!(cfg().contains("2560x1440@143.912") && !u.store.borrow().dirty());
    u.store.borrow().validate().unwrap();

    // --- "Nur extern": Laptop geht aus, ohne festes off in der Config
    let count = |t: &str| cfg().matches(t).count();
    let offs = count(" off");
    button(&u.win, "Nur extern").emit_clicked();
    spin_for(300);
    button(&u.win, "Anwenden").emit_clicked();
    spin_for(1300);
    assert!(!niri.lock().unwrap().on("eDP-1"));
    button(&u.win.visible_dialog().expect("Rückfrage"), "Zurück").emit_clicked();
    wait("Laptop wieder an", 3000, || niri.lock().unwrap().on("eDP-1"));
    spin_for(1500);
    assert!(crate::profiles::Book::load(&root).0.is_empty() && !cfg().contains("--watch"), "Zurück muss alles zurücknehmen");
    button(&u.win, "Nur extern").emit_clicked();
    spin_for(300);
    button(&u.win, "Anwenden").emit_clicked();
    spin_for(1300);
    button(&u.win.visible_dialog().expect("Rückfrage"), "Behalten").emit_clicked();
    wait("Helfer läuft", 4000, crate::profiles::running);
    spin_for(1500);
    assert!(!niri.lock().unwrap().on("eDP-1") && count(" off") == offs && count("--watch") == 1 && !u.store.borrow().dirty());
    assert_eq!(crate::profiles::Book::load(&root).0[0].name, "Dell Inc. U2723QE");
    assert!(!u.mon.borrow().mons.iter().find(|m| m.out.internal()).unwrap().draft.on, "Seite zeigt den Laptop als aus");

    // Kabel ab: der Laptop muss sofort angehen. Kabel dran: wieder aus.
    let hdmi = niri.lock().unwrap().outs["HDMI-A-1"].clone();
    for _ in 0..2 {
        let at = Instant::now();
        { let mut n = niri.lock().unwrap(); n.outs.remove("HDMI-A-1"); n.event(); }
        wait("Laptop an nach dem Abziehen", 2000, || niri.lock().unwrap().on("eDP-1"));
        println!("Laptop an nach {} ms", at.elapsed().as_millis());
        spin_for(2500);
        { let mut n = niri.lock().unwrap(); n.outs.insert("HDMI-A-1".into(), hdmi.clone()); n.event(); }
        wait("Laptop aus nach dem Anstecken", 2000, || !niri.lock().unwrap().on("eDP-1"));
        spin_for(2500);
    }
    // Zweites Profil für dieselben Bildschirme: beide an, dann zurück zum ersten
    button(&u.win, "Beide").emit_clicked();
    spin_for(300);
    button(&u.win, "Anwenden").emit_clicked();
    spin_for(1300);
    button(&u.win.visible_dialog().expect("Rückfrage"), "Behalten").emit_clicked();
    spin_for(1500);
    assert!(niri.lock().unwrap().on("eDP-1"), "Beide an");
    assert_eq!(crate::profiles::Book::load(&root).0.len(), 1, "Profil lernt die Änderung");

    // --- mehr Hz mit einem Klick
    combos(&u.win, "Auflösung")[ext].set_selected(0);
    spin_for(100);
    button(&u.win, "Anwenden").emit_clicked();
    spin_for(500);
    button(&u.win.visible_dialog().expect("Rückfrage"), "Behalten").emit_clicked();
    spin_for(1200);
    button(&u.win, "120 Hz").emit_clicked();
    spin_for(500);
    button(&u.win.visible_dialog().expect("Rückfrage"), "Behalten").emit_clicked();
    spin_for(1200);
    assert!(cfg().contains("3840x2160@120.000"));
    combos(&u.win, "Auflösung")[ext].set_selected(2);
    spin_for(100);
    button(&u.win, "Anwenden").emit_clicked();
    spin_for(500);
    button(&u.win.visible_dialog().expect("Rückfrage"), "Behalten").emit_clicked();
    spin_for(1200);

    // --- frühere Version zurückholen und wieder verwerfen
    u.select("history");
    spin_for(400);
    let n = all::<gtk::Button>(&u.win).iter().filter(|b| b.is_mapped() && b.label().is_some_and(|l| l == "Zurückholen")).count();
    assert!(n >= 4, "Verlauf: {n}");
    let now = cfg();
    button(&u.win, "Zurückholen").emit_clicked();
    spin_for(500);
    assert!(u.store.borrow().dirty() && cfg() != now);
    button(&u.win, "Verwerfen").emit_clicked();
    spin_for(500);
    assert_eq!(cfg(), now);

    // --- fehlendes Programm ersetzen
    u.select("check");
    spin_for(500);
    button(&u.win, "Ersetzen …").emit_clicked();
    spin_for(400);
    let d = u.win.visible_dialog().expect("Auswahl");
    let row = all::<adw::ActionRow>(&d).into_iter().find(|r| r.is_activatable() && r.is_mapped()).expect("Programme");
    row.emit_by_name::<()>("activated", &[]);
    spin_for(700);
    assert!(u.store.borrow().dirty());
    button(&u.win, "Verwerfen").emit_clicked();
    spin_for(400);

    // --- Schrift und Icons: GTK, fontconfig und Terminal, dann zurück
    u.select("look");
    spin_for(600);
    let conf = crate::store::config_home();
    let file = |f: &str| std::fs::read_to_string(conf.join(f)).unwrap_or_default();
    let gs = |k: &str| String::from_utf8(std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.interface", k]).output().unwrap().stdout).unwrap().trim().to_string();
    std::fs::create_dir_all(conf.join("ghostty")).unwrap();
    std::fs::write(conf.join("ghostty/config"), "theme = x\nfont-family = Alt\n").unwrap();
    let before = gs("monospace-font-name");
    let pick = |i: usize, f: &str| {
        let b = all::<gtk::FontDialogButton>(&u.win).into_iter().filter(|b| b.is_mapped()).nth(i).expect("Schriftknopf");
        b.set_font_desc(&gtk::pango::FontDescription::from_string(f));
        spin_for(1500);
    };
    pick(0, "DejaVu Sans 12");
    assert_eq!(gs("font-name"), "'DejaVu Sans 12'");
    assert!(file("gtk-4.0/settings.ini").contains("gtk-font-name=DejaVu Sans 12") && file("gtk-3.0/settings.ini").contains("gtk-font-name=DejaVu Sans 12"));
    pick(1, "DejaVu Sans Mono 11");
    assert_eq!(gs("monospace-font-name"), "'DejaVu Sans Mono 11'");
    assert_eq!(file("ghostty/config"), "theme = x\nfont-family = DejaVu Sans Mono\n");
    let fc = |n: &str| String::from_utf8(std::process::Command::new("fc-match").args(["-f", "%{family}", n]).output().unwrap().stdout).unwrap();
    assert_eq!((fc("sans"), fc("monospace")), ("DejaVu Sans".into(), "DejaVu Sans Mono".into()));
    // Zurück nimmt nur die jüngste Änderung zurück.
    button(&u.win, "Rückgängig").emit_clicked();
    spin_for(1500);
    assert_eq!((gs("font-name").as_str(), gs("monospace-font-name")), ("'DejaVu Sans 12'", before));
    assert_eq!(file("ghostty/config"), "theme = x\nfont-family = Alt\n");
    assert_eq!(fc("sans"), "DejaVu Sans");
    button(&u.win, "Auswählen …").emit_clicked();
    spin_for(800);
    let d = u.win.visible_dialog().expect("Icons");
    let l = all::<gtk::ListView>(&d).into_iter().next().unwrap();
    let name = l.model().unwrap().item(0).and_downcast::<gtk::StringObject>().unwrap().string();
    l.emit_by_name::<()>("activate", &[&0u32]);
    spin_for(1500);
    assert_eq!(gs("icon-theme"), format!("'{name}'"));
    assert!(file("gtk-3.0/settings.ini").contains(&format!("gtk-icon-theme-name={name}")));
    assert!(!u.store.borrow().dirty(), "gehört nicht zur niri-Config");

    // --- Export, alles verstellen, Import holt Schrift und Icons zurück
    let arch = conf.join("x.tar.gz");
    let root = u.store.borrow().root.clone();
    crate::transfer::export(&root, &arch, false, crate::look::export().as_deref()).unwrap();
    let want = (gs("font-name"), gs("monospace-font-name"), gs("icon-theme"), gs("color-scheme"));
    for (k, v) in [("font-name", "Anders 9"), ("monospace-font-name", "Anders 9"), ("icon-theme", "anders"), ("color-scheme", "prefer-light")] {
        assert!(std::process::Command::new("gsettings").args(["set", "org.gnome.desktop.interface", k, v]).status().unwrap().success());
    }
    std::fs::write(conf.join("gtk-3.0/settings.ini"), "[Settings]\ngtk-font-name=Anders 9\ngtk-xft-dpi=1\n").unwrap();
    std::fs::write(conf.join("ghostty/config"), "font-family = Anders\n").unwrap();
    u.select("import");
    crate::tools::choose(&u, arch);
    spin_for(700);
    shot("import-vorschau");
    assert!(all::<adw::SwitchRow>(&u.win).iter().any(|r| r.is_mapped() && r.title() == "Schrift und Icons übernehmen" && r.is_active()));
    button(&u.win, "Importieren").emit_clicked();
    spin_for(2500);
    assert_eq!((gs("font-name"), gs("monospace-font-name"), gs("icon-theme"), gs("color-scheme")), want);
    assert!(file("gtk-3.0/settings.ini").contains("gtk-font-name=DejaVu Sans 12") && file("gtk-3.0/settings.ini").contains("gtk-xft-dpi=1"));
    assert_eq!(file("ghostty/config"), "font-family = Alt\n");
    let baks = |d: &str| std::fs::read_dir(conf.join(d)).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".bak-")).count();
    assert_eq!((baks("gtk-3.0"), baks("ghostty"), baks("niri-settings")), (1, 1, 1));
    let bak = std::fs::read_dir(conf.join("gtk-3.0")).unwrap().flatten().map(|e| e.path()).find(|p| p.to_string_lossy().contains(".bak-")).unwrap();
    assert_eq!(std::fs::read_to_string(bak).unwrap(), "[Settings]\ngtk-font-name=Anders 9\ngtk-xft-dpi=1\n", "Sicherung ist das Original");

    // --- jede Seite bauen und jeden Schalter, Regler und jede Auswahl einmal bewegen
    for p in crate::ui::NAV.iter().flat_map(|g| g.1).map(|p| p.0) {
        u.select(p);
        spin_for(250);
        shot(p);
    }
    for p in crate::spec::PAGES {
        u.select(p.id);
        spin_for(250);
        for s in all::<adw::SwitchRow>(&u.win).into_iter().filter(|s| s.is_mapped()) {
            s.set_active(!s.is_active());
            assert!(u.flush(), "{}: {}", p.id, s.title());
        }
        for s in all::<adw::SpinRow>(&u.win).into_iter().filter(|s| s.is_mapped()) {
            let a = s.adjustment();
            let v = if s.value() + a.step_increment() <= a.upper() { s.value() + a.step_increment() } else { s.value() - a.step_increment() };
            s.set_value(v);
            assert!(u.flush(), "{}: {}", p.id, s.title());
        }
        for s in all::<adw::ComboRow>(&u.win).into_iter().filter(|s| s.is_mapped()) {
            let n = s.model().map_or(0, |m| m.n_items());
            for i in (0..n.min(6)).rev() {
                s.set_selected(i);
                assert!(u.flush(), "{}: {} {i}", p.id, s.title());
            }
        }
    }
    u.select("noctalia");
    spin_for(300);
    let n = all::<adw::SwitchRow>(&u.win).iter().filter(|s| s.is_mapped()).count();
    for i in 0..n {
        for _ in 0..2 {
            let s: Vec<_> = all::<adw::SwitchRow>(&u.win).into_iter().filter(|s| s.is_mapped()).collect();
            let Some(s) = s.get(i).filter(|s| s.is_sensitive()) else { continue };
            s.set_active(!s.is_active());
            assert!(u.flush(), "noctalia: {}", s.title());
            spin_for(120);
        }
    }
    assert!(u.store.borrow().dirty());
    button(&u.win, "Verwerfen").emit_clicked();
    spin_for(400);
    assert!(!u.store.borrow().dirty());
    assert!(cfg().contains("2560x1440@143.912"), "Gespeichertes muss Verwerfen überstehen");

    // --- Farben folgen Noctalia, ohne Noctalia dem Fokusring von niri
    let acc = || ui::hex(&theme::accent(&u.win));
    assert_eq!(acc(), "#cba6f7");
    let css = crate::store::config_home().join("gtk-4.0/noctalia.css");
    let t = std::fs::read_to_string(&css).unwrap();
    std::fs::write(&css, t.replace("#cba6f7", "#a6e3a1")).unwrap();
    wait("neue Noctalia-Farbe", 3000, || acc() == "#a6e3a1");
    std::fs::write(&css, "").unwrap();
    std::fs::write(root.join("noctalia.kdl"), "layout {\n    focus-ring {\n        active-color \"#fab387\"\n    }\n}\n").unwrap();
    wait("niri-Farbe", 3000, || acc() == "#fab387");
    u.win.destroy();
    spin_for(50);
}

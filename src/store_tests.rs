use super::*;
use crate::spec::Kind;

/// Nachbau der Config vom Laptop: alles in cfg/, eigene Datei zuletzt.
fn setup(tag: &str, files: &[(&str, &str)], managed: bool) -> Store {
    let dir = std::env::temp_dir().join(format!("ns-test-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for (n, t) in files {
        let p = dir.join("niri").join(n);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, t).unwrap();
    }
    Store::with(dir.join("niri"), managed, dir.join("journal.json"))
}
const MAIN: &str = "include \"./cfg/input.kdl\"\ninclude \"./cfg/display.kdl\"\ninclude \"./cfg/layout.kdl\"\ninclude \"cfg/niri-settings.kdl\"\n";
const FILES: &[(&str, &str)] = &[
    ("config.kdl", MAIN),
    ("cfg/input.kdl", "input {\n    keyboard {\n        xkb {\n            layout \"de\"\n            variant \"nodeadkeys\"\n        }\n        numlock\n    }\n    touchpad {\n        tap // tippen\n        natural-scroll\n    }\n    focus-follows-mouse // x\n}\n"),
    ("cfg/display.kdl", "// Schirme\n output \"eDP-1\" {\n     mode \"1920x1080@60.008\"\n     scale 1.00\n     position x=0 y=0\n }\n"),
    ("cfg/layout.kdl", "    layout {\n        gaps 5 // Lücke\n        border {}\n        focus-ring { width 2; active-color \"#549bff\"; }\n        struts {}\n    }\n"),
    ("cfg/niri-settings.kdl", "layout {\n    gaps 2\n}\n"),
];
fn id() -> OutputId {
    OutputId { connector: "eDP-1".into(), make: "Lenovo Group Limited".into(), model: "0x40A9".into(), serial: None }
}
fn file(s: &Store, n: &str) -> String {
    s.docs.iter().find(|d| d.name() == n).unwrap().text.clone()
}
fn ok(s: &mut Store) {
    s.flush().unwrap();
    s.validate().unwrap();
}

#[test]
fn output_edits_the_block_niri_uses() {
    let mut s = setup("out", FILES, true);
    s.out_put(&id(), "scale", &[1.25.into()], &[], "monitors", "x").unwrap();
    s.out_put(&id(), "position", &[], &[("x", 1920.into()), ("y", 0.into())], "monitors", "x").unwrap();
    s.out_put(&id(), "off", &[], &[], "monitors", "x").unwrap();
    ok(&mut s);
    let d = file(&s, "display.kdl");
    assert!(d.contains("scale 1.25") && d.contains("position x=1920 y=0") && d.contains("     off"), "{d}");
    assert!(d.starts_with("// Schirme"));
    assert!(!file(&s, "niri-settings.kdl").contains("output"));
    s.out_del(&id(), "off", "monitors", "x").unwrap();
    ok(&mut s);
    assert!(!file(&s, "display.kdl").contains("off"));
    s.discard().unwrap();
    assert_eq!(file(&s, "display.kdl"), FILES[2].1);
}
#[test]
fn new_output_and_duplicates() {
    let mut s = setup("new", FILES, true);
    let hdmi = OutputId { connector: "HDMI-A-1".into(), make: "Dell".into(), model: "U27".into(), serial: Some("S1".into()) };
    s.out_put(&hdmi, "scale", &[1.5.into()], &[], "monitors", "x").unwrap();
    ok(&mut s);
    assert!(file(&s, "niri-settings.kdl").contains("output \"HDMI-A-1\" {\n    scale 1.5\n}"), "{}", file(&s, "niri-settings.kdl"));
    assert!(hdmi.matches("dell u27 s1") && !hdmi.matches("dell u27"));
    s.add_top("output", &["Dell U27 S1".into()], Some("scale 2"), "monitors", "y");
    assert_eq!(s.ignored_outputs(&hdmi).len(), 1);
}
#[test]
fn touchpad_keeps_other_values() {
    let mut s = setup("tp", FILES, true);
    s.set_flag("input/touchpad/dwt", true, "pointer", "dwt");
    ok(&mut s);
    assert!(s.flag("input/touchpad/tap") && s.flag("input/touchpad/natural-scroll") && s.flag("input/touchpad/dwt"));
    s.set_flag("input/touchpad/tap", false, "pointer", "tap");
    ok(&mut s);
    assert!(!s.flag("input/touchpad/tap") && s.flag("input/touchpad/dwt"));
    s.set_flag("input/touchpad/dwt", false, "pointer", "dwt");
    s.set_flag("input/touchpad/natural-scroll", false, "pointer", "n");
    ok(&mut s);
    // Der leere Abschnitt muss bleiben, sonst gälte wieder der aus input.kdl.
    assert!(!s.flag("input/touchpad/tap"));
    assert_eq!(file(&s, "input.kdl"), FILES[1].1);
    s.set("input/keyboard/xkb/layout", "us", "keyboard", "l");
    ok(&mut s);
    assert_eq!(s.text("input/keyboard/xkb/variant"), "nodeadkeys");
}
#[test]
fn flags_and_sections() {
    let mut s = setup("fl", FILES, true);
    s.set_flag("input/keyboard/numlock", false, "keyboard", "num");
    s.set_flag("input/focus-follows-mouse", false, "pointer", "ffm");
    s.set_section("layout/focus-ring", false, "layout", "ring");
    s.set_section("layout/border", true, "layout", "border");
    ok(&mut s);
    assert!(!s.flag("input/keyboard/numlock") && !s.flag("input/focus-follows-mouse"));
    assert!(!s.section_on("layout/focus-ring", true) && s.section_on("layout/border", false));
    s.set_section("layout/focus-ring", true, "layout", "ring");
    s.set_flag("input/keyboard/numlock", true, "keyboard", "num");
    ok(&mut s);
    assert!(s.section_on("layout/focus-ring", false) && s.flag("input/keyboard/numlock"));
}
#[test]
fn every_path_is_valid_for_niri() {
    for managed in [true, false] {
        let mut s = setup(&format!("all{managed}"), FILES, managed);
        let rows = || crate::spec::PAGES.iter().flat_map(|p| p.groups).flat_map(|g| g.rows);
        for r in rows() {
            let p = r.path;
            let vals: Vec<Value> = match &r.kind {
                Kind::Spin(lo, hi, _, dig, _) => [*lo, *hi].iter().map(|v| if *dig == 0 { Value::Int(*v as i64) } else { Value::Float(*v) }).collect(),
                Kind::Combo(o) => o.iter().filter(|o| !o.0.is_empty()).map(|o| o.0.into()).collect(),
                Kind::Text | Kind::CursorTheme => vec!["de".into()],
                Kind::Color(c) => vec![(*c).into(), "#11223344".into()],
                Kind::Sizes => {
                    s.set_block(p, vec!["proportion 0.4".into()], "layout", p);
                    s.flush().unwrap_or_else(|e| panic!("{managed} {p}: {e}"));
                    s.set_block(p, vec!["fixed 800".into()], "layout", p);
                    s.flush().unwrap_or_else(|e| panic!("{managed} {p}: {e}"));
                    vec![]
                }
                Kind::Flag | Kind::NotFlag => {
                    for on in [true, false, true, false] {
                        s.set_flag(p, on, "layout", p);
                        s.flush().unwrap_or_else(|e| panic!("{managed} {p}={on}: {e}"));
                        assert_eq!(s.flag(p), on, "{managed} {p}");
                    }
                    vec![]
                }
                Kind::Section(_) => {
                    for on in [true, false, true] {
                        s.set_section(p, on, "layout", p);
                        s.flush().unwrap_or_else(|e| panic!("{managed} {p}={on}: {e}"));
                        assert_eq!(s.section_on(p, !on), on, "{managed} {p}");
                    }
                    vec![]
                }
            };
            for v in vals {
                s.set(p, v.clone(), "layout", p);
                s.flush().unwrap_or_else(|e| panic!("{managed} {p}: {e}"));
                assert_eq!(s.get(p).unwrap().text(), v.text(), "{p}");
            }
        }
        for r in rows().filter(|r| !matches!(r.kind, Kind::Section(_))) {
            s.remove(r.path, "layout", r.path);
            s.flush().unwrap_or_else(|e| panic!("{managed} remove {}: {e}", r.path));
            assert!(s.find(r.path).is_none(), "{}", r.path);
        }
        s.discard().unwrap();
        for (n, t) in FILES {
            assert_eq!(&file(&s, n.rsplit('/').next().unwrap()), t, "{n}");
        }
    }
}
#[test]
fn inplace_edits_existing_file() {
    let mut s = setup("inp", FILES, false);
    s.set("layout/gaps", 9, "layout", "g");
    s.set("layout/focus-ring/width", 3, "layout", "w");
    ok(&mut s);
    assert!(file(&s, "niri-settings.kdl").contains("gaps 9"));
    assert!(file(&s, "layout.kdl").contains("focus-ring { width 3; active-color"));
}
#[test]
fn bad_change_is_reverted_before_writing() {
    let mut s = setup("bad", FILES, true);
    if s.niri.is_none() {
        return;
    }
    s.set("layout/gaps", "quatsch", "layout", "g");
    let e = s.flush().unwrap_err();
    assert!(e.contains("niri-settings.kdl:"), "{e}");
    assert_eq!(s.num("layout/gaps", 0.), 2.);
    assert!(!s.dirty());
}
#[test]
fn rules_move_and_include() {
    let mut f = FILES.to_vec();
    f[3] = ("cfg/layout.kdl", "window-rule {\n    // Kommentar\n    match app-id=\"a\"\n    open-floating true\n}\n");
    f[4] = ("cfg/niri-settings.kdl", "window-rule {\n    clip-to-geometry true\n}\n");
    let mut s = setup("mv", &f, true);
    assert_eq!(s.move_rules(), 1);
    ok(&mut s);
    let m = file(&s, "niri-settings.kdl");
    assert!(m.find("Kommentar").unwrap() < m.find("clip-to").unwrap());
    assert!(!file(&s, "layout.kdl").contains("window-rule"));

    f[0] = ("config.kdl", "include \"cfg/niri-settings.kdl\"\ninclude \"cfg/layout.kdl\"\n");
    let mut s = setup("inc", &f, true);
    assert_eq!(s.include_status(), Include::NotLast);
    s.add_include().unwrap();
    ok(&mut s);
    assert_eq!(s.include_status(), Include::Ok);
    assert_eq!(file(&s, "config.kdl").matches("niri-settings").count(), 1);
}
#[test]
fn external_change_is_kept() {
    let mut s = setup("ext", FILES, true);
    let p = s.root.join("cfg/niri-settings.kdl");
    s.set("layout/gaps", 7, "layout", "g");
    fs::write(&p, "layout {\n    gaps 4\n}\n").unwrap();
    assert!(s.flush().is_err());
    assert!(fs::read_to_string(&p).unwrap().contains("gaps 4"));
    assert!(s.refresh_external());
    assert_eq!(s.num("layout/gaps", 0.), 4.);
}
#[test]
fn snapshot_restore() {
    let mut s = setup("snap", FILES, true);
    let snap = s.snapshot();
    s.out_put(&id(), "scale", &[2.into()], &[], "monitors", "x").unwrap();
    ok(&mut s);
    s.restore(snap).unwrap();
    assert!(!s.dirty());
    assert_eq!(fs::read_to_string(s.root.join("cfg/display.kdl")).unwrap(), FILES[2].1);
}

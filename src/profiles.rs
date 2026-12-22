//! Bildschirm-Profile und der Helfer (`--watch`), der sie beim An- und Abstecken umschaltet.
//!
//! Ein Profil gilt für genau eine Kombination angeschlossener Bildschirme. Seine Werte stehen immer in der niri-Config,
//! mit einer Ausnahme: "Laptop aus" setzt der Helfer nur vorübergehend per IPC. Ein festes `off` in der Config würde den
//! Laptop ohne externen Bildschirm schwarz lassen.
use crate::ipc::{self, Output};
use crate::monitors::{Draft, ModeSel, MonState};
use crate::store::{OutputId, Store, config_home, pref, write_text};
use crate::i18n::t;
use serde_json::{Value as J, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Liegt bei der niri-Config, damit Export und Import die Profile mitnehmen.
const FILE: &str = "niri-settings-screens.json";

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub id: OutputId,
    pub on: bool,
    /// leer = automatisch, "keep" = eigener Modus aus der Config, sonst "1920x1080@60.008"
    pub mode: String,
    pub d: Draft,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub name: String,
    pub screens: Vec<Screen>,
}
/// Das zuletzt benutzte Profil steht vorn; bei gleichen Bildschirmen gilt das vorderste.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Book(pub Vec<Profile>);

fn known(i: &OutputId) -> bool {
    let k = |s: &str| !s.is_empty() && s != "Unknown";
    k(&i.make) || k(&i.model) || i.serial.is_some()
}
/// Bekannte Bildschirme erkennt man an jedem Anschluss wieder.
fn ident(i: &OutputId) -> String {
    if known(i) { i.full() } else { i.connector.clone() }
}
pub fn set_key<'a>(ids: impl Iterator<Item = &'a OutputId>) -> Vec<String> {
    let mut v: Vec<String> = ids.map(ident).collect();
    v.sort();
    v
}

impl Profile {
    pub fn from(name: &str, s: &MonState) -> Profile {
        let screens = s.mons.iter().map(|m| Screen {
            id: m.out.id.clone(),
            on: m.draft.on,
            mode: match &m.draft.mode {
                ModeSel::Auto => String::new(),
                ModeSel::Fixed(m) => m.config(),
                ModeSel::Custom(..) => "keep".into(),
            },
            d: Draft { mode: ModeSel::Auto, ..m.draft.clone() },
        }).collect();
        Profile { name: name.into(), screens }
    }
    fn key(&self) -> Vec<String> {
        set_key(self.screens.iter().map(|s| &s.id))
    }
    pub fn fits(&self, outs: &[Output]) -> bool {
        !outs.is_empty() && self.key() == set_key(outs.iter().map(|o| &o.id))
    }
    pub fn screen(&self, id: &OutputId) -> Option<&Screen> {
        // Zwei baugleiche ohne Seriennummer unterscheidet nur der Anschluss.
        self.screens.iter().find(|s| s.id == *id).or_else(|| self.screens.iter().find(|s| ident(&s.id) == ident(id)))
    }
    /// Interner Bildschirm aus, während ein anderer an ist.
    pub fn laptop_off(&self, id: &OutputId) -> bool {
        self.screen(id).is_some_and(|s| !s.on) && self.screens.iter().any(|s| s.on)
    }
    pub fn apply_to(&self, s: &mut MonState) {
        for m in &mut s.mons {
            let Some(p) = self.screen(&m.out.id) else { continue };
            let mode = match p.mode.as_str() {
                "" => ModeSel::Auto,
                // Gibt es den Modus nicht mehr (anderes Kabel), bleibt der jetzige.
                x => m.out.modes.iter().find(|m| m.config() == x).map_or(m.draft.mode.clone(), |m| ModeSel::Fixed(*m)),
            };
            m.draft = Draft { mode, on: p.on, ..p.d.clone() };
        }
    }
    /// "AOC 25G3ZM + Laptop"
    pub fn describe(&self) -> String {
        self.screens.iter().map(|s| {
            let o = ipc::bare(&s.id);
            let n = if o.internal() { t("laptop", "Laptop").to_string() } else { o.title() };
            if s.on { n } else { format!("{n} ({})", t("off", "aus")) }
        }).collect::<Vec<_>>().join(" + ")
    }
}

impl Book {
    pub fn load(root: &Path) -> Book {
        let Some(v) = fs::read_to_string(root.join(FILE)).ok().and_then(|s| serde_json::from_str::<J>(&s).ok()) else { return Book::default() };
        let s = |v: &J| v.as_str().unwrap_or("").to_string();
        let i = |v: &J| v.as_i64().unwrap_or(0) as i32;
        Book(v["profiles"].as_array().into_iter().flatten().map(|p| Profile {
            name: s(&p["name"]),
            screens: p["screens"].as_array().into_iter().flatten().map(|x| Screen {
                id: OutputId { connector: s(&x["connector"]), make: s(&x["make"]), model: s(&x["model"]), serial: x["serial"].as_str().map(String::from) },
                on: x["on"] != false,
                mode: s(&x["mode"]),
                d: Draft {
                    on: x["on"] != false,
                    mode: ModeSel::Auto,
                    scale: x["scale"].as_f64(),
                    transform: x["transform"].as_str().unwrap_or("normal").into(),
                    x: i(&x["x"]),
                    y: i(&x["y"]),
                    vrr: i(&x["vrr"]).clamp(0, 2) as u32,
                    focus: x["focus"] == true,
                },
            }).collect(),
        }).filter(|p| !p.screens.is_empty()).collect())
    }
    pub fn save(&self, root: &Path) -> Result<(), String> {
        let p = root.join(FILE);
        if self.0.is_empty() {
            let _ = fs::remove_file(&p);
            return Ok(());
        }
        let v: Vec<J> = self.0.iter().map(|p| json!({"name": p.name, "screens": p.screens.iter().map(|s| json!({
            "connector": s.id.connector, "make": s.id.make, "model": s.id.model, "serial": s.id.serial, "on": s.on, "mode": s.mode,
            "scale": s.d.scale, "transform": s.d.transform, "x": s.d.x, "y": s.d.y, "vrr": s.d.vrr, "focus": s.d.focus,
        })).collect::<Vec<_>>()})).collect();
        write_text(&p, &serde_json::to_string_pretty(&json!({"profiles": v})).unwrap())
    }
    pub fn active(&self, outs: &[Output]) -> Option<&Profile> {
        self.0.iter().find(|p| p.fits(outs))
    }
    /// Nach vorn holen oder neu anlegen.
    pub fn put(&mut self, p: Profile) {
        self.0.retain(|x| x.name != p.name);
        self.0.insert(0, p);
    }
    pub fn free_name(&self, want: &str) -> String {
        let used = |n: &str| self.0.iter().any(|p| p.name == n);
        if !used(want) {
            return want.into();
        }
        (2..).map(|i| format!("{want} {i}")).find(|n| !used(n)).unwrap()
    }
}

// ---------------------------------------------------------------- Befehle an niri
/// Bildschirm vorübergehend an- oder ausschalten, ohne die Config zu ändern.
pub fn switch(connector: &str, on: bool) -> Result<(), String> {
    ipc::request(&json!({"Output": {"output": connector, "action": if on { "On" } else { "Off" }}})).map(|_| ())
}
/// Was muss sofort geschehen? (Anschluss, an/aus)
pub fn urgent(outs: &[Output], book: &Book) -> Vec<(String, bool)> {
    // Nichts mehr an: Laptop einschalten, sonst alles, was da ist.
    if !outs.is_empty() && outs.iter().all(|o| o.logical.is_none()) {
        let int: Vec<_> = outs.iter().filter(|o| o.internal()).collect();
        let who = if int.is_empty() { outs.iter().collect() } else { int };
        return who.into_iter().map(|o| (o.id.connector.clone(), true)).collect();
    }
    let Some(p) = book.active(outs) else { return vec![] };
    let other = |c: &str| outs.iter().any(|o| o.id.connector != c && !o.internal() && o.logical.is_some());
    outs.iter().filter(|o| o.internal() && o.logical.is_some() && p.laptop_off(&o.id) && other(&o.id.connector)).map(|o| (o.id.connector.clone(), false)).collect()
}

// ---------------------------------------------------------------- Helfer
fn run_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from)
}
/// Je niri-Sitzung eigene Sperren.
fn lock_file(what: &str) -> PathBuf {
    let s = std::env::var("NIRI_SOCKET").unwrap_or_default();
    let s = Path::new(&s).file_name().unwrap_or_default().to_string_lossy().into_owned();
    run_dir().join(format!("niri-settings-{what}-{s}.lock"))
}
/// Sperre, solange der Rückgabewert lebt. None = hat schon jemand.
pub fn lock(what: &str) -> Option<fs::File> {
    let f = fs::OpenOptions::new().create(true).truncate(false).write(true).open(lock_file(what)).ok()?;
    f.try_lock().ok()?;
    Some(f)
}
pub fn running() -> bool {
    lock_file("watch").exists() && lock("watch").is_none()
}
/// Pfad, unter dem das Programm nach einem Neustart noch da ist.
pub fn exe() -> String {
    let me = std::env::current_exe().unwrap_or_default();
    let mounted = std::env::var_os("APPDIR").is_some_and(|d| !d.is_empty() && me.starts_with(&d));
    let path = match std::env::var_os("APPIMAGE").filter(|_| mounted) {
        Some(a) => PathBuf::from(a),
        None => me,
    };
    // alya-appimage legt es fest dorthin; eine Datei in Downloads wird eher gelöscht.
    let fixed = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Applications/Niri-Settings.AppImage");
    if mounted && fixed.is_file() { fixed } else { path }.to_string_lossy().into_owned()
}
pub fn start_helper() -> Result<(), String> {
    if running() { Ok(()) } else { ipc::spawn(&[&exe(), "--watch"]) }
}
pub fn is_helper(args: &[String]) -> bool {
    args.len() == 2 && args[1] == "--watch"
}
/// Autostart-Eintrag anlegen, Pfad berichtigen oder entfernen. true = etwas geändert
pub fn autostart(st: &mut Store, want: bool) -> bool {
    let all: Vec<_> = st.tops(&["spawn-at-startup"]).into_iter().filter(|l| is_helper(&l.node.args.iter().map(|a| a.value.text()).collect::<Vec<_>>())).collect();
    let desc = t("switch screen profiles", "Bildschirm-Profile umschalten");
    match all.first() {
        None if want => st.add_top("spawn-at-startup", &[exe().into(), "--watch".into()], None, "monitors", desc),
        Some(l) if !want && st.modifiable(l.doc) => st.delete(l.doc, &l.node, "monitors", desc),
        Some(l) if want && st.modifiable(l.doc) && crate::store::find_program(&l.node.arg_text()).is_none() => st.set_args(l, &[exe().into(), "--watch".into()], "monitors", desc),
        _ => return false,
    }
    true
}

/// Profil in die Config schreiben. Ok(true) = es hat sich etwas geändert
pub fn write_profile(p: &Profile, outs: Vec<Output>, st: &mut Store) -> Result<bool, String> {
    let mut s = MonState::default();
    s.load(outs, st);
    p.apply_to(&mut s);
    s.settle();
    s.write(st)?;
    if !st.dirty() {
        return Ok(false);
    }
    st.flush()?;
    st.save();
    Ok(true)
}

struct Watch {
    root: PathBuf,
    last: Option<Vec<String>>,
}
impl Watch {
    /// false = nichts mehr zu tun, Helfer beenden
    fn step(&mut self) -> bool {
        let book = Book::load(&self.root);
        if book.0.is_empty() {
            return false;
        }
        let Ok(outs) = ipc::outputs() else { return true };
        let todo = urgent(&outs, &book);
        for (c, on) in &todo {
            if let Err(e) = switch(c, *on) {
                eprintln!("{c}: {e}");
            }
        }
        let key = set_key(outs.iter().map(|o| &o.id));
        if outs.is_empty() || self.last.as_ref() == Some(&key) {
            return true;
        }
        // Solange in der App etwas offen ist, schreibt nur sie. Danach kommt der nächste Durchlauf.
        let Some(_l) = lock("edit") else { return true };
        self.last = Some(key);
        let Some(p) = book.active(&outs) else { return true };
        let mut st = Store::with(self.root.clone(), pref("mode").as_deref() != Some("inplace"), run_dir().join("niri-settings-watch.json"));
        match write_profile(p, outs.clone(), &mut st) {
            Ok(n) => println!("{} {}{}", t("Profile", "Profil"), p.name, if n { "" } else { t(" (already set)", " (schon eingestellt)") }),
            Err(e) => eprintln!("{}: {e}", p.name),
        }
        for o in outs.iter().filter(|o| o.internal() && o.logical.is_none() && p.screen(&o.id).is_some_and(|s| s.on)) {
            let _ = switch(&o.id.connector, true);
        }
        true
    }
}
/// Läuft im Hintergrund: wartet auf Ereignisse von niri, dazu alle fünf Sekunden ein Blick zur Sicherheit.
pub fn watch() -> Result<(), String> {
    // Steht schon ein Helfer bereit, braucht es keinen zweiten.
    let Some(_me) = lock("watch") else { return Ok(()) };
    let mut w = Watch { root: config_home().join("niri"), last: None };
    let sock = std::env::var("NIRI_SOCKET").map_err(|_| "NIRI_SOCKET".to_string())?;
    let mut fails = 0;
    while w.step() {
        let Some(mut r) = events(&sock) else {
            // niri beendet?
            fails += 1;
            if fails > 5 {
                return Ok(());
            }
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        fails = 0;
        let mut line = String::new();
        loop {
            match r.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    let hit = line.starts_with("{\"WorkspacesChanged\"") || line.starts_with("{\"ConfigLoaded\"");
                    line.clear();
                    if hit && !w.step() {
                        return Ok(());
                    }
                }
                // Angefangene Zeile bleibt in `line` stehen.
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    if !w.step() {
                        return Ok(());
                    }
                }
                Err(_) => break,
            }
        }
    }
    Ok(())
}
fn events(sock: &str) -> Option<BufReader<UnixStream>> {
    let mut s = UnixStream::connect(sock).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    s.write_all(b"\"EventStream\"\n").ok()?;
    Some(BufReader::new(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::{Logical, Mode};
    fn out(c: &str, model: &str, on: bool) -> Output {
        Output {
            id: OutputId { connector: c.into(), make: if model.is_empty() { "Unknown" } else { "Dell" }.into(), model: if model.is_empty() { "Unknown" } else { model }.into(), serial: None },
            modes: vec![Mode { w: 1920, h: 1080, hz: 60000, preferred: true }, Mode { w: 1920, h: 1080, hz: 120000, preferred: false }],
            logical: on.then(|| Logical { x: 0, y: 0, w: 1920, h: 1080, scale: 1., transform: "normal".into() }),
            current: on.then_some(0),
            ..ipc::bare(&OutputId::default())
        }
    }
    fn store(tag: &str) -> Store {
        let d = std::env::temp_dir().join(format!("ns-prof-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("niri")).unwrap();
        fs::write(d.join("niri/config.kdl"), "output \"eDP-1\" {\n    position x=0 y=0\n}\ninclude \"niri-settings.kdl\"\n").unwrap();
        fs::write(d.join("niri/niri-settings.kdl"), "").unwrap();
        Store::with(d.join("niri"), true, d.join("j"))
    }
    fn state(outs: &[Output], st: &Store) -> MonState {
        let mut s = MonState::default();
        s.load(outs.to_vec(), st);
        s
    }
    #[test]
    fn external_only_never_writes_off() {
        let mut st = store("off");
        let outs = [out("eDP-1", "Panel", true), out("HDMI-A-1", "U27", true)];
        let mut s = state(&outs, &st);
        let hz = outs[1].modes[1];
        s.change(0, |d| d.on = false);
        s.change(1, |d| d.mode = ModeSel::Fixed(hz));
        let mut b = Book::default();
        b.put(Profile::from("Schreibtisch", &s));
        b.save(&st.root).unwrap();
        assert!(write_profile(&b.0[0], outs.to_vec(), &mut st).unwrap());
        assert!(st.docs.iter().all(|d| !d.text.contains("off")), "kein festes off");
        assert!(st.docs.iter().any(|d| d.text.contains("1920x1080@120.000")));
        // Wiedergelesen gleich, und die Seite zeigt den Laptop als aus.
        let b2 = Book::load(&st.root);
        assert_eq!(b, b2);
        assert!(!state(&outs, &st).mons[0].orig.on);
        // Extern an: Laptop aus. Kabel weg: Laptop an. Beides ohne Config.
        assert_eq!(urgent(&outs, &b), [("eDP-1".to_string(), false)]);
        assert_eq!(urgent(&[out("eDP-1", "Panel", false)], &b), [("eDP-1".to_string(), true)]);
        assert!(urgent(&[out("eDP-1", "Panel", true)], &b).is_empty());
        assert!(urgent(&[out("eDP-1", "Panel", false), out("HDMI-A-1", "U27", true)], &b).is_empty());
        // Auch wenn das Kabel abgezogen ist, während ein anderer, ausgeschalteter noch dranhängt.
        assert_eq!(urgent(&[out("eDP-1", "Panel", false), out("DP-3", "X", false)], &b), [("eDP-1".to_string(), true)]);
        // Desktop ohne Laptop-Bildschirm: alle an.
        assert_eq!(urgent(&[out("DP-1", "A", false), out("DP-2", "B", false)], &b).len(), 2);
        // Zweites Mal nichts zu schreiben.
        assert!(!write_profile(&b.0[0], outs.to_vec(), &mut st).unwrap());
    }
    #[test]
    fn old_hard_off_is_replaced() {
        let mut st = store("hard");
        let id = OutputId { connector: "eDP-1".into(), ..Default::default() };
        st.out_put(&id, "off", &[], &[], "monitors", "x").unwrap();
        st.flush().unwrap();
        st.save();
        let outs = [out("eDP-1", "Panel", false), out("HDMI-A-1", "U27", true)];
        let s = state(&outs, &st);
        assert!(!s.mons[0].orig.on);
        assert!(write_profile(&Profile::from("a", &s), outs.to_vec(), &mut st).unwrap());
        assert!(st.output(&id).unwrap().node.child("off").is_none());
    }
    #[test]
    fn profiles_fit_by_monitor_not_by_port() {
        let st = store("fit");
        let a = [out("eDP-1", "Panel", true), out("HDMI-A-1", "U27", true)];
        let p = Profile::from("a", &state(&a, &st));
        assert!(p.fits(&[out("eDP-1", "Panel", true), out("DP-2", "U27", true)]));
        assert!(!p.fits(&[out("eDP-1", "Panel", true)]));
        assert!(!p.fits(&[out("eDP-1", "Panel", true), out("HDMI-A-1", "Beamer", true)]));
        let q = Profile::from("q", &state(&[out("DP-1", "", true)], &st));
        assert!(q.fits(&[out("DP-1", "", true)]) && !q.fits(&[out("DP-2", "", true)]));
        let mut b = Book(vec![p.clone()]);
        assert_eq!(b.free_name("a"), "a 2");
        b.put(Profile { name: "b".into(), ..p });
        assert_eq!(b.active(&a).unwrap().name, "b");
    }
    #[test]
    fn autostart_entry() {
        let mut st = store("auto");
        assert!(autostart(&mut st, true) && !autostart(&mut st, true));
        st.flush().unwrap();
        st.validate().unwrap();
        let l = st.tops(&["spawn-at-startup"]).pop().unwrap();
        st.set_args(&l, &["/gibt/es/nicht".into(), "--watch".into()], "x", "x");
        assert!(autostart(&mut st, true));
        assert_eq!(st.tops(&["spawn-at-startup"])[0].node.arg_text(), exe());
        assert!(autostart(&mut st, false) && st.tops(&["spawn-at-startup"]).is_empty());
    }
}

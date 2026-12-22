//! Schrift, Icons und Farbschema der Programme: GTK (gsettings und settings.ini), fontconfig für niri und Qt, Terminals, Noctalia.
//! Das steht nicht in der niri-Config und gilt deshalb sofort; zurück geht es über die Meldung.
use crate::i18n::t;
use crate::store::{config_home, find_program, pref, set_pref};
use crate::tools;
use crate::ui::{U, combo, esc, group, info_row, text_btn};
use adw::prelude::*;
use gtk::{glib, pango};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;

const PG: &str = "look";
const SCHEMA: &str = "org.gnome.desktop.interface";
const FONTCONFIG: &str = "fontconfig/conf.d/52-niri-settings.conf";
const FC: [(&str, &[&str]); 2] = [("ui", &["sans-serif", "system-ui"]), ("mono", &["monospace"])];

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}
/// Programme des Systems dürfen nichts aus dem AppImage erben, sonst landen Einstellungen im Leeren.
fn host(cmd: &str) -> Option<Command> {
    let mut c = Command::new(find_program(cmd)?);
    for k in ["GSETTINGS_SCHEMA_DIR", "GSETTINGS_BACKEND", "GIO_MODULE_DIR", "GIO_EXTRA_MODULES", "LD_LIBRARY_PATH", "LD_PRELOAD", "GTK_PATH", "GTK_EXE_PREFIX", "GTK_DATA_PREFIX"] {
        c.env_remove(k);
    }
    if let (Some(a), Ok(d)) = (std::env::var("APPDIR").ok().filter(|a| !a.is_empty()), std::env::var("XDG_DATA_DIRS")) {
        c.env("XDG_DATA_DIRS", d.split(':').filter(|x| !x.is_empty() && !x.starts_with(&a)).chain(["/usr/local/share", "/usr/share"]).collect::<Vec<_>>().join(":"));
    }
    Some(c)
}
fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let gone = || format!("{cmd}: {}", t("not installed", "nicht installiert"));
    let mut c = host(cmd).ok_or_else(gone)?;
    c.env("GIO_USE_VFS", "local");
    // Auf einem frischen System ohne Desktop gibt es keinen Bus, ohne den gsettings nichts speichert.
    let bus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() || std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|d| Path::new(&d).join("bus").exists());
    if cmd == "gsettings" && args[0] == "set" && !bus {
        if let Some(mut d) = host("dbus-run-session") {
            d.env("GIO_USE_VFS", "local");
            // Dienste, die der Bus nebenbei startet, hielten eine Pipe offen und output() käme nie zurück.
            let s = d.arg("--").arg(c.get_program()).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map_err(|e| format!("{cmd}: {e}"))?;
            return if s.success() { Ok(String::new()) } else { Err(format!("{cmd}: {s}")) };
        }
    }
    let o = c.args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()) } else { Err(format!("{cmd}: {}", String::from_utf8_lossy(&o.stderr).trim())) }
}
/// 'Text' oder uint32 24 aus gsettings
fn unquote(v: &str) -> String {
    match glib::Variant::parse(None, v) {
        Ok(x) => x.str().map(str::to_string).unwrap_or_else(|| v.rsplit(' ').next().unwrap_or(v).to_string()),
        _ => v.to_string(),
    }
}
type Values = BTreeMap<String, String>;
fn settings() -> Values {
    let s = run("gsettings", &["list-recursively", SCHEMA]).unwrap_or_default();
    s.lines().filter_map(|l| { let (k, v) = l.strip_prefix(SCHEMA)?.trim().split_once(' ')?; Some((k.to_string(), unquote(v))) }).collect()
}

// ---- Dateien ----

/// `key=value` im Abschnitt [Settings] setzen, alles andere bleibt.
fn ini_set(text: &str, key: &str, val: &str) -> String {
    let mut out: Vec<String> = vec![];
    let (mut inside, mut done) = (false, false);
    for l in text.lines() {
        let x = l.trim();
        if x.starts_with('[') {
            if inside && !done {
                let at = out.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
                out.insert(at, format!("{key}={val}"));
                done = true;
            }
            inside = x == "[Settings]";
        } else if inside && x.split('=').next().is_some_and(|k| k.trim() == key) {
            if !done {
                out.push(format!("{key}={val}"));
            }
            done = true;
            continue;
        }
        out.push(l.to_string());
    }
    if !done {
        if !inside {
            out.push("[Settings]".into());
        }
        out.push(format!("{key}={val}"));
    }
    out.join("\n") + "\n"
}
/// GTK 2: `key="value"`
fn rc_set(text: &str, key: &str, val: &str) -> String {
    let new = format!("{key}=\"{val}\"");
    let mut hit = false;
    let mut v: Vec<String> = text.lines().map(|l| if l.split('=').next().is_some_and(|k| k.trim() == key) { hit = true; new.clone() } else { l.into() }).collect();
    if !hit {
        v.push(new);
    }
    v.join("\n") + "\n"
}
fn ghostty_set(text: &str, family: &str) -> String {
    let new = format!("font-family = {family}");
    let mut hit = false;
    // Weitere font-family-Zeilen sind Ersatzschriften und bleiben.
    let mut v: Vec<String> = text.lines().map(|l| {
        if !hit && l.split_once('=').is_some_and(|(k, v)| k.trim() == "font-family" && !matches!(v.trim(), "" | "\"\"")) { hit = true; new.clone() } else { l.into() }
    }).collect();
    if !hit {
        v.push(new);
    }
    v.join("\n") + "\n"
}
/// foot: Familie ersetzen; Größe, Optionen und Ersatzschriften bleiben.
fn foot_set(text: &str, family: &str) -> String {
    let (mut main, mut hit) = (true, false);
    let mut v: Vec<String> = vec![];
    for l in text.lines() {
        let x = l.trim();
        if x.starts_with('[') {
            main = x == "[main]";
        }
        match x.split_once('=') {
            Some((k, f)) if main && !hit && k.trim() == "font" => {
                let f = f.trim();
                let end = f.find([':', ',']).unwrap_or(f.len());
                v.push(format!("font={family}{}", &f[end..]));
                hit = true;
            }
            _ => v.push(l.into()),
        }
    }
    if !hit {
        let at = v.iter().position(|l| l.trim() == "[main]").map_or(0, |i| i + 1);
        v.insert(at, format!("font={family}:size=10"));
    }
    v.join("\n") + "\n"
}
fn xml(s: &str) -> String {
    esc(s)
}
/// Standardschriften für alles, was nur „sans“ oder „monospace“ kennt: niri selbst, Qt, Browser.
fn fontconfig(fonts: &Values) -> String {
    let mut s = String::from("<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n<!-- Von Niri Settings geschrieben -->\n<fontconfig>\n");
    for (k, names) in FC {
        let Some(f) = fonts.get(k) else { continue };
        for n in names {
            s += &format!("  <alias binding=\"same\"><family>{n}</family><prefer><family>{}</family></prefer></alias> <!-- {k} -->\n", xml(f));
        }
    }
    s + "</fontconfig>\n"
}
fn read_fontconfig(text: &str) -> Values {
    let mut v = Values::new();
    for l in text.lines() {
        let Some(k) = FC.iter().map(|f| f.0).find(|k| l.trim_end().ends_with(&format!("<!-- {k} -->"))) else { continue };
        if let Some(f) = l.split_once("<prefer><family>").and_then(|x| x.1.split_once("</family>")) {
            v.insert(k.into(), f.0.replace("&lt;", "<").replace("&gt;", ">").replace("&apos;", "'").replace("&#39;", "'").replace("&quot;", "\"").replace("&amp;", "&"));
        }
    }
    v
}

// ---- Ändern, mit Rückweg ----

#[derive(Default)]
struct Undo {
    files: Vec<(PathBuf, Option<String>)>,
    gs: Vec<(String, String)>,
    noctalia: Vec<(String, String)>,
}
struct Change {
    undo: Undo,
    errs: Vec<String>,
}
impl Change {
    fn new() -> Self {
        Change { undo: Undo::default(), errs: vec![] }
    }
    fn file(&mut self, p: PathBuf, f: impl FnOnce(&str) -> String) {
        let old = match fs::read_to_string(&p) {
            Ok(s) => Some(s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            // Unlesbares nicht überschreiben
            Err(e) => return self.errs.push(format!("{}: {e}", p.display())),
        };
        let new = f(old.as_deref().unwrap_or(""));
        if old.as_deref() == Some(&new) {
            return;
        }
        match p.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(&p, new)) {
            Ok(()) => self.undo.files.push((p, old)),
            Err(e) => self.errs.push(format!("{}: {e}", p.display())),
        }
    }
    fn gs(&mut self, key: &str, val: &str) {
        let old = match run("gsettings", &["get", SCHEMA, key]) {
            Ok(o) => o,
            Err(e) => return self.errs.push(e),
        };
        let new = if val.parse::<i32>().is_ok() { val.to_string() } else { val.to_variant().print(false).to_string() };
        match run("gsettings", &["set", SCHEMA, key, &new]) {
            Ok(_) => self.undo.gs.push((key.into(), old)),
            Err(e) => return self.errs.push(e),
        }
        // gsettings meldet auch dann Erfolg, wenn es nirgends speichern konnte.
        if run("gsettings", &["get", SCHEMA, key]).is_ok_and(|v| unquote(&v) != val) {
            self.errs.push(format!("gsettings: {key} {}", t("was not saved", "wurde nicht gespeichert")));
        }
    }
    /// Ein GTK-Wert überall dort, wo ihn die verschiedenen GTK-Versionen suchen
    fn gtk(&mut self, key: &str, ini: &str, val: &str) {
        self.gs(key, val);
        for d in ["gtk-3.0/settings.ini", "gtk-4.0/settings.ini"] {
            self.file(config_home().join(d), |s| ini_set(s, ini, val));
        }
        let rc = home().join(".gtkrc-2.0");
        if rc.exists() && ini != "gtk-application-prefer-dark-theme" {
            self.file(rc, |s| rc_set(s, ini, val));
        }
    }
    fn fontconfig(&mut self, mono: bool, family: &str) {
        self.file(config_home().join(FONTCONFIG), |s| {
            let mut v = read_fontconfig(s);
            v.insert(if mono { "mono" } else { "ui" }.into(), family.into());
            fontconfig(&v)
        });
    }
    fn terminals(&mut self, family: &str) {
        for (exe, f, set) in [("ghostty", "ghostty/config", ghostty_set as fn(&str, &str) -> String), ("foot", "foot/foot.ini", foot_set)] {
            let p = config_home().join(f);
            if p.exists() || find_program(exe).is_some() {
                self.file(p, |s| set(s, family));
            }
        }
    }
    fn scheme(&mut self, s: &str) {
        self.gs("color-scheme", s);
        for d in ["gtk-3.0/settings.ini", "gtk-4.0/settings.ini"] {
            self.file(config_home().join(d), |x| ini_set(x, "gtk-application-prefer-dark-theme", if s == "prefer-dark" { "1" } else { "0" }));
        }
    }
    fn noctalia(&mut self, family: &str) {
        for p in ["shell.font_family", "bar.default.font_family"] {
            let Ok(old) = run("noctalia", &["msg", "config-get", p]) else { continue };
            let old = old.trim_matches(['\'', '"']).to_string();
            // Ist nichts eingetragen, folgt Noctalia schon von selbst der GTK-Schrift.
            if old.is_empty() {
                continue;
            }
            match run("noctalia", &["msg", "config-set", p, &toml(family)]) {
                Ok(_) => self.undo.noctalia.push((p.into(), old)),
                Err(e) => self.errs.push(e),
            }
        }
    }
}
fn toml(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}
impl Undo {
    fn back(&self) -> Vec<String> {
        let mut errs = vec![];
        for (p, old) in self.files.iter().rev() {
            let r = match old {
                Some(s) => fs::write(p, s),
                None => fs::remove_file(p),
            };
            errs.extend(r.err().map(|e| format!("{}: {e}", p.display())));
        }
        for (k, v) in self.gs.iter().rev() {
            errs.extend(run("gsettings", &["set", SCHEMA, k, v]).err());
        }
        for (k, v) in self.noctalia.iter().rev() {
            errs.extend(run("noctalia", &["msg", "config-set", k, &toml(v)]).err());
        }
        errs
    }
}
/// Diese App sofort mitziehen; ohne Portal erfährt sie es sonst erst beim nächsten Start.
fn own(v: &Values) {
    let Some(s) = gtk::Settings::default() else { return };
    if let Some(f) = v.get("font-name") {
        s.set_gtk_font_name(Some(f));
    }
    if let Some(i) = v.get("icon-theme") {
        s.set_gtk_icon_theme_name(Some(i));
    }
}
fn done(ui: &U, what: &str, c: Change) {
    own(&settings());
    ui.rebuild(PG);
    if let Some(e) = c.errs.first() {
        ui.toast(e);
    }
    let u = ui.clone();
    ui.toast_undo(what, move || {
        if let Some(e) = c.undo.back().first() {
            u.toast(e);
        }
        own(&settings());
        u.rebuild(PG);
    });
}
fn on(key: &str) -> bool {
    pref(key).as_deref() != Some("0")
}
/// `mono`: Schrift mit fester Breite, sonst die der Oberfläche
fn set_font(ui: &U, mono: bool, d: &pango::FontDescription) {
    let Some(family) = d.family().map(|f| f.to_string()) else { return };
    let mut c = Change::new();
    let text = d.to_string();
    if mono {
        c.gs("monospace-font-name", &text);
    } else {
        c.gtk("font-name", "gtk-font-name", &text);
        c.gs("document-font-name", &text);
    }
    c.fontconfig(mono, &family);
    if mono && on("look-terminals") {
        c.terminals(&family);
    }
    if !mono && on("look-noctalia") && find_program("noctalia").is_some() {
        c.noctalia(&family);
    }
    done(ui, &format!("{}: {text}", t("Font", "Schrift")), c);
}

// ---- Export und Import ----

/// Was auf einen neuen Rechner mitgeht: (gsettings, settings.ini)
const KEYS: [(&str, &str); 8] = [
    ("font-name", "gtk-font-name"), ("document-font-name", ""), ("monospace-font-name", ""), ("icon-theme", "gtk-icon-theme-name"),
    ("gtk-theme", "gtk-theme-name"), ("color-scheme", ""), ("cursor-theme", "gtk-cursor-theme-name"), ("cursor-size", "gtk-cursor-theme-size"),
];
fn family(font: &str) -> Option<String> {
    pango::FontDescription::from_string(font).family().map(|f| f.to_string()).filter(|f| !f.is_empty())
}
fn terminal_family() -> Option<String> {
    let get = |f: &str, k: &str| {
        let s = fs::read_to_string(config_home().join(f)).ok()?;
        s.lines().find_map(|l| { let (a, v) = l.split_once('=')?; (a.trim() == k).then(|| v.split([':', ',']).next().unwrap_or("").trim().trim_matches('"').to_string()) }).filter(|v| !v.is_empty())
    };
    get("ghostty/config", "font-family").or_else(|| get("foot/foot.ini", "font"))
}
/// Inhalt von look/settings.json. None, wenn sich hier nichts auslesen lässt.
pub fn export() -> Option<String> {
    let mut v = settings();
    v.retain(|k, _| KEYS.iter().any(|x| x.0 == k));
    if v.is_empty() {
        return None;
    }
    if let Some(f) = terminal_family() {
        v.insert("terminal".into(), f);
    }
    serde_json::to_string_pretty(&v).ok()
}
/// Die Datei kann von überall kommen: nur bekannte, einzeilige Werte annehmen.
pub fn read(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut v: Values = serde_json::from_str(text).map_err(|e| e.to_string())?;
    v.retain(|k, x| (k == "terminal" || KEYS.iter().any(|y| y.0 == k)) && !x.is_empty() && !x.contains(|c: char| c.is_control() || c == '"' || c == '\\')
        && (k != "cursor-size" || x.parse::<u32>().is_ok_and(|n| (1..=512).contains(&n))) && (k != "color-scheme" || ["default", "prefer-dark", "prefer-light"].contains(&x.as_str())));
    Ok(v)
}
pub fn describe(v: &BTreeMap<String, String>) -> String {
    let mut x: Vec<&str> = vec![];
    for k in ["font-name", "monospace-font-name", "icon-theme"] {
        x.extend(v.get(k).map(String::as_str).filter(|s| !x.contains(s)));
    }
    x.join(", ")
}
fn has_theme(name: &str) -> bool {
    data_dirs("icons").iter().any(|d| d.join(name).join("index.theme").is_file())
}
/// Schriften und Designs, die es auf diesem Rechner nicht gibt
pub fn missing(v: &BTreeMap<String, String>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    if let Ok(all) = run("fc-list", &[":", "family"]) {
        let have: Vec<String> = all.lines().flat_map(|l| l.split(',')).map(|f| f.trim().replace('\\', "").to_lowercase()).collect();
        for f in ["font-name", "document-font-name", "monospace-font-name"].iter().filter_map(|k| family(v.get(*k)?)).chain(v.get("terminal").cloned()) {
            let l = f.to_lowercase();
            if !have.contains(&l) && !["sans", "sans-serif", "serif", "monospace", "system-ui"].contains(&l.as_str()) && !out.contains(&f) {
                out.push(f);
            }
        }
    }
    if let Some(i) = v.get("icon-theme").filter(|i| !has_theme(i)) {
        out.push(i.clone());
    }
    if let Some(c) = v.get("cursor-theme").filter(|c| *c != "default" && !tools::cursor_themes().contains(c)) {
        if !out.contains(c) {
            out.push(c.clone());
        }
    }
    out
}
/// Übernehmen. Geänderte Dateien und die alten Werte bleiben als .bak-<Zeit> liegen. Gibt Probleme zurück.
pub fn apply(v: &BTreeMap<String, String>, stamp: &str) -> Vec<String> {
    let mut c = Change::new();
    let old = export();
    for (k, ini) in KEYS {
        let Some(x) = v.get(k) else { continue };
        // Ohne das Design zeigen GTK-Programme kaputte Symbole; Schriften haben dagegen einen Ersatz.
        if k == "icon-theme" && !has_theme(x) {
            c.errs.push(format!("{x} {}", t("is not installed, icons stay as they are", "ist nicht installiert, die Icons bleiben wie bisher")));
            continue;
        }
        match (k, ini) {
            ("color-scheme", _) => c.scheme(x),
            (_, "") => c.gs(k, x),
            _ => c.gtk(k, ini, x),
        }
    }
    for (k, mono) in [("font-name", false), ("monospace-font-name", true)] {
        if let Some(f) = v.get(k).and_then(|x| family(x)) {
            c.fontconfig(mono, &f);
        }
    }
    if let Some(f) = v.get("terminal") {
        c.terminals(f);
    }
    for (i, (p, old)) in c.undo.files.iter().enumerate() {
        // Mehrfach geänderte Dateien: nur der erste Stand ist das Original.
        if let Some(s) = old.as_ref().filter(|_| !c.undo.files[..i].iter().any(|x| x.0 == *p)) {
            let to = p.with_file_name(format!("{}.bak-{stamp}", p.file_name().unwrap_or_default().to_string_lossy()));
            c.errs.extend(fs::write(&to, s).err().map(|e| format!("{}: {e}", to.display())));
        }
    }
    if let Some(s) = old {
        let d = config_home().join("niri-settings");
        c.errs.extend(fs::create_dir_all(&d).and_then(|()| fs::write(d.join(format!("look.json.bak-{stamp}")), s)).err().map(|e| e.to_string()));
    }
    c.errs.dedup();
    c.errs
}
/// Nach einem Import auch diese Fenster umstellen
pub fn refresh() {
    own(&settings());
}

// ---- Icon- und GTK-Themen ----

fn data_dirs(sub: &str) -> Vec<PathBuf> {
    let own = std::env::var_os("APPDIR").filter(|d| !d.is_empty()).map(PathBuf::from);
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let mut v = vec![home().join(format!(".{sub}")), home().join(".local/share").join(sub)];
    v.extend(data.split(':').chain(["/usr/local/share", "/usr/share"]).filter(|d| !d.is_empty()).map(|d| Path::new(d).join(sub)));
    v.retain(|d| own.as_ref().is_none_or(|o| !d.starts_with(o)));
    let mut seen = vec![];
    v.retain(|d| !seen.contains(d) && { seen.push(d.clone()); true });
    v
}
fn themes(dirs: &[PathBuf], ok: impl Fn(&Path) -> bool) -> Vec<String> {
    let mut v: Vec<String> = dirs.iter().filter_map(|d| fs::read_dir(d).ok()).flatten().flatten().filter(|e| ok(&e.path())).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort_by_key(|s| s.to_lowercase());
    v.dedup();
    v
}
/// Mit Icons, also nicht nur Mauszeiger, und nicht versteckt
fn has_icons(p: &Path) -> bool {
    let Ok(s) = fs::read_to_string(p.join("index.theme")) else { return false };
    let get = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)?.trim_start().strip_prefix('=').map(|v| v.trim().to_string())).unwrap_or_default();
    !matches!(p.file_name().and_then(|n| n.to_str()), Some("hicolor" | "default")) && !get("Directories").is_empty() && get("Hidden") != "true"
}
const SAMPLE: [&str; 6] = ["folder", "user-home", "utilities-terminal", "text-x-generic", "image-x-generic", "applications-system"];
fn samples(name: &str, dirs: &[PathBuf], scale: i32) -> gtk::Box {
    let th = gtk::IconTheme::new();
    th.set_search_path(&dirs.iter().map(PathBuf::as_path).collect::<Vec<_>>());
    th.set_theme_name(Some(name));
    let b = gtk::Box::builder().spacing(6).valign(gtk::Align::Center).build();
    for i in SAMPLE {
        if th.has_icon(i) {
            let p = th.lookup_icon(i, &[], 32, scale, gtk::TextDirection::None, gtk::IconLookupFlags::empty());
            b.append(&gtk::Image::builder().paintable(&p).pixel_size(28).build());
        }
    }
    b
}
fn set_icons(ui: &U, name: &str) {
    let mut c = Change::new();
    c.gtk("icon-theme", "gtk-icon-theme-name", name);
    done(ui, &format!("Icons: {name}"), c);
}
fn icon_dialog(ui: &U, now: &str) {
    let dirs = data_dirs("icons");
    let names = themes(&dirs, has_icons);
    let d = ui.dialog(t("Icon theme", "Icon-Design"), "", &[("cancel", t("Cancel", "Abbrechen"))]);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let search = gtk::SearchEntry::builder().placeholder_text(t("Search…", "Suchen …")).build();
    b.append(&search);
    let filter = gtk::StringFilter::builder().expression(gtk::PropertyExpression::new(gtk::StringObject::static_type(), gtk::Expression::NONE, "string")).ignore_case(true).match_mode(gtk::StringFilterMatchMode::Substring).build();
    search.bind_property("text", &filter, "search").build();
    let model = gtk::FilterListModel::new(Some(gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>())), Some(filter));
    // Nur sichtbare Zeilen laden ihre Vorschau; Tela allein bringt über 40 Designs mit.
    let f = gtk::SignalListItemFactory::new();
    let scale = ui.win.scale_factor();
    let now = now.to_string();
    let cache: Rc<RefCell<BTreeMap<String, gtk::Box>>> = Default::default();
    f.connect_bind(move |_, i| {
        let Some(i) = i.downcast_ref::<gtk::ListItem>() else { return };
        let Some(name) = i.item().and_downcast::<gtk::StringObject>().map(|s| s.string().to_string()) else { return };
        let row = cache.borrow_mut().entry(name.clone()).or_insert_with(|| {
            let r = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).margin_top(8).margin_bottom(8).margin_start(8).margin_end(8).build();
            r.append(&gtk::Label::builder().label(&name).xalign(0.).hexpand(true).ellipsize(pango::EllipsizeMode::End).css_classes(if name == now { ["heading"] } else { ["body"] }).build());
            r.append(&samples(&name, &dirs, scale));
            r
        }).clone();
        if let Some(p) = row.parent() {
            p.set_property("child", gtk::Widget::NONE);
        }
        i.set_child(Some(&row));
    });
    f.connect_unbind(|_, i| if let Some(i) = i.downcast_ref::<gtk::ListItem>() { i.set_child(gtk::Widget::NONE) });
    let list = gtk::ListView::builder().model(&gtk::NoSelection::new(Some(model))).factory(&f).single_click_activate(true).css_classes(["navigation-sidebar"]).build();
    let (u, d2) = (ui.clone(), d.clone());
    list.connect_activate(move |l, i| {
        if let Some(s) = l.model().and_then(|m| m.item(i)).and_downcast::<gtk::StringObject>() {
            set_icons(&u, &s.string());
        }
        d2.close();
    });
    b.append(&gtk::ScrolledWindow::builder().child(&list).min_content_height(380).min_content_width(440).hscrollbar_policy(gtk::PolicyType::Never).build());
    d.set_extra_child(Some(&b));
    d.present(Some(&ui.win));
}

pub fn page(ui: &U) -> gtk::Widget {
    let pg = adw::PreferencesPage::new();
    let v = settings();
    let get = |k: &str| v.get(k).cloned().unwrap_or_default();

    let g = group(&pg, t("Font", "Schrift"), t("Applies at once to GTK and Qt programs. niri shows it after the next login, open programs often only after a restart.", "Gilt sofort für GTK- und Qt-Programme. niri selbst zeigt sie nach dem nächsten Anmelden, offene Programme oft erst nach einem Neustart."));
    if v.is_empty() {
        g.add(&info_row(t("gsettings is missing", "gsettings fehlt"), t("Part of glib. Fonts and icons cannot be changed without it.", "Gehört zu glib. Ohne das Programm lassen sich Schrift und Icons nicht ändern.")));
        return pg.upcast();
    }
    for (mono, title, sub, key) in [
        (false, t("Interface", "Oberfläche"), t("Menus, buttons, window titles", "Menüs, Knöpfe, Fenstertitel"), "font-name"),
        (true, t("Fixed width", "Feste Breite"), t("Terminals and text editors", "Terminals und Texteditoren"), "monospace-font-name"),
    ] {
        let d = pango::FontDescription::from_string(&get(key));
        let b = gtk::FontDialogButton::builder().dialog(&gtk::FontDialog::builder().title(title).modal(true).build()).font_desc(&d).level(gtk::FontLevel::Font).valign(gtk::Align::Center).build();
        let u = ui.clone();
        b.connect_font_desc_notify(move |b| if let Some(n) = b.font_desc().filter(|n| *n != d) { set_font(&u, mono, &n) });
        let r = info_row(title, sub);
        r.add_suffix(&b);
        g.add(&r);
    }
    for (key, exe, title, sub) in [
        ("look-noctalia", &["noctalia"][..], t("Use the interface font in Noctalia too", "Schrift der Oberfläche auch in Noctalia"), t("Bar, launcher and control center", "Leiste, Starter und Kontrollzentrum")),
        ("look-terminals", &["ghostty", "foot"][..], t("Use the fixed width font in terminals too", "Feste Breite auch in Terminals"), t("Ghostty and foot, in new windows", "Ghostty und foot, in neuen Fenstern")),
    ] {
        if exe.iter().any(|e| find_program(e).is_some()) {
            let w = adw::SwitchRow::builder().title(title).subtitle(sub).active(on(key)).build();
            w.connect_active_notify(move |w| set_pref(key, if w.is_active() { "1" } else { "0" }));
            g.add(&w);
        }
    }

    let g = group(&pg, "Icons", "");
    let icons = get("icon-theme");
    let r = info_row(t("Icon theme", "Icon-Design"), &icons);
    r.add_suffix(&samples(&icons, &data_dirs("icons"), ui.win.scale_factor()));
    let u = ui.clone();
    r.add_suffix(&text_btn(t("Choose…", "Auswählen …"), false, move || icon_dialog(&u, &icons)));
    g.add(&r);

    let g = group(&pg, t("Programs", "Programme"), t("Noctalia can change these by itself when you switch its theme.", "Noctalia kann beides selbst umstellen, wenn du dort das Design wechselst."));
    let schemes = ["default", "prefer-dark", "prefer-light"];
    let w = combo(t("Color scheme", "Farbschema"), "", &[t("Default", "Standard"), t("Dark", "Dunkel"), t("Light", "Hell")], schemes.iter().position(|s| *s == get("color-scheme")).unwrap_or(0));
    let u = ui.clone();
    w.connect_selected_notify(move |w| {
        let s = schemes[w.selected() as usize % 3];
        let mut c = Change::new();
        c.scheme(s);
        done(&u, t("Color scheme changed", "Farbschema geändert"), c);
    });
    g.add(&w);
    let now = get("gtk-theme");
    let mut names = themes(&data_dirs("themes"), |p| p.join("gtk-3.0").is_dir());
    for n in ["Adwaita", &now] {
        if !n.is_empty() && !names.iter().any(|x| x == n) {
            names.insert(0, n.into());
        }
    }
    let w = combo(t("GTK 3 theme", "GTK-3-Design"), t("Only for older programs", "Nur für ältere Programme"), &names.iter().map(String::as_str).collect::<Vec<_>>(), names.iter().position(|n| *n == now).unwrap_or(0));
    let u = ui.clone();
    w.connect_selected_notify(move |w| {
        let Some(n) = names.get(w.selected() as usize) else { return };
        let mut c = Change::new();
        c.gtk("gtk-theme", "gtk-theme-name", n);
        done(&u, &format!("GTK 3: {n}"), c);
    });
    g.add(&w);

    // niri und die Programme haben je einen eigenen Mauszeiger.
    let (theme, size) = { let s = ui.store.borrow(); (s.text("cursor/xcursor-theme"), s.text("cursor/xcursor-size")) };
    let size = if size.is_empty() { "24".to_string() } else { size };
    if !theme.is_empty() && (theme != get("cursor-theme") || size != get("cursor-size")) && tools::cursor_themes().contains(&theme) {
        let r = info_row(t("Cursor differs", "Mauszeiger ist verschieden"), &format!("niri: {theme} {size}, {}: {} {}", t("programs", "Programme"), get("cursor-theme"), get("cursor-size")));
        let u = ui.clone();
        r.add_suffix(&text_btn(t("Use niri's", "Den von niri nehmen"), true, move || {
            let mut c = Change::new();
            c.gtk("cursor-theme", "gtk-cursor-theme-name", &theme);
            c.gtk("cursor-size", "gtk-cursor-theme-size", &size);
            done(&u, &format!("{}: {theme}", t("Cursor", "Mauszeiger")), c);
        }));
        g.add(&r);
    }
    pg.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn files_keep_the_rest() {
        assert_eq!(ini_set("", "a", "1"), "[Settings]\na=1\n");
        assert_eq!(ini_set("[Settings]\nb=2\na = 0\n\n[X]\na=9\n", "a", "1"), "[Settings]\nb=2\na=1\n\n[X]\na=9\n");
        assert_eq!(ini_set("[Settings]\nb=2\n\n[X]\na=9\n", "a", "1"), "[Settings]\nb=2\na=1\n\n[X]\na=9\n");
        assert_eq!(rc_set("# x\ngtk-font-name=\"A 1\"\n", "gtk-font-name", "B 2"), "# x\ngtk-font-name=\"B 2\"\n");
        assert_eq!(ghostty_set("theme = x\nfont-family = A\nfont-family = B\n", "C"), "theme = x\nfont-family = C\nfont-family = B\n");
        assert_eq!(ghostty_set("# font-family = A\n", "C"), "# font-family = A\nfont-family = C\n");
        assert_eq!(foot_set("[main]\nfont=A:size=12, Emoji\n[colors]\nfont=z\n", "C"), "[main]\nfont=C:size=12, Emoji\n[colors]\nfont=z\n");
        assert_eq!(foot_set("[colors]\nx=1\n", "C"), "font=C:size=10\n[colors]\nx=1\n");
    }
    #[test]
    fn fontconfig_round_trip() {
        let mut v = Values::from([("ui".to_string(), "A & B's".to_string())]);
        assert_eq!(read_fontconfig(&fontconfig(&v)), v);
        v.insert("mono".into(), "Iosevka Nerd Font".into());
        assert_eq!(read_fontconfig(&fontconfig(&v)), v);
        assert!(read_fontconfig("").is_empty());
    }
    #[test]
    fn import_takes_only_known_values() {
        let v = read(r#"{"font-name":"A 10","icon-theme":"x\ny","cursor-size":"24; rm","color-scheme":"rot","fremd":"1","terminal":"B"}"#).unwrap();
        assert_eq!(v, Values::from([("font-name".into(), "A 10".into()), ("terminal".into(), "B".into())]));
        assert!(read("kein json").is_err() && read("[]").is_err());
        assert_eq!(family("Iosevka Nerd Font 10").as_deref(), Some("Iosevka Nerd Font"));
        assert_eq!(missing(&Values::from([("monospace-font-name".into(), "Gibts Nicht 10".into()), ("icon-theme".into(), "gibtsnicht".into())])), ["Gibts Nicht", "gibtsnicht"]);
    }
    #[test]
    fn values() {
        assert_eq!((unquote("'Iosevka 10'"), unquote("24"), unquote("uint32 5")), ("Iosevka 10".into(), "24".into(), "5".into()));
    }
}

//! Alle Config-Dateien samt Änderungen. Bildet nach, wie niri Dateien zusammenführt:
//!  * `output`: der ERSTE passende Block gilt, spätere Blöcke werden ignoriert.
//!  * Touchpad, Maus, xkb, Struts, einzelne Animationen ...: werden als Ganzes ersetzt ("atomar").
//!  * alles andere: wird einzeln zusammengeführt, die letzte Angabe gewinnt.
use crate::i18n::t;
use crate::kdl::{self, Node, Value};
use regex::Regex;
use serde_json::json;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const MANAGED: &str = "niri-settings.kdl";
const HEADER: &str = "// Managed by niri-settings. Settings in this file override earlier files.\n\
                      // config.kdl must include this file LAST.\n";

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}
fn xdg(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var).filter(|v| !v.is_empty()).map_or_else(|| home().join(default), PathBuf::from)
}
pub fn config_home() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
}
pub fn tilde(p: &Path) -> String {
    match p.strip_prefix(home()) {
        Ok(r) if !home().as_os_str().is_empty() => format!("~/{}", r.display()),
        _ => p.display().to_string(),
    }
}
pub fn real(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

// ---- eigene Einstellungen der App ----
fn prefs_path() -> PathBuf {
    config_home().join("niri-settings/prefs.json")
}
pub fn pref(key: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(prefs_path()).ok()?).ok()?;
    v.get(key)?.as_str().map(str::to_string)
}
pub fn set_pref(key: &str, value: &str) {
    let p = prefs_path();
    let mut v: serde_json::Value =
        fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str(&s).ok()).filter(serde_json::Value::is_object).unwrap_or(json!({}));
    v[key] = json!(value);
    let _ = fs::create_dir_all(p.parent().unwrap());
    let _ = fs::write(p, v.to_string());
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutputId {
    pub connector: String,
    pub make: String,
    pub model: String,
    pub serial: Option<String>,
}
impl OutputId {
    pub fn full(&self) -> String {
        format!("{} {} {}", self.make, self.model, self.serial.as_deref().unwrap_or("Unknown"))
    }
    /// Gleiche Regel wie niri: Anschlussname oder "Hersteller Modell Seriennummer".
    pub fn matches(&self, name: &str) -> bool {
        if name.eq_ignore_ascii_case(&self.connector) {
            return true;
        }
        let unknown = |s: &str| s.is_empty() || s == "Unknown";
        !(unknown(&self.make) && unknown(&self.model) && self.serial.is_none()) && name.eq_ignore_ascii_case(&self.full())
    }
}

#[derive(Clone)]
pub struct Doc {
    pub path: PathBuf,
    pub text: String,
    pub last_good: String,
    pub existed: bool,
    pub snap: Option<(String, bool)>,
    pub nodes: Vec<Node>,
    pub error: Option<String>,
}
impl Doc {
    fn new(path: PathBuf, text: String, existed: bool) -> Self {
        let mut d = Doc { path, last_good: text.clone(), text, existed, snap: None, nodes: vec![], error: None };
        d.reparse();
        d
    }
    fn reparse(&mut self) {
        (self.nodes, self.error) = match kdl::parse(&self.text) {
            Ok(n) => (n, None),
            Err(e) => (vec![], Some(e)),
        };
    }
    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
}

#[derive(Debug, Clone)]
pub struct Loc {
    pub doc: usize,
    pub node: Node,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Include {
    NotNeeded,
    Ok,
    Missing,
    NotLast,
}

pub struct Change {
    pub page: &'static str,
    pub desc: String,
}

type Edit = (usize, usize, String);

pub struct Store {
    pub root: PathBuf,
    pub managed_mode: bool,
    pub managed: usize,
    pub docs: Vec<Doc>,
    pub changes: Vec<Change>,
    recent: Vec<String>,
    baseline_ok: bool,
    /// Config lässt sich in einer Kopie prüfen, bevor sie geschrieben wird.
    dry_check: bool,
    journal: PathBuf,
    pub niri: Option<PathBuf>,
}

const ANIMS: &[&str] = &[
    "workspace-switch", "window-open", "window-close", "horizontal-view-movement", "window-movement", "window-resize",
    "config-notification-open-close", "exit-confirmation-open-close", "screenshot-ui-open", "overview-open-close",
    "recent-windows-close",
];

/// Anzahl der Pfadteile, die zusammen einen nur im Ganzen ersetzbaren Abschnitt bilden.
fn atomic(p: &[&str]) -> Option<usize> {
    match p {
        ["input", "touchpad" | "mouse" | "trackpoint" | "trackball" | "tablet" | "touch", ..] => Some(2),
        ["input", "keyboard", "xkb", ..] => Some(3),
        ["layout", "struts" | "preset-column-widths" | "preset-window-heights" | "default-column-width", ..] => Some(2),
        ["gestures", "hot-corners", ..] => Some(2),
        ["switch-events", _, ..] => Some(2),
        ["animations", a, ..] if ANIMS.contains(a) => Some(2),
        _ => None,
    }
}
/// Schalter, die niri nicht mit `false` zurücknehmen kann.
fn no_false(p: &[&str]) -> bool {
    matches!(p, ["input", "focus-follows-mouse" | "warp-mouse-to-focus"] | ["cursor", "hide-after-inactive-ms"])
}
fn split(path: &str) -> Vec<&str> {
    path.split('/').collect()
}
fn section_file(name: &str) -> &'static str {
    match name {
        "layout" => "layout.kdl",
        "animations" => "animation.kdl",
        "input" => "input.kdl",
        "output" => "display.kdl",
        "binds" => "keybinds.kdl",
        "window-rule" | "layer-rule" => "rules.kdl",
        "spawn-at-startup" | "spawn-sh-at-startup" => "autostart.kdl",
        _ => "misc.kdl",
    }
}
fn is_off(n: &Node) -> bool {
    n.arg0() == Some(&Value::Bool(false))
}
fn line_start(s: &str, i: usize) -> usize {
    s[..i].rfind('\n').map_or(0, |p| p + 1)
}
fn indent_at(s: &str, i: usize) -> &str {
    let l = &s[line_start(s, i)..];
    &l[..l.len() - l.trim_start_matches([' ', '\t']).len()]
}
pub fn head(name: &str, args: &[Value], props: &[(&str, Value)]) -> String {
    let plain = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || "_+-".contains(c)) && !name.starts_with(|c: char| c.is_ascii_digit());
    let mut s = if plain { name.to_string() } else { kdl::quote(name) };
    for a in args {
        s += &format!(" {}", a.token());
    }
    for (k, v) in props {
        s += &format!(" {k}={}", v.token());
    }
    s
}
/// Rumpf-Text in Zeilen zerlegen und gemeinsame Einrückung entfernen.
fn dedent(body: &str) -> Vec<String> {
    let lines: Vec<&str> = body.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    // Die erste Zeile kann direkt hinter `{` stehen und zählt dann nicht mit.
    let pad = lines.iter().map(|l| l.len() - l.trim_start_matches([' ', '\t']).len()).min().unwrap_or(0);
    lines.iter().map(|l| l[pad..].to_string()).collect()
}

impl Store {
    pub fn open(root: PathBuf) -> Self {
        let managed_mode = pref("mode").as_deref() != Some("inplace");
        let cache = xdg("XDG_CACHE_HOME", ".cache");
        Self::with(root, managed_mode, cache.join("niri-settings/pending.json"))
    }
    pub fn with(root: PathBuf, managed_mode: bool, journal: PathBuf) -> Self {
        let mut s = Store {
            root, managed_mode, managed: 0, docs: vec![], changes: vec![], recent: vec![], baseline_ok: true,
            dry_check: false, journal, niri: find_program("niri"),
        };
        s.load();
        s
    }

    // ---- laden ----
    pub fn managed_path(&self) -> PathBuf {
        let cfg = self.root.join("cfg");
        if cfg.is_dir() { cfg.join(MANAGED) } else { self.root.join(MANAGED) }
    }
    pub fn load(&mut self) {
        let mut paths = vec![];
        let main = self.root.join("config.kdl");
        if main.is_file() {
            paths.push(main);
        }
        let mut found = vec![];
        collect_kdl(&self.root, 0, &mut found);
        found.sort();
        for p in found {
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
        self.docs = paths
            .into_iter()
            .map(|p| match fs::read_to_string(&p) {
                Ok(text) => Doc::new(p, text, true),
                Err(e) => {
                    let mut d = Doc::new(p, String::new(), true);
                    d.error = Some(e.to_string());
                    d
                }
            })
            .collect();
        let mp = self.managed_path();
        self.managed = self.docs.iter().position(|d| real(&d.path) == real(&mp)).unwrap_or_else(|| {
            self.docs.push(Doc::new(mp, String::new(), false));
            self.docs.len() - 1
        });
        self.changes.clear();
        self.recent.clear();
        self.baseline_ok = self.validate().is_ok();
        self.dry_check = self.baseline_ok && self.validate_copy().is_ok();
    }
    /// Von anderen Programmen (z. B. Noctalia) geänderte Dateien übernehmen. true = etwas war neu.
    pub fn refresh_external(&mut self) -> bool {
        if self.dirty() {
            // Unberührte Dateien nachziehen, bearbeitete nicht anfassen.
            let mut any = false;
            for d in self.docs.iter_mut().filter(|d| d.snap.is_none() && d.existed) {
                if let Ok(text) = fs::read_to_string(&d.path) {
                    if text != d.text {
                        d.text = text.clone();
                        d.last_good = text;
                        d.reparse();
                        any = true;
                    }
                }
            }
            return any;
        }
        let mut found = vec![];
        collect_kdl(&self.root, 0, &mut found);
        let known = self.docs.iter().filter(|d| d.existed).count();
        let same = found.len() == known
            && self.docs.iter().filter(|d| d.existed && d.error.is_none()).all(|d| fs::read_to_string(&d.path).is_ok_and(|x| x == d.text));
        if !same {
            self.load();
        }
        !same
    }

    // ---- lesen ----
    fn main_doc(&self) -> Option<usize> {
        let p = self.root.join("config.kdl");
        self.docs.iter().position(|d| d.path == p && d.existed)
    }
    fn resolve_include(&self, from: usize, n: &Node) -> PathBuf {
        let p = n.arg_text();
        match p.strip_prefix("~/") {
            Some(r) => home().join(r),
            None => self.docs[from].path.parent().unwrap().join(p),
        }
    }
    /// Oberste Knoten in der Reihenfolge, in der niri sie anwendet, plus die Reihenfolge der Includes.
    fn walk(&self) -> (Vec<Loc>, Vec<PathBuf>) {
        fn go(s: &Store, d: usize, stack: &mut Vec<usize>, out: &mut Vec<Loc>, inc: &mut Vec<PathBuf>) {
            if stack.contains(&d) || stack.len() > 9 {
                return;
            }
            stack.push(d);
            for n in s.docs[d].nodes.iter().filter(|n| !n.disabled) {
                if n.name == "include" {
                    let p = real(&s.resolve_include(d, n));
                    inc.push(p.clone());
                    if let Some(sub) = s.docs.iter().position(|x| real(&x.path) == p) {
                        go(s, sub, stack, out, inc);
                    }
                } else {
                    out.push(Loc { doc: d, node: n.clone() });
                }
            }
            stack.pop();
        }
        let (mut out, mut inc) = (vec![], vec![]);
        match self.main_doc() {
            Some(m) => {
                go(self, m, &mut vec![], &mut out, &mut inc);
                let mp = real(&self.docs[self.managed].path);
                // Noch nicht eingebunden: trotzdem anzeigen, was dort steht.
                if self.managed_mode && !inc.contains(&mp) {
                    go(self, self.managed, &mut vec![], &mut out, &mut vec![]);
                }
            }
            None => {
                for d in 0..self.docs.len() {
                    go(self, d, &mut vec![], &mut out, &mut inc);
                }
            }
        }
        (out, inc)
    }
    pub fn tops(&self, names: &[&str]) -> Vec<Loc> {
        self.walk().0.into_iter().filter(|l| names.contains(&l.node.name.as_str())).collect()
    }
    /// Dateien, die in keinem include vorkommen und deshalb nichts bewirken.
    pub fn unused_files(&self) -> Vec<String> {
        let Some(m) = self.main_doc() else { return vec![] };
        let inc: HashSet<PathBuf> = self.walk().1.into_iter().collect();
        (0..self.docs.len())
            .filter(|&i| i != m && self.docs[i].existed && !inc.contains(&real(&self.docs[i].path)))
            .filter(|&i| !(self.managed_mode && i == self.managed))
            .map(|i| self.docs[i].name())
            .collect()
    }
    fn descend<'a>(n: &'a Node, rest: &[&str]) -> Option<&'a Node> {
        match rest {
            [] => Some(n),
            [h, tail @ ..] => {
                let kids: Vec<&Node> = n.kids().filter(|c| c.name == *h).collect();
                kids.into_iter().rev().find_map(|c| Self::descend(c, tail))
            }
        }
    }
    fn find_all(&self, path: &str) -> Vec<Loc> {
        let p = split(path);
        let tops: Vec<Loc> = self.tops(&p[..1]);
        if let Some(k) = atomic(&p) {
            // Nur der zuletzt angegebene Abschnitt zählt.
            return tops
                .iter()
                .rev()
                .find_map(|l| Self::descend(&l.node, &p[1..k]).map(|n| (l.doc, n)))
                .and_then(|(doc, n)| Self::descend(n, &p[k..]).map(|n| Loc { doc, node: n.clone() }))
                .into_iter()
                .collect();
        }
        tops.iter().rev().filter_map(|l| Self::descend(&l.node, &p[1..]).map(|n| Loc { doc: l.doc, node: n.clone() })).collect()
    }
    pub fn find(&self, path: &str) -> Option<Loc> {
        self.find_all(path).into_iter().next()
    }
    fn find_in(&self, doc: usize, path: &str) -> Option<Node> {
        let p = split(path);
        self.docs[doc].nodes.iter().rev().filter(|n| !n.disabled && n.name == p[0]).find_map(|n| Self::descend(n, &p[1..])).cloned()
    }
    pub fn get(&self, path: &str) -> Option<Value> {
        self.find(path)?.node.arg0().cloned()
    }
    pub fn num(&self, path: &str, default: f64) -> f64 {
        self.get(path).and_then(|v| v.num()).unwrap_or(default)
    }
    pub fn text(&self, path: &str) -> String {
        self.get(path).filter(|v| *v != Value::Null).map(|v| v.text()).unwrap_or_default()
    }
    pub fn flag(&self, path: &str) -> bool {
        self.find(path).is_some_and(|l| !is_off(&l.node))
    }
    /// Abschnitte mit `on`/`off` (focus-ring, border, animations ...)
    pub fn section_on(&self, path: &str, default: bool) -> bool {
        for l in self.find_all(path) {
            if let Some(c) = l.node.kids().filter(|c| c.name == "on" || c.name == "off").last() {
                return c.name == "on";
            }
            // Sonderfall von niri: ein leeres `border {}` in der Hauptdatei schaltet den Rand ein.
            if path == "layout/border" && Some(l.doc) == self.main_doc() {
                return true;
            }
        }
        default
    }
    pub fn modifiable(&self, doc: usize) -> bool {
        let d = &self.docs[doc];
        d.error.is_none() && !real(&d.path).starts_with("/nix/store")
    }
    pub fn foreign(&self, doc: usize) -> bool {
        self.managed_mode && doc != self.managed
    }
    pub fn body_text(&self, l: &Loc) -> String {
        if l.node.children.is_none() {
            return String::new();
        }
        dedent(&self.docs[l.doc].text[l.node.body.0 + 1..l.node.body.1]).join("\n")
    }
    pub fn dirty(&self) -> bool {
        !self.changes.is_empty() || self.docs.iter().any(|d| d.snap.is_some())
    }

    // ---- Text ändern ----
    fn edit(&mut self, doc: usize, mut edits: Vec<Edit>, page: &'static str, desc: &str) {
        if self.docs[doc].snap.is_none() {
            let d = &mut self.docs[doc];
            d.snap = Some((d.text.clone(), d.existed));
            self.write_journal();
        }
        let d = &mut self.docs[doc];
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        for (a, b, new) in edits {
            d.text.replace_range(a..b, &new);
        }
        d.reparse();
        if !desc.is_empty() {
            if !self.changes.iter().any(|c| c.page == page && c.desc == desc) {
                self.changes.push(Change { page, desc: desc.into() });
                self.recent.push(desc.into());
            }
        }
    }
    fn default_doc(&mut self, name: &str) -> usize {
        if self.managed_mode {
            return self.managed;
        }
        let inc = self.walk().1;
        let want = section_file(name);
        let ok = |s: &Self, i: usize| s.modifiable(i) && s.docs[i].existed;
        if let Some(i) = (0..self.docs.len()).find(|&i| ok(self, i) && self.docs[i].name() == want && inc.contains(&real(&self.docs[i].path))) {
            return i;
        }
        if let Some(i) = self.main_doc().filter(|&i| ok(self, i)) {
            return i;
        }
        let p = self.root.join("config.kdl");
        if let Some(i) = self.docs.iter().position(|d| d.path == p) {
            return i;
        }
        self.docs.push(Doc::new(p, String::new(), false));
        self.docs.len() - 1
    }
    fn target(&mut self, path: &str) -> usize {
        if self.managed_mode {
            return self.managed;
        }
        let p = split(path);
        for k in (1..=p.len()).rev() {
            if let Some(l) = self.find(&p[..k].join("/")).filter(|l| self.modifiable(l.doc)) {
                return l.doc;
            }
        }
        self.default_doc(p[0])
    }
    fn insert_edit(&self, doc: usize, parent: &Node, lines: &[String]) -> Edit {
        let s = &self.docs[doc].text;
        let pind = indent_at(s, parent.start).to_string();
        let cind = format!("{pind}    ");
        let join = |ind: &str| lines.iter().map(|l| format!("{ind}{l}\n")).collect::<String>();
        if parent.children.is_none() {
            let a = parent.tail();
            return (a, a, format!(" {{\n{}{pind}}}", join(&cind)));
        }
        let b = parent.body.1;
        let ls = line_start(s, b);
        if s[ls..b].trim().is_empty() {
            return (ls, ls, join(&format!("{}    ", &s[ls..b])));
        }
        (b, b, format!("\n{}{pind}", join(&cind)))
    }
    fn append_edit(&self, doc: usize, lines: &[String]) -> Edit {
        let s = &self.docs[doc].text;
        let n = s.len();
        let sep = if s.trim().is_empty() { "" } else if s.ends_with('\n') { "\n" } else { "\n\n" };
        (n, n, format!("{sep}{}\n", lines.join("\n")))
    }
    /// Zeilen unterhalb von `parent` einfügen, fehlende Abschnitte werden angelegt.
    fn insert_under(&mut self, doc: usize, parent: &[&str], lines: Vec<String>, page: &'static str, desc: &str) {
        if doc == self.managed && self.docs[doc].text.is_empty() {
            self.docs[doc].snap.get_or_insert((String::new(), false));
            self.docs[doc].text = HEADER.into();
            self.docs[doc].reparse();
        }
        let mut lines = lines;
        for k in (0..=parent.len()).rev() {
            if k == 0 {
                let e = self.append_edit(doc, &lines);
                return self.edit(doc, vec![e], page, desc);
            }
            if let Some(n) = self.find_in(doc, &parent[..k].join("/")) {
                let e = self.insert_edit(doc, &n, &lines);
                return self.edit(doc, vec![e], page, desc);
            }
            let mut w = vec![format!("{} {{", parent[k - 1])];
            w.extend(lines.iter().map(|l| format!("    {l}")));
            w.push("}".into());
            lines = w;
        }
    }
    /// Text des Knotens ohne seine Einrückung (Kommentare bleiben erhalten).
    fn node_lines(&self, l: &Loc) -> Vec<String> {
        let s = &self.docs[l.doc].text;
        let ind = indent_at(s, l.node.start);
        s[l.node.start..l.node.end]
            .lines()
            .enumerate()
            .map(|(i, x)| if i == 0 { x } else { x.strip_prefix(ind).unwrap_or(x) }.to_string())
            .collect()
    }
    /// Atomaren Abschnitt erst vollständig übernehmen, sonst gingen die übrigen Werte darin verloren.
    fn seed(&mut self, path: &str, page: &'static str) {
        let p = split(path);
        let Some(k) = atomic(&p).filter(|_| self.managed_mode) else { return };
        let a = p[..k].join("/");
        if self.find_in(self.managed, &a).is_some() {
            return;
        }
        if let Some(l) = self.find(&a) {
            let lines = self.node_lines(&l);
            self.insert_under(self.managed, &p[..k - 1], lines, page, "");
        }
    }
    /// Wert und/oder Eigenschaften setzen.
    pub fn put(&mut self, path: &str, args: &[Value], props: &[(&str, Value)], page: &'static str, desc: &str) {
        self.seed(path, page);
        let doc = self.target(path);
        let p = split(path);
        match self.find_in(doc, path) {
            Some(n) => {
                let e = head_edits(&n, args, props);
                self.edit(doc, e, page, desc);
            }
            None => {
                let line = head(p[p.len() - 1], args, props);
                self.insert_under(doc, &p[..p.len() - 1], vec![line], page, desc);
            }
        }
    }
    pub fn set(&mut self, path: &str, v: impl Into<Value>, page: &'static str, desc: &str) {
        self.put(path, &[v.into()], &[], page, desc);
    }
    /// Ganzen Rumpf eines Abschnitts ersetzen, z. B. preset-column-widths.
    pub fn set_block(&mut self, path: &str, lines: Vec<String>, page: &'static str, desc: &str) {
        let doc = self.target(path);
        let p = split(path);
        if let Some(n) = self.find_in(doc, path) {
            self.delete(doc, &n, page, "");
        }
        let mut w = vec![format!("{} {{", p[p.len() - 1])];
        w.extend(lines.into_iter().map(|l| format!("    {l}")));
        w.push("}".into());
        self.insert_under(doc, &p[..p.len() - 1], w, page, desc);
    }
    pub fn delete(&mut self, doc: usize, n: &Node, page: &'static str, desc: &str) {
        let s = &self.docs[doc].text;
        let (mut a, mut b) = (n.start, n.end);
        // Ein `;` nach dem Knoten gehört dazu, sonst bliebe ein leerer Befehl übrig.
        let rest = &s[b..];
        let trimmed = rest.trim_start_matches([' ', '\t']);
        if trimmed.starts_with(';') {
            b += rest.len() - trimmed.len() + 1;
        }
        let ls = line_start(s, a);
        let le = s[b..].find('\n').map_or(s.len(), |p| b + p);
        if s[ls..a].trim().is_empty() && s[b..le].trim().is_empty() {
            (a, b) = (ls, (le + 1).min(s.len()));
        }
        self.edit(doc, vec![(a, b, String::new())], page, desc);
        if doc == self.managed {
            self.prune();
        }
    }
    /// Leere Abschnitte in der eigenen Datei entfernen. Leere atomare Abschnitte haben eine Bedeutung und bleiben.
    fn prune(&mut self) {
        fn empty(nodes: &[Node], path: &mut Vec<String>) -> Option<Node> {
            for n in nodes.iter().filter(|n| !n.disabled) {
                let Some(kids) = &n.children else { continue };
                path.push(n.name.clone());
                let r = empty(kids, path);
                let p: Vec<&str> = path.iter().map(String::as_str).collect();
                let keep = atomic(&p).is_some();
                path.pop();
                if r.is_some() {
                    return r;
                }
                if kids.is_empty() && n.args.is_empty() && n.props.is_empty() && !keep {
                    return Some(n.clone());
                }
            }
            None
        }
        while let Some(n) = empty(&self.docs[self.managed].nodes, &mut vec![]) {
            let s = &self.docs[self.managed].text;
            // Nicht löschen, wenn nur noch Kommentare darin stehen.
            if s[n.body.0 + 1..n.body.1].trim() != "" {
                break;
            }
            let ls = line_start(s, n.start);
            let le = s[n.end..].find('\n').map_or(s.len(), |p| n.end + p + 1);
            let (a, b) = if s[ls..n.start].trim().is_empty() && s[n.end..le].trim().is_empty() { (ls, le) } else { (n.start, n.end) };
            self.edit(self.managed, vec![(a, b, String::new())], "", "");
        }
        while let Some(p) = self.docs[self.managed].text.find("\n\n\n") {
            self.edit(self.managed, vec![(p, p + 1, String::new())], "", "");
        }
    }
    /// Einstellung überall entfernen, wo sie wirkt. Gibt Dateien zurück, die nicht geändert werden konnten.
    pub fn remove(&mut self, path: &str, page: &'static str, desc: &str) -> Vec<String> {
        if atomic(&split(path)).is_some_and(|k| k < split(path).len()) {
            self.seed(path, page);
            let doc = self.target(path);
            if let Some(n) = self.find_in(doc, path) {
                self.delete(doc, &n, page, desc);
            }
            return vec![];
        }
        for _ in 0..50 {
            let Some(l) = self.find_all(path).into_iter().find(|l| self.modifiable(l.doc)) else { break };
            self.delete(l.doc, &l.node, page, desc);
        }
        self.find_all(path).iter().map(|l| self.docs[l.doc].name()).collect()
    }
    pub fn set_flag(&mut self, path: &str, on: bool, page: &'static str, desc: &str) -> Vec<String> {
        if self.flag(path) == on {
            return vec![];
        }
        let p = split(path);
        if atomic(&p).is_some() || no_false(&p) {
            if on {
                self.put(path, &[], &[], page, desc);
                return vec![];
            }
            return self.remove(path, page, desc);
        }
        let doc = self.target(path);
        if let Some(n) = self.find_in(doc, path) {
            self.delete(doc, &n, page, desc);
        }
        if self.flag(path) != on {
            let args: &[Value] = if on { &[] } else { &[Value::Bool(false)] };
            self.put(path, args, &[], page, desc);
        }
        vec![]
    }
    pub fn set_section(&mut self, path: &str, on: bool, page: &'static str, desc: &str) {
        let doc = self.target(path);
        let (want, other) = if on { ("on", "off") } else { ("off", "on") };
        while let Some(n) = self.find_in(doc, &format!("{path}/{other}")) {
            self.delete(doc, &n, page, desc);
        }
        if self.find_in(doc, &format!("{path}/{want}")).is_none() {
            let mut p = split(path);
            p.retain(|x| !x.is_empty());
            self.insert_under(doc, &p, vec![want.into()], page, desc);
        }
    }

    // ---- Listen: Regeln, Tastenkürzel, Autostart ----
    /// Knoten anhand seiner Position wiederfinden.
    pub fn at(&self, doc: usize, start: usize) -> Option<Loc> {
        fn go(nodes: &[Node], start: usize) -> Option<&Node> {
            nodes.iter().find_map(|n| if n.start == start { Some(n) } else { go(n.children.as_deref().unwrap_or(&[]), start) })
        }
        go(&self.docs.get(doc)?.nodes, start).map(|n| Loc { doc, node: n.clone() })
    }
    pub fn add_top(&mut self, name: &str, args: &[Value], body: Option<&str>, page: &'static str, desc: &str) {
        let mut lines = vec![head(name, args, &[])];
        if let Some(b) = body {
            lines[0] += " {";
            lines.extend(dedent(b).into_iter().map(|l| format!("    {l}")));
            lines.push("}".into());
        }
        let doc = self.default_doc(name);
        let last = self.docs[doc].nodes.iter().filter(|n| !n.disabled && n.name == name).last().map(|n| n.end);
        match last {
            Some(end) => {
                // Nach einem Kommentar in derselben Zeile einfügen.
                let s = &self.docs[doc].text;
                let le = s[end..].find('\n').map_or(s.len(), |p| end + p);
                let gap = if body.is_some() { "\n\n" } else { "\n" };
                self.edit(doc, vec![(le, le, format!("{gap}{}", lines.join("\n")))], page, desc);
            }
            None => self.insert_under(doc, &[], lines, page, desc),
        }
    }
    pub fn add_child(&mut self, section: &str, line: &str, page: &'static str, desc: &str) {
        let doc = self.default_doc(section);
        self.insert_under(doc, &[section], vec![line.into()], page, desc);
    }
    pub fn set_args(&mut self, l: &Loc, args: &[Value], page: &'static str, desc: &str) {
        self.edit(l.doc, head_edits(&l.node, args, &[]), page, desc);
    }
    pub fn set_prop(&mut self, l: &Loc, key: &str, v: Value, page: &'static str, desc: &str) {
        self.edit(l.doc, head_edits(&l.node, &[], &[(key, v)]), page, desc);
    }
    /// Ganze Dateien ersetzen (frühere Version). Wirkt nach flush() und lässt sich verwerfen.
    pub fn replace_files(&mut self, files: &std::collections::BTreeMap<PathBuf, String>, page: &'static str, desc: &str) {
        for (p, text) in files {
            let i = self.docs.iter().position(|d| d.path == *p).unwrap_or_else(|| {
                self.docs.push(Doc::new(p.clone(), String::new(), false));
                self.docs.len() - 1
            });
            if self.docs[i].text != *text {
                let all = 0..self.docs[i].text.len();
                self.edit(i, vec![(all.start, all.end, text.clone())], page, desc);
            }
        }
    }
    pub fn set_body(&mut self, l: &Loc, text: &str, page: &'static str, desc: &str) {
        let s = &self.docs[l.doc].text;
        let ind = indent_at(s, l.node.start).to_string();
        let mut new = String::from("{\n");
        for x in dedent(text) {
            new += &format!("{ind}    {x}\n");
        }
        new += &format!("{ind}}}");
        let e = match l.node.children {
            None => (l.node.tail(), l.node.tail(), format!(" {new}")),
            Some(_) => (l.node.body.0, l.node.body.1 + 1, new),
        };
        self.edit(l.doc, vec![e], page, desc);
    }
    /// Taste und Aktion ändern, Eigenschaften wie allow-when-locked bleiben stehen.
    pub fn rewrite_bind(&mut self, l: &Loc, key: &str, action: &str, page: &'static str, desc: &str) {
        let a = action.trim().trim_end_matches(';');
        let mut e = vec![(l.node.name_start, l.node.name_end, head(key, &[], &[]))];
        match l.node.children {
            Some(_) => e.push((l.node.body.0 + 1, l.node.body.1, format!(" {a}; "))),
            None => e.push((l.node.tail(), l.node.tail(), format!(" {{ {a}; }}"))),
        }
        self.edit(l.doc, e, page, desc);
    }

    // ---- Bildschirme ----
    /// Der Block, den niri wirklich benutzt (der erste passende).
    pub fn output(&self, id: &OutputId) -> Option<Loc> {
        self.tops(&["output"]).into_iter().find(|l| id.matches(&l.node.arg_text()))
    }
    /// Weitere Blöcke für denselben Bildschirm: niri ignoriert sie.
    pub fn ignored_outputs(&self, id: &OutputId) -> Vec<Loc> {
        self.tops(&["output"]).into_iter().filter(|l| id.matches(&l.node.arg_text())).skip(1).collect()
    }
    fn ensure_output(&mut self, id: &OutputId, page: &'static str, desc: &str) -> Result<Loc, String> {
        if self.output(id).is_none() {
            self.add_top("output", &[id.connector.as_str().into()], Some(""), page, desc);
        }
        let l = self.output(id).ok_or("output")?;
        if !self.modifiable(l.doc) {
            return Err(format!("{}: {}", self.docs[l.doc].name(), t("read-only", "nicht änderbar")));
        }
        Ok(l)
    }
    pub fn out_put(&mut self, id: &OutputId, name: &str, args: &[Value], props: &[(&str, Value)], page: &'static str, desc: &str) -> Result<(), String> {
        let l = self.ensure_output(id, page, desc)?;
        let line = head(name, args, props);
        let e = match l.node.child(name) {
            // Kopf komplett ersetzen: custom=true oder on-demand=true dürfen nicht übrig bleiben.
            Some(c) => (c.name_start, c.tail(), line),
            None => self.insert_edit(l.doc, &l.node, &[line]),
        };
        self.edit(l.doc, vec![e], page, desc);
        Ok(())
    }
    pub fn out_del(&mut self, id: &OutputId, name: &str, page: &'static str, desc: &str) -> Result<(), String> {
        while let Some(l) = self.output(id) {
            let Some(c) = l.node.child(name).cloned() else { break };
            if !self.modifiable(l.doc) {
                return Err(format!("{}: {}", self.docs[l.doc].name(), t("read-only", "nicht änderbar")));
            }
            self.delete(l.doc, &c, page, desc);
        }
        Ok(())
    }

    // ---- include-Zeile ----
    pub fn include_line(&self) -> String {
        let p = &self.docs[self.managed].path;
        format!("include {}", kdl::quote(&p.strip_prefix(&self.root).unwrap_or(p).to_string_lossy()))
    }
    pub fn include_status(&self) -> Include {
        if !self.managed_mode {
            return Include::NotNeeded;
        }
        let (tops, inc) = self.walk();
        let mp = real(&self.docs[self.managed].path);
        if self.main_doc().is_none() || !inc.contains(&mp) {
            return Include::Missing;
        }
        // Ist danach noch etwas, das unsere Werte überschreiben könnte?
        let last_ours = tops.iter().rposition(|l| l.doc == self.managed);
        let after = match last_ours {
            Some(i) => i + 1 < tops.len(),
            None => inc.last() != Some(&mp),
        };
        if after { Include::NotLast } else { Include::Ok }
    }
    /// Include anlegen oder ans Ende verschieben.
    pub fn add_include(&mut self) -> Result<(), String> {
        let main = match self.main_doc() {
            Some(m) => m,
            None => {
                self.docs.push(Doc::new(self.root.join("config.kdl"), String::new(), false));
                self.docs.len() - 1
            }
        };
        if !self.modifiable(main) {
            return Err(t("config.kdl cannot be changed", "config.kdl ist nicht änderbar").into());
        }
        if !self.docs[self.managed].path.exists() {
            write_text(&self.docs[self.managed].path, HEADER)?;
            let d = &mut self.docs[self.managed];
            (d.text, d.last_good, d.existed) = (HEADER.into(), HEADER.into(), true);
            d.reparse();
        }
        let mp = real(&self.docs[self.managed].path);
        while let Some(n) = self.docs[main].nodes.iter().find(|n| !n.disabled && n.name == "include" && real(&self.resolve_include(main, n)) == mp).cloned() {
            self.delete(main, &n, "import", "include niri-settings.kdl");
        }
        let e = self.append_edit(main, &[self.include_line()]);
        self.edit(main, vec![e], "import", "include niri-settings.kdl");
        Ok(())
    }

    // ---- vorhandene Regeln in die eigene Datei holen ----
    pub fn movable_rules(&self) -> Vec<Loc> {
        if !self.managed_mode {
            return vec![];
        }
        self.tops(&["window-rule", "layer-rule"]).into_iter().filter(|l| l.doc != self.managed && self.modifiable(l.doc)).collect()
    }
    pub fn move_rules(&mut self) -> usize {
        if self.include_status() != Include::Ok {
            return 0;
        }
        let items = self.movable_rules();
        let desc = t("move rules", "Regeln verschieben");
        let blocks: Vec<String> = items.iter().map(|l| self.node_lines(l).join("\n")).collect();
        if blocks.is_empty() {
            return 0;
        }
        // Vor die eigenen Regeln, denn frühere Dateien gelten zuerst.
        let first = self.docs[self.managed].nodes.iter().find(|n| !n.disabled && n.name.ends_with("-rule")).map(|n| n.start);
        match first {
            Some(a) => {
                let ls = line_start(&self.docs[self.managed].text, a);
                self.edit(self.managed, vec![(ls, ls, format!("{}\n\n", blocks.join("\n\n")))], "rules", desc);
            }
            None => self.insert_under(self.managed, &[], vec![blocks.join("\n\n")], "rules", desc),
        }
        while let Some(l) = self.movable_rules().into_iter().next() {
            self.delete(l.doc, &l.node, "rules", desc);
        }
        blocks.len()
    }

    // ---- prüfen und schreiben ----
    fn run_validate(&self, main: &Path) -> Result<(), String> {
        let Some(exe) = self.niri.as_ref().filter(|_| main.exists()) else { return Ok(()) };
        let Ok(o) = Command::new(exe).args(["validate", "-c"]).arg(main).output() else { return Ok(()) };
        if o.status.success() {
            return Ok(());
        }
        let raw = String::from_utf8_lossy(&o.stderr).into_owned();
        Err(Regex::new("\x1b\\[[0-9;]*[A-Za-z]").unwrap().replace_all(&raw, "").trim().to_string())
    }
    pub fn validate(&self) -> Result<(), String> {
        self.run_validate(&self.root.join("config.kdl"))
    }
    /// Aktuellen Stand in einer Kopie prüfen, ohne die echte Config anzufassen.
    fn validate_copy(&self) -> Result<(), String> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        if self.niri.is_none() {
            return Ok(());
        }
        let dir = std::env::temp_dir().join(format!("niri-settings-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let r = (|| {
            // create_dir schlägt fehl, wenn jemand den Ordner schon angelegt hat.
            fs::create_dir(&dir).map_err(|e| e.to_string())?;
            for d in self.docs.iter().filter(|d| d.existed || !d.text.is_empty()) {
                let p = dir.join(d.path.strip_prefix(&self.root).unwrap_or(&d.path));
                if !p.starts_with(&dir) {
                    continue;
                }
                fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
                fs::write(&p, &d.text).map_err(|e| e.to_string())?;
            }
            self.run_validate(&dir.join("config.kdl"))
        })();
        let _ = fs::remove_dir_all(&dir);
        r
    }
    fn revert_recent(&mut self) {
        for d in &mut self.docs {
            if d.text != d.last_good {
                d.text = d.last_good.clone();
                d.reparse();
            }
            if d.snap.as_ref().is_some_and(|s| s.0 == d.text && (s.1 || d.text.is_empty())) {
                d.snap = None;
            }
        }
        for r in std::mem::take(&mut self.recent) {
            self.changes.retain(|c| c.desc != r);
        }
        self.sync_journal();
    }
    /// Geänderte Dateien schreiben (niri lädt sie sofort neu). Bei Fehlern wird alles zurückgenommen.
    pub fn flush(&mut self) -> Result<(), String> {
        let bad: Vec<usize> = (0..self.docs.len()).filter(|&i| self.docs[i].text != self.docs[i].last_good).collect();
        if bad.is_empty() {
            return Ok(());
        }
        // Hat ein anderes Programm die Datei inzwischen geändert?
        if let Some(&i) = bad.iter().find(|&&i| self.docs[i].existed && fs::read_to_string(&self.docs[i].path).is_ok_and(|x| x != self.docs[i].last_good)) {
            let name = self.docs[i].name();
            self.revert_recent();
            return Err(format!("{name}: {}", t("was changed by another program, please reload", "wurde von einem anderen Programm geändert, bitte neu laden")));
        }
        if let Some(d) = bad.iter().map(|&i| &self.docs[i]).find(|d| d.error.is_some()) {
            let e = format!("{}: {}", d.name(), d.error.clone().unwrap());
            self.revert_recent();
            return Err(e);
        }
        if self.dry_check {
            if let Err(e) = self.validate_copy() {
                self.revert_recent();
                return Err(short_error(&e));
            }
        }
        let mut res = bad.iter().try_for_each(|&i| write_text(&self.docs[i].path, &self.docs[i].text));
        if res.is_ok() && self.baseline_ok && !self.dry_check {
            res = self.validate().map_err(|e| short_error(&e));
        }
        if let Err(e) = res {
            for &i in &bad {
                let d = &self.docs[i];
                if d.existed {
                    let _ = write_text(&d.path, &d.last_good);
                } else {
                    let _ = fs::remove_file(&d.path);
                }
            }
            self.revert_recent();
            return Err(e);
        }
        for i in bad {
            let d = &mut self.docs[i];
            d.last_good = d.text.clone();
            d.existed = true;
        }
        self.recent.clear();
        Ok(())
    }
    /// Stand merken bzw. wiederherstellen (für die Bildschirm-Rückfrage).
    pub fn snapshot(&self) -> (Vec<Doc>, usize) {
        (self.docs.clone(), self.changes.len())
    }
    pub fn restore(&mut self, snap: (Vec<Doc>, usize)) -> Result<(), String> {
        for d in &self.docs {
            match snap.0.iter().find(|o| o.path == d.path) {
                Some(o) if o.existed && o.last_good != d.last_good => write_text(&o.path, &o.last_good)?,
                Some(o) if !o.existed && d.existed => {
                    // Könnte schon eingebunden sein: leer lassen statt löschen.
                    write_text(&o.path, HEADER)?
                }
                _ => {}
            }
        }
        self.docs = snap.0;
        for d in &mut self.docs {
            if !d.existed && d.path.exists() {
                (d.text, d.last_good, d.existed) = (HEADER.into(), HEADER.into(), true);
                d.reparse();
            }
        }
        self.changes.truncate(snap.1);
        self.recent.clear();
        self.sync_journal();
        Ok(())
    }
    pub fn save(&mut self) {
        for d in &mut self.docs {
            d.snap = None;
        }
        self.changes.clear();
        self.recent.clear();
        self.sync_journal();
    }
    pub fn discard(&mut self) -> Result<(), String> {
        let managed = self.managed;
        for (i, d) in self.docs.iter().enumerate() {
            match &d.snap {
                Some((text, true)) => write_text(&d.path, text)?,
                Some(_) if i == managed && d.path.exists() => write_text(&d.path, HEADER)?,
                Some(_) if d.path.exists() => fs::remove_file(&d.path).map_err(|e| e.to_string())?,
                _ => {}
            }
        }
        self.save();
        self.load();
        Ok(())
    }

    // ---- Absturzsicherung ----
    fn sync_journal(&self) {
        if self.docs.iter().any(|d| d.snap.is_some()) {
            self.write_journal();
        } else {
            let _ = fs::remove_file(&self.journal);
        }
    }
    fn write_journal(&self) {
        let files: serde_json::Map<String, serde_json::Value> = self
            .docs
            .iter()
            .filter_map(|d| d.snap.as_ref().map(|s| (d.path.to_string_lossy().into_owned(), if s.1 { json!(s.0) } else { json!(null) })))
            .collect();
        let _ = fs::create_dir_all(self.journal.parent().unwrap());
        let _ = fs::write(&self.journal, json!({"root": self.root, "files": files}).to_string());
    }
    /// Noch offene Änderungen der letzten Sitzung.
    pub fn pending(&self) -> Option<Vec<(PathBuf, Option<String>)>> {
        let j: serde_json::Value = serde_json::from_str(&fs::read_to_string(&self.journal).ok()?).ok()?;
        if j["root"] != json!(self.root) {
            return None;
        }
        let files: Vec<_> = j["files"].as_object()?.iter().map(|(p, v)| (PathBuf::from(p), v.as_str().map(str::to_string))).collect();
        let changed = files.iter().any(|(p, old)| fs::read_to_string(p).ok() != *old);
        if !changed {
            self.forget_pending();
            return None;
        }
        Some(files)
    }
    pub fn forget_pending(&self) {
        let _ = fs::remove_file(&self.journal);
    }
    pub fn restore_pending(&mut self, files: Vec<(PathBuf, Option<String>)>) -> Result<(), String> {
        for (p, text) in files {
            match text {
                Some(x) => write_text(&p, &x)?,
                None if p == self.managed_path() => write_text(&p, HEADER)?,
                None => {
                    let _ = fs::remove_file(&p);
                }
            }
        }
        self.forget_pending();
        self.load();
        Ok(())
    }
}

fn head_edits(n: &Node, args: &[Value], props: &[(&str, Value)]) -> Vec<Edit> {
    let mut e = vec![];
    if !args.is_empty() {
        let s = args.iter().map(Value::token).collect::<Vec<_>>().join(" ");
        match (n.args.first(), n.args.last()) {
            (Some(a), Some(b)) => e.push((a.start, b.end, s)),
            _ => e.push((n.name_end, n.name_end, format!(" {s}"))),
        }
    }
    for (k, v) in props {
        match n.props.iter().rev().find(|(x, _)| x == k) {
            Some((_, a)) => e.push((a.start, a.end, v.token())),
            None => e.push((n.tail(), n.tail(), format!(" {k}={}", v.token()))),
        }
    }
    e
}

/// Aus der mehrzeiligen Meldung von niri den eigentlichen Grund und die Stelle holen.
fn short_error(e: &str) -> String {
    let why = e
        .lines()
        .map(str::trim)
        .filter_map(|l| l.strip_prefix("╰─▶").or(l.split_once("×").map(|x| x.1)))
        .map(str::trim)
        .filter(|l| !l.starts_with("error ") && !l.starts_with("failed to parse included") && *l != "invalid keybind")
        .next();
    // Bei Includes zeigt die erste Stelle nur auf die include-Zeile.
    let places: Vec<&str> = e.lines().filter_map(|l| l.split_once("╭─[")).map(|(_, r)| r.trim_end_matches(']')).collect();
    let place = places.iter().find(|p| !p.starts_with("config.kdl")).or(places.first());
    match (why, place) {
        (Some(w), Some(p)) => format!("{w} ({p})"),
        (Some(w), None) => w.to_string(),
        _ => e.lines().find(|l| l.contains('×')).unwrap_or(e).trim_start_matches(|c: char| !c.is_alphanumeric()).to_string(),
    }
}

fn collect_kdl(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for p in rd.flatten().map(|e| e.path()) {
        let hidden = p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
        if p.is_dir() && depth < 4 && !hidden {
            collect_kdl(&p, depth + 1, out);
        } else if p.extension().is_some_and(|e| e == "kdl") && p.is_file() {
            out.push(p);
        }
    }
}

/// Atomar schreiben; folgt Symlinks (stow, chezmoi).
pub fn write_text(path: &Path, text: &str) -> Result<(), String> {
    let p = real(path);
    if p.starts_with("/nix/store") {
        return Err(format!("{}: {}", p.display(), t("read-only file in the Nix store", "schreibgeschützt im Nix-Store")));
    }
    let err = |e: std::io::Error| format!("{}: {e}", p.display());
    fs::create_dir_all(p.parent().unwrap()).map_err(err)?;
    let tmp = p.with_file_name(format!(".{}.tmp", p.file_name().unwrap_or_default().to_string_lossy()));
    let atomic = fs::write(&tmp, text).and_then(|()| {
        if let Ok(m) = fs::metadata(&p) {
            fs::set_permissions(&tmp, m.permissions())?;
        }
        fs::rename(&tmp, &p)
    });
    if atomic.is_err() {
        let _ = fs::remove_file(&tmp);
        fs::write(&p, text).map_err(err)?;
    }
    Ok(())
}

pub fn find_program(name: &str) -> Option<PathBuf> {
    let exec = |p: &Path| {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if name.contains('/') {
        let p = name.strip_prefix("~/").map_or_else(|| PathBuf::from(name), |r| home().join(r));
        return exec(&p).then_some(p);
    }
    let path = std::env::var("PATH").unwrap_or_default();
    path.split(':')
        .chain(["/usr/bin", "/usr/local/bin", "/run/current-system/sw/bin"])
        .filter(|d| !d.is_empty())
        .map(|d| Path::new(d).join(name))
        .find(|p| exec(p))
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

//! Config exportieren und importieren (Ordner, einzelne .kdl oder .tar.gz).
use crate::i18n::t;
use crate::kdl::{self, Node};
use crate::store::{MANAGED, config_home, find_program, tilde};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Liegt außerhalb von ~/.config/niri, soll aber mit auf ein neues System.
fn noctalia_settings() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    state.unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")).join("noctalia/settings.toml")
}
pub fn has_noctalia() -> bool {
    noctalia_settings().is_file()
}

fn skip(name: &str) -> bool {
    name.starts_with('.') || name.ends_with('~') || name.ends_with(".tmp") || name.ends_with(".swp") || name.contains(".bak")
}

/// Alles aus `root` (ohne Sicherungskopien) in ein .tar.gz packen. `look`: Schrift und Icons aus `look::export`
pub fn export(root: &Path, dest: &Path, noctalia: bool, look: Option<&str>) -> Result<usize, String> {
    fn add(tar: &mut tar::Builder<impl std::io::Write>, dir: &Path, rel: &Path, n: &mut usize) -> std::io::Result<()> {
        let mut entries: Vec<_> = fs::read_dir(dir)?.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if skip(&name) {
                continue;
            }
            let to = rel.join(&name);
            if p.is_dir() {
                add(tar, &p, &to, n)?;
            } else if p.is_file() {
                // Folgt Symlinks, damit das Archiv auf einem anderen Rechner vollständig ist.
                tar.append_path_with_name(&p, &to)?;
                *n += 1;
            }
        }
        Ok(())
    }
    let tmp = dest.with_extension("part");
    let mut n = 0;
    let r = (|| {
        let gz = flate2::write::GzEncoder::new(fs::File::create(&tmp)?, flate2::Compression::best());
        let mut tar = tar::Builder::new(gz);
        add(&mut tar, root, Path::new("niri"), &mut n)?;
        if noctalia && has_noctalia() {
            tar.append_path_with_name(noctalia_settings(), "noctalia/settings.toml")?;
            n += 1;
        }
        if let Some(s) = look {
            let mut h = tar::Header::new_gnu();
            h.set_size(s.len() as u64);
            h.set_mode(0o644);
            tar.append_data(&mut h, "look/settings.json", s.as_bytes())?;
            n += 1;
        }
        tar.into_inner()?.finish()?.sync_all()?;
        fs::rename(&tmp, dest)
    })();
    if let Err(e) = r {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(n)
}

pub struct Plan {
    /// (Quelle, Ziel)
    pub items: Vec<(PathBuf, PathBuf)>,
    pub notes: Vec<String>,
    /// Entpacktes Archiv, wird am Ende gelöscht
    pub temp: Option<PathBuf>,
    pub noctalia: Option<PathBuf>,
    /// Schrift und Icons, anzuwenden mit `look::apply`
    pub look: Option<BTreeMap<String, String>>,
    pub outputs: usize,
    pub missing: Vec<(String, String)>,
}
impl Drop for Plan {
    fn drop(&mut self) {
        if let Some(t) = &self.temp {
            let _ = fs::remove_dir_all(t);
        }
    }
}

fn find_root(d: &Path) -> Option<PathBuf> {
    ["", "niri", ".config/niri", "config/niri"].iter().map(|s| d.join(s)).find(|p| p.join("config.kdl").is_file()).or_else(|| {
        // GitHub-Archive haben einen Ordner obendrüber.
        let dirs: Vec<_> = fs::read_dir(d).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        if dirs.len() == 1 { find_root(&dirs[0]) } else { None }
    })
}

pub fn plan(src: &Path, dest: &Path) -> Result<Plan, String> {
    let mut p = Plan { items: vec![], notes: vec![], temp: None, noctalia: None, look: None, outputs: 0, missing: vec![] };
    let mut src = src.to_path_buf();
    let name = src.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    if src.is_file() && (name.ends_with(".tar.gz") || name.ends_with(".tgz") || name.ends_with(".tar")) {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("niri-import-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&dir).map_err(|e| e.to_string())?;
        p.temp = Some(dir.clone());
        let f = fs::File::open(&src).map_err(|e| e.to_string())?;
        let reader: Box<dyn std::io::Read> = if name.ends_with(".tar") { Box::new(f) } else { Box::new(flate2::read::GzDecoder::new(f)) };
        // unpack() lässt keine Pfade außerhalb des Zielordners zu.
        tar::Archive::new(reader).unpack(&dir).map_err(|e| format!("{}: {e}", t("Archive cannot be read", "Archiv ist nicht lesbar")))?;
        p.noctalia = Some(dir.join("noctalia/settings.toml")).filter(|f| f.is_file());
        if let Ok(s) = fs::read_to_string(dir.join("look/settings.json")) {
            match crate::look::read(&s) {
                Ok(v) => p.look = Some(v).filter(|v| !v.is_empty()),
                Err(e) => p.notes.push(format!("{}: {e}", t("Fonts and icons cannot be read", "Schrift und Icons sind nicht lesbar"))),
            }
        }
        src = dir;
    }
    if src.is_file() {
        if src.extension().is_none_or(|e| e != "kdl") {
            return Err(t("Please pick a .tar.gz, a .kdl file or a folder.", "Bitte eine .tar.gz, eine .kdl-Datei oder einen Ordner wählen.").into());
        }
        let n = src.file_name().unwrap();
        if n == "config.kdl" {
            p.items.push((src.clone(), dest.join(n)));
        } else {
            p.items.push((src.clone(), dest.join("cfg").join(n)));
        }
    } else if let Some(root) = find_root(&src) {
        let mut e: Vec<_> = fs::read_dir(&root).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
        e.sort();
        for f in e {
            let n = f.file_name().unwrap().to_owned();
            if !skip(&n.to_string_lossy()) {
                p.items.push((f, dest.join(n)));
            }
        }
    } else {
        let mut e: Vec<_> = fs::read_dir(&src).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).filter(|f| f.extension().is_some_and(|e| e == "kdl")).collect();
        e.sort();
        if e.is_empty() {
            return Err(t("No niri config found there.", "Dort wurde keine niri-Config gefunden.").into());
        }
        p.notes.push(t("No config.kdl found: the files go into cfg/.", "Keine config.kdl gefunden: die Dateien kommen nach cfg/.").into());
        p.items = e.into_iter().map(|f| { let d = dest.join("cfg").join(f.file_name().unwrap()); (f, d) }).collect();
    }
    if p.items.iter().any(|(s, d)| fs::canonicalize(s).is_ok_and(|s| fs::canonicalize(d).is_ok_and(|d| s == d))) {
        return Err(t("That is already your active config.", "Das ist bereits deine aktive Config.").into());
    }
    let mut files = vec![];
    for (s, _) in &p.items {
        kdl_files(s, &mut files);
    }
    let mut cmds = vec![];
    for f in &files {
        let text = fs::read_to_string(f).unwrap_or_default();
        match kdl::parse(&text) {
            Ok(nodes) => {
                p.outputs += nodes.iter().filter(|n| !n.disabled && n.name == "output").count();
                commands(&nodes, "", &mut cmds);
            }
            Err(e) => p.notes.push(format!("{}: {e}", f.file_name().unwrap().to_string_lossy())),
        }
    }
    p.missing = missing_programs(cmds);
    Ok(p)
}
fn kdl_files(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        let mut e: Vec<_> = fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
        e.sort();
        e.iter().for_each(|f| kdl_files(f, out));
    } else if p.extension().is_some_and(|e| e == "kdl") {
        out.push(p.to_path_buf());
    }
}

fn copy_all(s: &Path, d: &Path) -> std::io::Result<()> {
    if s.is_dir() {
        fs::create_dir_all(d)?;
        for e in fs::read_dir(s)?.flatten() {
            if !skip(&e.file_name().to_string_lossy()) {
                copy_all(&e.path(), &d.join(e.file_name()))?;
            }
        }
        Ok(())
    } else {
        fs::create_dir_all(d.parent().unwrap())?;
        fs::copy(s, d).map(|_| ())
    }
}

/// Importieren. Die bisherige Config wird vorher immer nach niri.bak-<Zeit> verschoben oder kopiert.
/// Gibt den Pfad der Sicherung zurück.
pub fn run(plan: &Plan, dest: &Path, keep_outputs: bool, noctalia: bool, stamp: &str) -> Result<Option<PathBuf>, String> {
    let io = |e: std::io::Error| e.to_string();
    let backup = dest.with_file_name(format!("{}.bak-{stamp}", dest.file_name().unwrap_or_default().to_string_lossy()));
    let had = fs::read_dir(dest).is_ok_and(|mut d| d.next().is_some());
    if had {
        copy_tree(dest, &backup).map_err(io)?;
    }
    let whole = plan.items.iter().any(|(_, d)| *d == dest.join("config.kdl")) && plan.items.iter().any(|(s, _)| s.is_dir());
    let r = (|| {
        for (s, d) in &plan.items {
            if whole && d.is_dir() && !d.is_symlink() {
                // Sonst blieben alte Dateien übrig, die zur neuen Config nicht gehören.
                fs::remove_dir_all(d)?;
            } else if d.is_symlink() {
                fs::remove_file(d)?;
            }
            copy_all(s, d)?;
        }
        if !keep_outputs {
            let mut files = vec![];
            plan.items.iter().for_each(|(_, d)| kdl_files(d, &mut files));
            for f in files {
                let text = fs::read_to_string(&f)?;
                if let Some(new) = without_outputs(&text) {
                    fs::write(&f, new)?;
                }
            }
        }
        let main = dest.join("config.kdl");
        if !main.exists() {
            let mut files: Vec<String> = fs::read_dir(dest.join("cfg"))?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".kdl")).collect();
            files.sort_by_key(|n| (n == MANAGED, n.clone()));
            let inc: String = files.iter().map(|n| format!("include \"cfg/{n}\"\n")).collect();
            fs::write(main, format!("// niri-settings\n\n{inc}"))?;
        }
        Ok(())
    })();
    if let Err(e) = r.map_err(io) {
        if had {
            let _ = fs::remove_dir_all(dest);
            let _ = copy_tree(&backup, dest);
        }
        return Err(e);
    }
    if let Some(f) = plan.noctalia.as_ref().filter(|_| noctalia) {
        let to = noctalia_settings();
        if to.exists() {
            fs::copy(&to, to.with_file_name(format!("settings.toml.bak-{stamp}"))).map_err(io)?;
        }
        copy_all(f, &to).map_err(io)?;
    }
    Ok(had.then_some(backup))
}
/// Genaue Kopie inklusive Symlinks, für die Sicherung.
fn copy_tree(s: &Path, d: &Path) -> std::io::Result<()> {
    if s.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(s)?, d)
    } else if s.is_dir() {
        fs::create_dir_all(d)?;
        fs::read_dir(s)?.flatten().try_for_each(|e| copy_tree(&e.path(), &d.join(e.file_name())))
    } else {
        fs::copy(s, d).map(|_| ())
    }
}
fn without_outputs(text: &str) -> Option<String> {
    let nodes = kdl::parse(text).ok()?;
    let mut out = text.to_string();
    let mut any = false;
    for n in nodes.iter().rev().filter(|n| n.name == "output" && !n.disabled) {
        out.insert_str(n.start, "/-");
        any = true;
    }
    any.then_some(out)
}

// ---- fehlende Programme ----
/// (Programm, wofür) aus spawn-Befehlen sammeln.
pub fn commands(nodes: &[Node], ctx: &str, out: &mut Vec<(String, String)>) {
    for n in nodes.iter().filter(|n| !n.disabled) {
        let here = match n.name.as_str() {
            "binds" | "switch-events" => "",
            _ if n.name.starts_with("spawn") => ctx,
            _ => n.name.as_str(),
        };
        let what = if here.is_empty() { t("Autostart", "Autostart") } else { here };
        // Den eigenen Helfer trägt die App selbst ein und hält den Pfad aktuell.
        if n.name == "spawn-at-startup" && n.args.len() == 2 && n.args[1].value.text() == "--watch" {
            continue;
        }
        if matches!(n.name.as_str(), "spawn" | "spawn-at-startup") {
            out.push((n.arg_text(), what.into()));
        } else if n.name.starts_with("spawn-sh") {
            // Erstes Wort, wenn es ein einfacher Programmname ist.
            let words = shlex::split(&n.arg_text()).unwrap_or_default();
            let w = words.into_iter().find(|w| !w.contains('=') && w != "exec" && w != "env");
            if let Some(w) = w.filter(|w| w.chars().all(|c| c.is_alphanumeric() || "/_-.+~".contains(c))) {
                if !["if", "for", "while", "test", "cd", "sleep", "echo", "export", "pgrep", "."].contains(&w.as_str()) {
                    out.push((w, what.into()));
                }
            }
        } else if let Some(c) = &n.children {
            commands(c, here, out);
        }
    }
}
/// Fehlende Programme, je Programm einmal mit allen Stellen.
pub fn missing_programs(cmds: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut m: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (p, w) in cmds {
        if !p.is_empty() && find_program(&p).is_none() {
            let v = m.entry(p).or_default();
            if !v.contains(&w) {
                v.push(w);
            }
        }
    }
    m.into_iter().map(|(p, w)| (p, w.join(", "))).collect()
}
pub fn default_export_name(stamp: &str) -> String {
    format!("niri-config-{}.tar.gz", &stamp[..8.min(stamp.len())])
}
pub fn describe(d: &Path) -> String {
    if d.starts_with(config_home()) || d.is_absolute() { tilde(d) } else { d.display().to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ns-tr-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("a/niri/cfg")).unwrap();
        fs::write(d.join("a/niri/config.kdl"), "include \"cfg/x.kdl\"\n").unwrap();
        fs::write(d.join("a/niri/cfg/x.kdl"), "output \"eDP-1\" {\n  scale 2\n}\nbinds {\n  Mod+B { spawn \"gibts-nicht-123\"; }\n  Mod+C { spawn-sh \"sh -c x\"; }\n}\n").unwrap();
        fs::write(d.join("a/niri/cfg/x.kdl.bak-1"), "alt").unwrap();
        d
    }
    #[test]
    fn roundtrip() {
        let d = dir("rt");
        let f = d.join("niri-config.tar.gz");
        assert_eq!(export(&d.join("a/niri"), &f, false, Some(r#"{"icon-theme":"Tela"}"#)).unwrap(), 3);
        let dest = d.join("b/niri");
        fs::create_dir_all(dest.join("cfg")).unwrap();
        fs::write(dest.join("config.kdl"), "alt").unwrap();
        fs::write(dest.join("cfg/alt.kdl"), "alt").unwrap();
        let p = plan(&f, &dest).unwrap();
        assert_eq!(p.outputs, 1);
        assert_eq!(p.look.as_ref().unwrap()["icon-theme"], "Tela");
        assert_eq!(p.items.len(), 2);
        assert_eq!(p.missing, vec![("gibts-nicht-123".to_string(), "Mod+B".to_string())]);
        let b = run(&p, &dest, false, false, "20261220-120000").unwrap().unwrap();
        assert_eq!(fs::read_to_string(b.join("cfg/alt.kdl")).unwrap(), "alt");
        assert!(!dest.join("cfg/alt.kdl").exists());
        assert!(fs::read_to_string(dest.join("cfg/x.kdl")).unwrap().starts_with("/-output"));
        let t = p.temp.clone().unwrap();
        drop(p);
        assert!(!t.exists());
        // mit Bildschirmen, auf leeres System
        let p = plan(&f, &d.join("c/niri")).unwrap();
        assert!(run(&p, &d.join("c/niri"), true, false, "x").unwrap().is_none());
        assert_eq!(fs::read(d.join("c/niri/cfg/x.kdl")).unwrap(), fs::read(d.join("a/niri/cfg/x.kdl")).unwrap());
    }
    #[test]
    fn rejects() {
        let d = dir("rj");
        assert!(plan(&d.join("a/niri"), &d.join("a/niri")).is_err());
        fs::write(d.join("x.tar.gz"), "kein archiv").unwrap();
        assert!(plan(&d.join("x.tar.gz"), &d.join("z")).is_err());
        assert!(plan(&d, &d.join("z")).is_ok()); // a/niri liegt einen Ordner tiefer
    }
}

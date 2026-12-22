//! Frühere Versionen der Config. Jede gespeicherte Änderung legt einen vollständigen Stand ab.
use crate::i18n::t;
use crate::store::Store;
use crate::ui::{U, group, info_row, stamp, text_btn};
use adw::prelude::*;
use serde_json::{Value as J, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

const KEEP: usize = 30;

#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    pub stamp: String,
    pub notes: Vec<String>,
    pub files: BTreeMap<PathBuf, String>,
}
fn dir() -> PathBuf {
    let s = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    s.unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")).join("niri-settings/history")
}
fn now(st: &Store) -> BTreeMap<PathBuf, String> {
    st.docs.iter().filter(|d| d.existed).map(|d| (d.path.clone(), d.last_good.clone())).collect()
}
fn names(d: &PathBuf) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".json")).collect();
    v.sort();
    v
}
fn read(d: &PathBuf, n: &str) -> Option<Version> {
    let v: J = serde_json::from_str(&fs::read_to_string(d.join(n)).ok()?).ok()?;
    Some(Version {
        stamp: n.trim_end_matches(".json").into(),
        notes: v["notes"].as_array()?.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        files: v["files"].as_object()?.iter().filter_map(|(k, v)| Some((PathBuf::from(k), v.as_str()?.to_string()))).collect(),
    })
}
/// Neueste zuerst, nur für diese Config.
pub fn list(st: &Store) -> Vec<Version> {
    let d = dir();
    let main = st.root.join("config.kdl");
    names(&d).iter().rev().filter_map(|n| read(&d, n)).filter(|v| v.files.keys().any(|p| *p == main)).collect()
}
/// Aktuellen Stand ablegen, wenn er sich vom letzten unterscheidet.
pub fn record(st: &Store, notes: &[String]) {
    record_at(st, notes, &stamp());
}
fn record_at(st: &Store, notes: &[String], stamp: &str) {
    let files = now(st);
    if files.is_empty() || list(st).first().is_some_and(|v| v.files == files) {
        return;
    }
    let d = dir();
    let name = (0..).map(|i| if i == 0 { format!("{stamp}.json") } else { format!("{stamp}_{i:02}.json") }).find(|n| !d.join(n).exists()).unwrap();
    let files: serde_json::Map<String, J> = files.into_iter().map(|(p, x)| (p.to_string_lossy().into_owned(), json!(x))).collect();
    let _ = fs::create_dir_all(&d);
    let _ = crate::store::write_text(&d.join(name), &json!({"notes": notes, "files": files}).to_string());
    let all = names(&d);
    for n in all.iter().take(all.len().saturating_sub(KEEP)) {
        let _ = fs::remove_file(d.join(n));
    }
}
fn nice(stamp: &str) -> String {
    let p = |a: usize, b: usize| stamp.get(a..b).unwrap_or("");
    let time = format!("{}:{}", p(9, 11), p(11, 13));
    if t("en", "de") == "de" { format!("{}.{}.{}, {time}", p(6, 8), p(4, 6), p(0, 4)) } else { format!("{}-{}-{}, {time}", p(0, 4), p(4, 6), p(6, 8)) }
}

pub fn page(ui: &U) -> gtk::Widget {
    let pg = adw::PreferencesPage::new();
    let g = group(&pg, t("Earlier versions", "Frühere Versionen"), t("Every time you save, the whole niri config is kept here. The last 30 versions stay.", "Bei jedem Speichern wird die ganze niri-Config hier abgelegt. Die letzten 30 Stände bleiben."));
    let (list, cur) = { let s = ui.store.borrow(); (list(&s), now(&s)) };
    for v in &list {
        let same = v.files == cur;
        let first = list.last().is_some_and(|l| std::ptr::eq(l, v));
        let sub = if v.notes.is_empty() && first { t("How it was at the start", "Ausgangsstand").to_string() } else if v.notes.is_empty() { t("Changed outside this app", "Außerhalb der App geändert").to_string() } else { v.notes.join(", ") };
        let r = info_row(&nice(&v.stamp), &sub);
        r.set_subtitle_lines(2);
        r.set_tooltip_text(Some(&sub));
        if same {
            r.add_suffix(&gtk::Label::builder().label(t("Current", "Aktuell")).css_classes(["dim-label"]).build());
        } else {
            let (u, v) = (ui.clone(), v.clone());
            r.add_suffix(&text_btn(t("Restore", "Zurückholen"), false, move || restore(&u, &v)));
        }
        g.add(&r);
    }
    if list.is_empty() {
        g.add(&info_row(t("Nothing yet", "Noch nichts"), ""));
    }
    pg.upcast()
}
fn restore(ui: &U, v: &Version) {
    if !ui.need_clean() {
        return;
    }
    let desc = format!("{} {}", t("version of", "Stand vom"), nice(&v.stamp));
    ui.store.borrow_mut().replace_files(&v.files, "history", &desc);
    if ui.flush() {
        ui.mon.take();
        ui.toast(t("Active now. Save to keep it, discard to go back.", "Ist jetzt aktiv. Speichern behält ihn, Verwerfen geht zurück."));
    }
    ui.rebuild_all();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn record_and_restore() {
        // Eigener Zustandsordner; andere Tests benutzen den Verlauf nicht.
        let d = std::env::temp_dir().join(format!("ns-hist-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("niri")).unwrap();
        unsafe { std::env::set_var("XDG_STATE_HOME", d.join("state")) };
        fs::write(d.join("niri/config.kdl"), "include \"niri-settings.kdl\"\n").unwrap();
        fs::write(d.join("niri/niri-settings.kdl"), "layout {\n    gaps 4\n}\n").unwrap();
        let mut st = Store::with(d.join("niri"), true, d.join("j"));
        record(&st, &[]);
        record(&st, &[]);
        assert_eq!(list(&st).len(), 1, "gleicher Stand nur einmal");
        st.set("layout/gaps", 9, "layout", "Abstände");
        record(&st, &[]);
        assert_eq!(list(&st).len(), 1, "Ungeschriebenes zählt nicht");
        st.flush().unwrap();
        st.save();
        record(&st, &["Abstände".into()]);
        let l = list(&st);
        assert_eq!((l.len(), l[0].notes.as_slice()), (2, &["Abstände".to_string()][..]));
        st.replace_files(&l[1].files, "history", "x");
        assert!(st.dirty());
        st.flush().unwrap();
        assert_eq!(st.num("layout/gaps", 0.), 4.);
        st.discard().unwrap();
        assert_eq!(st.num("layout/gaps", 0.), 9.);
        for i in 0..40 {
            st.set("layout/gaps", 10 + i, "layout", "x");
            st.flush().unwrap();
            st.save();
            record_at(&st, &[], &format!("20270101-0000{i:02}"));
        }
        assert_eq!(list(&st).len(), KEEP);
        assert!(nice("20261220-164501").contains("16:45"));
    }
}

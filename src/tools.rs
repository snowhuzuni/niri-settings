//! Seiten "Config prüfen" und "Import & Export".
use crate::i18n::t;
use crate::store::{Include, Store, set_pref, tilde};
use crate::transfer::{self, Plan};
use crate::ui::{U, combo, esc, group, info_row, stamp, text_btn};
use crate::{apps, history, ipc, lists, look, monitors, profiles};
use adw::prelude::*;
use gtk::{gio, glib};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn cursor_themes() -> Vec<String> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let mut dirs = vec![home.join(".icons"), home.join(".local/share/icons")];
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    dirs.extend(data.split(':').chain(["/usr/share", "/usr/local/share"]).filter(|d| !d.is_empty()).map(|d| Path::new(d).join("icons")));
    let mut v: Vec<String> = dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten()
        .filter(|e| e.path().join("cursors").is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort_by_key(|s| s.to_lowercase());
    v.dedup();
    v
}

/// Programme aus allen wirksamen Befehlen, die es hier nicht gibt.
pub fn missing(st: &Store) -> Vec<(String, String)> {
    let nodes: Vec<_> = st.tops(&["binds", "spawn-at-startup", "spawn-sh-at-startup", "switch-events"]).into_iter().map(|l| l.node).collect();
    let mut v = vec![];
    transfer::commands(&nodes, "", &mut v);
    transfer::missing_programs(v)
}
fn cursor_missing(st: &Store) -> Option<String> {
    Some(st.text("cursor/xcursor-theme")).filter(|c| !c.is_empty() && c != "default" && !cursor_themes().contains(c))
}
/// Textfassung für `--check`
pub fn report(st: &Store) -> Vec<String> {
    let mut v = vec![];
    if let Err(e) = st.validate() {
        v.push(format!("{}\n{e}", t("niri rejects the config:", "niri lehnt die Config ab:")));
    }
    match st.include_status() {
        Include::Missing => v.push(format!("{}: {}", t("Settings file is not included", "Einstellungsdatei ist nicht eingebunden"), st.include_line())),
        Include::NotLast => v.push(t("Settings file is not included last", "Einstellungsdatei ist nicht als letzte eingebunden").into()),
        _ => {}
    }
    v.extend(missing(st).into_iter().map(|(p, w)| format!("{}: {p} ({w})", t("Program missing", "Programm fehlt"))));
    v.extend(cursor_missing(st).map(|c| format!("{}: {c}", t("Cursor theme missing", "Mauszeiger-Design fehlt"))));
    v.extend(st.unused_files().into_iter().map(|f| format!("{}: {f}", t("File is not included and has no effect", "Datei ist nicht eingebunden und wirkt nicht"))));
    v
}

pub fn check_page(ui: &U) -> gtk::Widget {
    let pg = adw::PreferencesPage::new();
    let g = group(&pg, "", "");
    let mut n = 0;
    let mut add = |title: &str, sub: &str, btn: Option<gtk::Button>| {
        let r = info_row(title, sub);
        r.set_subtitle_lines(6);
        r.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
        if let Some(b) = btn {
            r.add_suffix(&b);
        }
        g.add(&r);
        n += 1;
    };
    let go = |page: &'static str| {
        let u = ui.clone();
        Some(text_btn(t("Show", "Anzeigen"), false, move || u.select(page)))
    };
    let st = ui.store.borrow();
    if let Err(e) = st.validate() {
        add(t("niri rejects the config", "niri lehnt die Config ab"), &e, None);
    }
    if matches!(st.include_status(), Include::Missing | Include::NotLast) {
        let u = ui.clone();
        add(t("The settings file is not loaded last", "Die Einstellungsdatei wird nicht als letzte geladen"), &st.include_line(), Some(text_btn(t("Fix", "Beheben"), true, move || u.fix_include())));
    }
    for (p, w) in missing(&st) {
        let (u, old) = (ui.clone(), p.clone());
        let b = Some(text_btn(t("Replace…", "Ersetzen …"), false, move || apps::dialog(&u, &old)));
        add(&format!("{} {}", p, t("is not installed", "ist nicht installiert")), &format!("{} {w}", t("Used by:", "Benutzt von:")), b);
    }
    if let Some(c) = cursor_missing(&st) {
        add(&format!("{} {c}", t("Cursor theme not found:", "Mauszeiger-Design nicht gefunden:")), "", go("cursor"));
    }
    for o in ipc::outputs().unwrap_or_default() {
        if let Some((now, best)) = monitors::faster(&o, &monitors::Draft::read(&o, &st)) {
            add(&format!("{}: {}", o.title(), monitors::faster_text(now, best)), o.id.connector.as_str(), go("monitors"));
        }
        if !st.ignored_outputs(&o.id).is_empty() {
            let (u, id) = (ui.clone(), o.id.clone());
            add(&format!("{}: {}", o.id.connector, t("duplicate screen settings", "doppelte Bildschirm-Einstellungen")), t("niri only uses the first block.", "niri nutzt nur den ersten Block."),
                Some(text_btn(t("Clean up", "Aufräumen"), false, move || {
                    monitors::remove_duplicates(&u, &id);
                    u.rebuild("check");
                })));
        }
    }
    drop(st);
    for l in lists::binds(ui).iter().filter(|l| lists::unreachable(&l.node.name)) {
        add(&format!("{} {}", l.node.name, t("never triggers", "löst nie aus")), t("On your keyboard this key only exists together with Shift or AltGr.", "Auf deiner Tastatur gibt es dieses Zeichen nur mit Umschalt oder AltGr."), go("keybinds"));
    }
    let unused = ui.store.borrow().unused_files();
    if !unused.is_empty() {
        add(t("Files without effect", "Dateien ohne Wirkung"), &format!("{} {}", t("Not included in config.kdl:", "In config.kdl nicht eingebunden:"), unused.join(", ")), None);
    }
    if n == 0 {
        g.add(&adw::StatusPage::builder().icon_name("object-select-symbolic").title(t("Everything looks good", "Alles in Ordnung")).build());
    } else {
        g.set_title(&format!("{n} {}", t("note(s)", "Hinweis(e)")));
    }
    let u = ui.clone();
    g.set_header_suffix(Some(&text_btn(t("Check again", "Neu prüfen"), false, move || u.rebuild("check"))));
    let g = group(&pg, t("Config files", "Config-Dateien"), &tilde(&ui.store.borrow().root));
    let st = ui.store.borrow();
    for (i, d) in st.docs.iter().enumerate().filter(|(_, d)| d.existed) {
        let name = d.path.strip_prefix(&st.root).unwrap_or(&d.path).display().to_string();
        let sub = d.error.clone().unwrap_or_else(|| if i == st.managed && st.managed_mode { t("written by this app", "wird von dieser App geschrieben").into() } else { String::new() });
        g.add(&info_row(&name, &sub));
    }
    drop(st);
    pg.upcast()
}

// ---------------------------------------------------------------- Import & Export
pub struct ImportState {
    src: Option<PathBuf>,
    plan: Option<Result<Plan, String>>,
    outputs: bool,
    noctalia: bool,
    export_noctalia: bool,
    look: bool,
    export_look: bool,
}
impl Default for ImportState {
    fn default() -> Self {
        // Bildschirme gehören meist zum alten Rechner.
        ImportState { src: None, plan: None, outputs: false, noctalia: true, export_noctalia: true, look: true, export_look: true }
    }
}
fn switch(title: &str, sub: &str, on: bool, f: impl Fn(bool) + 'static) -> adw::SwitchRow {
    let w = adw::SwitchRow::builder().title(title).subtitle(sub).active(on).build();
    w.connect_active_notify(move |w| f(w.is_active()));
    w
}

pub fn choose(ui: &U, p: PathBuf) {
    let plan = transfer::plan(&p, &ui.store.borrow().root);
    let mut s = ui.imp.borrow_mut();
    s.plan = Some(plan);
    s.src = Some(p);
    drop(s);
    ui.rebuild("import");
}
pub fn import_page(ui: &U) -> gtk::Widget {
    let pg = adw::PreferencesPage::new();
    let g = group(&pg, t("Export", "Exportieren"), t("Packs your niri config into one file, for a new computer or as a backup.", "Packt deine niri-Config in eine Datei, für einen neuen Rechner oder als Sicherung."));
    if transfer::has_noctalia() {
        let u = ui.clone();
        g.add(&switch(t("Include Noctalia settings", "Noctalia-Einstellungen mitnehmen"), "", ui.imp.borrow().export_noctalia, move |v| u.imp.borrow_mut().export_noctalia = v));
    }
    let u = ui.clone();
    g.add(&switch(t("Include fonts and icons", "Schrift und Icons mitnehmen"), t("The choice only, not the font and icon files themselves", "Nur die Auswahl, nicht die Schrift- und Icon-Dateien selbst"), ui.imp.borrow().export_look, move |v| u.imp.borrow_mut().export_look = v));
    let r = info_row(t("Save as file", "Als Datei speichern"), ".tar.gz");
    let u = ui.clone();
    r.add_suffix(&text_btn(t("Export…", "Exportieren …"), true, move || export(&u)));
    g.add(&r);

    let g = group(&pg, t("Import", "Importieren"), t("From an exported file, a folder (also dotfiles) or a single .kdl. Your current config is backed up first.", "Aus einer exportierten Datei, einem Ordner (auch Dotfiles) oder einer einzelnen .kdl. Deine jetzige Config wird vorher gesichert."));
    let imp = ui.imp.borrow();
    let r = info_row(t("Source", "Quelle"), &imp.src.as_ref().map_or(t("Nothing selected", "Nichts ausgewählt").into(), |p| tilde(p)));
    for folder in [false, true] {
        let u = ui.clone();
        r.add_suffix(&text_btn(if folder { t("Folder…", "Ordner …") } else { t("File…", "Datei …") }, false, move || {
            let d = gtk::FileDialog::builder().title(t("Choose niri config", "niri-Config wählen")).build();
            let u2 = u.clone();
            let done = move |r: Result<gio::File, glib::Error>| {
                if let Some(p) = r.ok().and_then(|f| f.path()) {
                    choose(&u2, p);
                }
            };
            if folder { d.select_folder(Some(&u.win), gio::Cancellable::NONE, done) } else { d.open(Some(&u.win), gio::Cancellable::NONE, done) }
        }));
    }
    g.add(&r);
    match &imp.plan {
        None => {}
        Some(Err(e)) => {
            let r = info_row(e, "");
            r.add_css_class("error");
            g.add(&r);
        }
        Some(Ok(p)) => {
            if p.outputs > 0 {
                let u = ui.clone();
                g.add(&switch(t("Include screen settings", "Bildschirm-Einstellungen übernehmen"), t("Only on the same computer. Otherwise niri detects the screens itself.", "Nur auf demselben Rechner sinnvoll. Sonst erkennt niri die Bildschirme selbst."), imp.outputs, move |v| u.imp.borrow_mut().outputs = v));
            }
            if p.noctalia.is_some() {
                let u = ui.clone();
                g.add(&switch(t("Include Noctalia settings", "Noctalia-Einstellungen übernehmen"), "", imp.noctalia, move |v| u.imp.borrow_mut().noctalia = v));
            }
            if let Some(v) = &p.look {
                let u = ui.clone();
                g.add(&switch(t("Include fonts and icons", "Schrift und Icons übernehmen"), &esc(&look::describe(v)), imp.look, move |v| u.imp.borrow_mut().look = v));
                let m = look::missing(v);
                if !m.is_empty() {
                    let r = info_row(t("Fonts and themes not installed here yet", "Schriften und Designs, die hier noch fehlen"), &m.join(", "));
                    r.set_subtitle_lines(4);
                    r.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
                    g.add(&r);
                }
            }
            let names: Vec<String> = p.items.iter().map(|(s, d)| format!("{}{}", d.file_name().unwrap_or_default().to_string_lossy(), if s.is_dir() { "/" } else { "" })).collect();
            let r = info_row(t("Will be imported", "Wird übernommen"), &names.join(", "));
            r.set_subtitle_lines(4);
            g.add(&r);
            for n in &p.notes {
                g.add(&info_row(n, ""));
            }
            if !p.missing.is_empty() {
                let r = info_row(t("Not installed here yet", "Hier noch nicht installiert"), &p.missing.iter().map(|(p, w)| format!("{p} ({w})")).collect::<Vec<_>>().join(", "));
                r.set_subtitle_lines(8);
                r.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
                g.add(&r);
            }
            let r = info_row(t("Ready", "Bereit"), "");
            let u = ui.clone();
            r.add_suffix(&text_btn(t("Import", "Importieren"), true, move || import(&u)));
            g.add(&r);
        }
    }
    drop(imp);

    let g = group(&pg, t("Where changes are saved", "Wo Änderungen gespeichert werden"), "");
    let (mode, path) = { let s = ui.store.borrow(); (s.managed_mode, tilde(&s.managed_path())) };
    let w = combo(t("Save to", "Speichern in"), &if mode {
        format!("{path}. {}", t("Entries that cannot be overridden (screens, rules, keys) are changed where they are.", "Was sich nicht überschreiben lässt (Bildschirme, Regeln, Tasten), wird dort geändert, wo es steht."))
    } else { String::new() }, &[t("Separate file", "Eigener Datei"), t("My existing files", "Meinen vorhandenen Dateien")], if mode { 0 } else { 1 });
    let u = ui.clone();
    w.connect_selected_notify(move |w| {
        let m = w.selected() == 0;
        if m == u.store.borrow().managed_mode {
            return;
        }
        if !u.need_clean() {
            return w.set_selected(if m { 1 } else { 0 });
        }
        set_pref("mode", if m { "managed" } else { "inplace" });
        {
            let mut s = u.store.borrow_mut();
            s.managed_mode = m;
            s.load();
        }
        u.rebuild_all();
        u.refresh_state();
    });
    g.add(&w);
    pg.upcast()
}
fn export(ui: &U) {
    if !ui.need_clean() {
        return;
    }
    let d = gtk::FileDialog::builder().title(t("Export niri config", "niri-Config exportieren")).initial_name(transfer::default_export_name(&stamp())).build();
    let u = ui.clone();
    d.save(Some(&ui.win), gio::Cancellable::NONE, move |r| {
        let Some(p) = r.ok().and_then(|f| f.path()) else { return };
        let (noc, look) = { let i = u.imp.borrow(); (i.export_noctalia, i.export_look.then(look::export).flatten()) };
        match transfer::export(&u.store.borrow().root, &p, noc, look.as_deref()) {
            Ok(n) => u.toast(&format!("{n} {} {}", t("files saved to", "Dateien gespeichert in"), tilde(&p))),
            Err(e) => u.toast(&e),
        }
    });
}
fn import(ui: &U) {
    if !ui.need_clean() {
        return;
    }
    let root = ui.store.borrow().root.clone();
    let stamp = stamp();
    let (res, look) = {
        let i = ui.imp.borrow();
        let Some(Ok(p)) = &i.plan else { return };
        (transfer::run(p, &root, i.outputs, i.noctalia, &stamp), p.look.clone().filter(|_| i.look))
    };
    match res {
        Err(e) => return ui.toast(&format!("{} {e}", t("Import failed, nothing changed:", "Import fehlgeschlagen, nichts geändert:"))),
        Ok(b) => {
            ui.imp.take();
            ui.store.borrow_mut().load();
            let want = !profiles::Book::load(&root).0.is_empty();
            if profiles::autostart(&mut ui.store.borrow_mut(), want) && ui.store.borrow_mut().flush().is_ok() {
                ui.store.borrow_mut().save();
            }
            history::record(&ui.store.borrow(), &[t("Import", "Import").into()]);
            ui.mon.take();
            ui.toast(&match b {
                Some(b) => format!("{} {}", t("Imported. Backup:", "Importiert. Sicherung:"), tilde(&b)),
                None => t("Imported", "Importiert").into(),
            });
            if let Some(v) = look {
                if let Some(e) = look::apply(&v, &stamp).first() {
                    ui.toast(&format!("{} {e}", t("Fonts and icons:", "Schrift und Icons:")));
                }
                look::refresh();
            }
        }
    }
    ui.rebuild_all();
    ui.refresh_state();
    // Direkt zeigen, was auf diesem System noch fehlt.
    let u = ui.clone();
    glib::timeout_add_local_once(Duration::from_millis(300), move || u.select("check"));
}

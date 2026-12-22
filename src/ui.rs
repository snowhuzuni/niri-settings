//! Fenster, Navigation, Sofort-Anwenden und die Zeilen-Bausteine.
use crate::i18n::t;
use crate::kdl::Value;
use crate::monitors::MonState;
use crate::spec::{self, Kind, L, Row};
use crate::store::{Change, Include, Store, config_home, pref, set_pref, tilde};
use crate::{history, lists, look, monitors, noctalia, profiles, theme, tools};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

pub type U = Rc<Ui>;

pub struct Ui {
    pub win: adw::ApplicationWindow,
    pub store: RefCell<Store>,
    pub mon: RefCell<MonState>,
    pub imp: RefCell<tools::ImportState>,
    toasts: adw::ToastOverlay,
    split: adw::NavigationSplitView,
    stack: gtk::Stack,
    nav: gtk::ListBox,
    nav_rows: RefCell<HashMap<&'static str, (gtk::ListBoxRow, gtk::Label)>>,
    title: adw::WindowTitle,
    content: adw::NavigationPage,
    banner: adw::Banner,
    revealer: gtk::Revealer,
    pill: gtk::MenuButton,
    pages: RefCell<HashMap<&'static str, gtk::Widget>>,
    current: Cell<&'static str>,
    flush_id: RefCell<Option<glib::SourceId>>,
    monitors: RefCell<Vec<gio::FileMonitor>>,
    pub theme: theme::Theme,
    /// Solange hier etwas offen ist, schreibt der Helfer nicht in die Config.
    edit: RefCell<Option<std::fs::File>>,
    pub trial: Cell<bool>,
    undo: RefCell<Option<adw::Toast>>,
}

type NavGroup = (L, &'static [(&'static str, L, &'static str)]);
pub const NAV: &[NavGroup] = &[
    (("DISPLAY", "ANZEIGE"), &[("monitors", ("Monitors", "Bildschirme"), "video-display-symbolic")]),
    (("LOOK & FEEL", "AUSSEHEN"), &[
        ("layout", ("Layout", "Layout"), "view-grid-symbolic"),
        ("animations", ("Animations", "Animationen"), "media-playback-start-symbolic"),
        ("overview", ("Overview & Gestures", "Übersicht & Gesten"), "view-app-grid-symbolic"),
        ("look", ("Fonts & Icons", "Schrift & Icons"), "preferences-desktop-font-symbolic"),
        ("cursor", ("Cursor", "Mauszeiger"), "input-mouse-symbolic"),
        ("noctalia", ("Noctalia", "Noctalia"), "weather-clear-night-symbolic"),
    ]),
    (("INPUT", "EINGABE"), &[
        ("keybinds", ("Key Bindings", "Tastenkürzel"), "preferences-desktop-keyboard-shortcuts-symbolic"),
        ("keyboard", ("Keyboard", "Tastatur"), "input-keyboard-symbolic"),
        ("pointer", ("Mouse & Touchpad", "Maus & Touchpad"), "input-touchpad-symbolic"),
    ]),
    (("WINDOWS", "FENSTER"), &[
        ("rules", ("Window Rules", "Fensterregeln"), "window-new-symbolic"),
        ("workspaces", ("Workspaces", "Arbeitsflächen"), "view-paged-symbolic"),
    ]),
    (("SYSTEM", "SYSTEM"), &[
        ("autostart", ("Autostart", "Autostart"), "system-run-symbolic"),
        ("env", ("Environment", "Umgebungsvariablen"), "utilities-terminal-symbolic"),
        ("misc", ("Miscellaneous", "Verschiedenes"), "emblem-system-symbolic"),
        ("check", ("Config Check", "Config prüfen"), "object-select-symbolic"),
        ("history", ("Earlier Versions", "Frühere Versionen"), "document-open-recent-symbolic"),
        ("import", ("Import & Export", "Import & Export"), "folder-download-symbolic"),
    ]),
];
pub fn l(x: L) -> &'static str {
    t(x.0, x.1)
}
pub fn page_title(id: &str) -> &'static str {
    NAV.iter().flat_map(|g| g.1).find(|p| p.0 == id).map_or("", |p| l(p.1))
}
pub fn esc(s: &str) -> String {
    glib::markup_escape_text(s).into()
}
pub fn stamp() -> String {
    glib::DateTime::now_local().and_then(|d| d.format("%Y%m%d-%H%M%S")).map(String::from).unwrap_or_else(|_| "backup".into())
}

pub fn build(app: &adw::Application, start: &'static str) -> U {
    let win = adw::ApplicationWindow::builder().application(app).title("Niri Settings").default_width(1080).default_height(800).width_request(360).height_request(300).build();
    let toasts = adw::ToastOverlay::new();
    win.set_content(Some(&toasts));
    let split = adw::NavigationSplitView::builder().min_sidebar_width(230.).build();
    toasts.set_child(Some(&split));

    let nav = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build();
    let search = gtk::SearchEntry::builder().placeholder_text(t("Search settings…", "Einstellung suchen …")).margin_start(8).margin_end(8).margin_bottom(6).build();
    let side = adw::ToolbarView::new();
    side.add_top_bar(&adw::HeaderBar::builder().title_widget(&adw::WindowTitle::new("Niri Settings", "")).build());
    side.add_top_bar(&search);
    side.set_content(Some(&gtk::ScrolledWindow::builder().child(&nav).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build()));
    split.set_sidebar(Some(&adw::NavigationPage::new(&side, "Niri Settings")));

    let title = adw::WindowTitle::new("", "");
    let header = adw::HeaderBar::builder().title_widget(&title).build();
    let reload = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(t("Reload from disk", "Neu laden")).build();
    header.pack_start(&reload);
    let menu = gio::Menu::new();
    menu.append(Some(t("Import & export…", "Import & Export …")), Some("win.import"));
    menu.append(Some(t("Open config folder", "Config-Ordner öffnen")), Some("win.folder"));
    let sub = gio::Menu::new();
    sub.append(Some(t("Automatic (Noctalia, else niri)", "Automatisch (Noctalia, sonst niri)")), Some("win.theme::auto"));
    sub.append(Some(t("Always niri's focus ring color", "Immer Farbe des niri-Fokusrings")), Some("win.theme::niri"));
    menu.append_submenu(Some(t("App colors", "Farben der App")), &sub);
    header.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).primary(true).build());
    let pill = gtk::MenuButton::builder().css_classes(["changes-pill", "flat"]).visible(false).tooltip_text(t("Unsaved changes", "Ungespeicherte Änderungen")).build();
    header.pack_end(&pill);

    let tb = adw::ToolbarView::new();
    tb.add_top_bar(&header);
    let banner = adw::Banner::new("");
    tb.add_top_bar(&banner);
    let stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).vexpand(true).build();
    tb.set_content(Some(&stack));
    let bar = gtk::Box::builder().spacing(12).css_classes(["dirty-bar"]).build();
    bar.append(&gtk::Label::builder().label(t("Changes are active. Keep them?", "Änderungen sind schon aktiv. Behalten?")).xalign(0.).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
    let discard = gtk::Button::with_label(t("Discard", "Verwerfen"));
    let save = gtk::Button::builder().label(t("Save", "Speichern")).css_classes(["suggested-action"]).build();
    bar.append(&discard);
    bar.append(&save);
    let revealer = gtk::Revealer::builder().child(&bar).transition_type(gtk::RevealerTransitionType::SlideUp).build();
    tb.add_bottom_bar(&revealer);
    let content = adw::NavigationPage::new(&tb, "Niri Settings");
    split.set_content(Some(&content));
    let bp = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 720sp").unwrap());
    bp.add_setter(&split, "collapsed", Some(&true.to_value()));
    win.add_breakpoint(bp);

    let ui = Rc::new(Ui {
        store: RefCell::new(Store::open(config_home().join("niri"))),
        mon: Default::default(), imp: Default::default(), toasts, split, stack, nav, nav_rows: Default::default(), title, content, banner, revealer, pill,
        pages: Default::default(), current: Cell::new("monitors"), flush_id: Default::default(), monitors: Default::default(),
        theme: theme::Theme::new(), edit: Default::default(), trial: Cell::new(false), undo: Default::default(), win,
    });

    for (head, items) in NAV {
        let hr = gtk::ListBoxRow::builder().selectable(false).activatable(false).build();
        hr.set_child(Some(&gtk::Label::builder().label(l(*head)).xalign(0.).css_classes(["sidebar-header"]).build()));
        ui.nav.append(&hr);
        for (id, title, icon) in *items {
            let b = gtk::Box::builder().spacing(12).margin_top(6).margin_bottom(6).margin_start(6).margin_end(6).build();
            b.append(&gtk::Image::from_icon_name(icon));
            b.append(&gtk::Label::builder().label(l(*title)).xalign(0.).hexpand(true).build());
            let badge = gtk::Label::builder().css_classes(["nav-badge"]).visible(false).build();
            b.append(&badge);
            let row = gtk::ListBoxRow::builder().name(*id).child(&b).build();
            ui.nav.append(&row);
            ui.nav_rows.borrow_mut().insert(id, (row, badge));
        }
    }
    let u = ui.clone();
    ui.nav.connect_row_selected(move |_, row| {
        let Some(row) = row else { return };
        let name = row.widget_name();
        let Some((id, ..)) = NAV.iter().flat_map(|g| g.1).find(|p| p.0 == name) else { return };
        u.current.set(id);
        u.title.set_title(page_title(id));
        u.content.set_title(page_title(id));
        u.show_page(id);
        u.split.set_show_content(true);
    });
    let u = ui.clone();
    search.connect_search_changed(move |e| u.filter_nav(&e.text()));
    let u = ui.clone();
    search.connect_activate(move |_| {
        let mut i = 0;
        while let Some(r) = u.nav.row_at_index(i) {
            if r.is_selectable() && r.is_visible() {
                return u.nav.select_row(Some(&r));
            }
            i += 1;
        }
    });
    let u = ui.clone();
    reload.connect_clicked(move |_| u.reload());
    let u = ui.clone();
    discard.connect_clicked(move |_| u.discard());
    let u = ui.clone();
    save.connect_clicked(move |_| u.save());
    let u = ui.clone();
    ui.banner.connect_button_clicked(move |_| u.fix_include());
    let u = ui.clone();
    ui.win.connect_close_request(move |_| u.on_close());

    let a = gio::SimpleAction::new("import", None);
    let u = ui.clone();
    a.connect_activate(move |_, _| u.select("import"));
    ui.win.add_action(&a);
    let a = gio::SimpleAction::new("folder", None);
    let u = ui.clone();
    a.connect_activate(move |_, _| {
        let f = gio::File::for_path(&u.store.borrow().root);
        gtk::FileLauncher::new(Some(&f)).launch(Some(&u.win), gio::Cancellable::NONE, |_| {});
    });
    ui.win.add_action(&a);
    let a = gio::SimpleAction::new_stateful("theme", Some(glib::VariantTy::STRING), &pref("theme").unwrap_or("auto".into()).to_variant());
    let u = ui.clone();
    a.connect_activate(move |a, v| {
        if let Some(v) = v {
            a.set_state(v);
            set_pref("theme", v.str().unwrap_or("auto"));
            u.theme.apply(&u.store.borrow());
        }
    });
    ui.win.add_action(&a);
    let a = gio::SimpleAction::new("save", None);
    let u = ui.clone();
    a.connect_activate(move |_, _| u.save());
    ui.win.add_action(&a);
    app.set_accels_for_action("win.save", &["<Ctrl>s"]);

    ui.theme.apply(&ui.store.borrow());
    ui.watch_files();
    ui.select(start);
    ui.refresh_state();
    ui.win.present();
    ui.startup_dialog();
    ui.start_helper();
    if !ui.store.borrow().dirty() {
        history::record(&ui.store.borrow(), &[]);
    }
    ui
}

impl Ui {
    // ---- Seiten ----
    pub fn select(&self, id: &str) {
        let row = self.nav_rows.borrow().get(id).map(|r| r.0.clone());
        self.nav.select_row(row.as_ref());
    }
    pub fn current(&self) -> &'static str {
        self.current.get()
    }
    fn filter_nav(&self, q: &str) {
        let q = q.to_lowercase();
        let hit = |id: &str, title: L| {
            q.is_empty()
                || l(title).to_lowercase().contains(&q)
                || spec::PAGES.iter().filter(|p| p.id == id).flat_map(|p| p.groups).any(|g| {
                    l(g.title).to_lowercase().contains(&q) || g.rows.iter().any(|r| l(r.title).to_lowercase().contains(&q) || r.path.contains(&q))
                })
                || match id {
                    "monitors" => t("resolution scale rotation refresh rate hz vrr position profile", "auflösung skalierung drehung bildwiederholrate hz vrr position profil").contains(&q),
                    "look" => t("font icon theme gtk qt dark light color scheme terminal", "schriftart icon design theme gtk qt dunkel hell farbschema terminal").contains(&q),
                    _ => false,
                }
        };
        for (id, title, _) in NAV.iter().flat_map(|g| g.1) {
            self.nav_rows.borrow()[id].0.set_visible(hit(id, *title));
        }
        let mut i = 0;
        while let Some(r) = self.nav.row_at_index(i) {
            if !r.is_selectable() {
                r.set_visible(q.is_empty());
            }
            i += 1;
        }
    }
    fn show_page(self: &U, id: &'static str) {
        if !self.pages.borrow().contains_key(id) {
            let w: gtk::Widget = match id {
                "monitors" => monitors::page(self),
                "keybinds" => lists::keybinds(self),
                "rules" => lists::rules(self),
                "workspaces" => lists::workspaces(self),
                "autostart" => lists::autostart(self),
                "env" => lists::env(self),
                "noctalia" => noctalia::page(self),
                "look" => look::page(self),
                "check" => tools::check_page(self),
                "history" => history::page(self),
                "import" => tools::import_page(self),
                _ => self.spec_page(id),
            };
            self.stack.add_named(&w, Some(id));
            self.pages.borrow_mut().insert(id, w);
        }
        self.stack.set_visible_child_name(id);
    }
    pub fn invalidate(&self, id: &str) {
        let w = self.pages.borrow_mut().remove(id);
        if let Some(w) = w {
            self.stack.remove(&w);
        }
    }
    /// Aktuelle Seite neu bauen und an derselben Stelle weiterscrollen.
    pub fn rebuild(self: &U, id: &'static str) {
        let u = self.clone();
        glib::idle_add_local_once(move || {
            let pos = u.pages.borrow().get(id).and_then(|w| scroller(w)).map(|s| s.vadjustment().value());
            u.invalidate(id);
            if u.current.get() != id {
                return;
            }
            u.show_page(id);
            let s = u.pages.borrow().get(id).and_then(|w| scroller(w));
            if let (Some(pos), Some(s)) = (pos.filter(|p| *p > 0.), s) {
                let mut tries = 0;
                glib::timeout_add_local(Duration::from_millis(15), move || {
                    tries += 1;
                    let a = s.vadjustment();
                    a.set_value(pos);
                    if (a.value() - pos).abs() < 1. || tries > 10 { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
                });
            }
        });
    }
    pub fn rebuild_all(self: &U) {
        let ids: Vec<_> = self.pages.borrow().keys().copied().collect();
        for id in ids {
            if id != self.current.get() {
                self.invalidate(id);
            }
        }
        self.rebuild(self.current.get());
    }
    pub fn toast(&self, s: &str) {
        self.toasts.add_toast(adw::Toast::builder().title(esc(s)).timeout(5).build());
    }

    // ---- sofort anwenden ----
    /// Meldung mit „Rückgängig“, sofort sichtbar. Nur die jüngste gilt: eine ältere würde neuere Änderungen überschreiben.
    pub fn toast_undo(&self, s: &str, f: impl Fn() + 'static) {
        let x = adw::Toast::builder().title(esc(s)).timeout(12).button_label(t("Undo", "Rückgängig")).priority(adw::ToastPriority::High).build();
        x.connect_button_clicked(move |_| f());
        if let Some(old) = self.undo.replace(Some(x.clone())) {
            old.dismiss();
        }
        self.toasts.add_toast(x);
    }
    pub fn act(self: &U, f: impl FnOnce(&mut Store)) {
        f(&mut self.store.borrow_mut());
        self.changed();
    }
    /// Wie act, meldet aber Dateien, in denen eine Einstellung stehen bleiben musste.
    pub fn act_files(self: &U, f: impl FnOnce(&mut Store) -> Vec<String>) {
        let left = f(&mut self.store.borrow_mut());
        if !left.is_empty() {
            self.toast(&format!("{} {}", t("Still set in a read-only file:", "Steht noch in einer schreibgeschützten Datei:"), left.join(", ")));
        }
        self.changed();
    }
    pub fn changed(self: &U) {
        let cur = self.current.get();
        let ids: Vec<_> = self.pages.borrow().keys().copied().filter(|i| *i != cur).collect();
        ids.into_iter().for_each(|i| self.invalidate(i));
        if let Some(id) = self.flush_id.take() {
            id.remove();
        }
        let u = self.clone();
        let id = glib::timeout_add_local_once(Duration::from_millis(300), move || {
            u.flush_id.take();
            u.flush();
        });
        self.flush_id.replace(Some(id));
        self.refresh_state();
    }
    pub fn flush(self: &U) -> bool {
        if let Some(id) = self.flush_id.take() {
            id.remove();
        }
        let r = self.store.borrow_mut().flush();
        if let Err(e) = &r {
            self.toast(&format!("{} {e}", t("Change reverted:", "Änderung zurückgenommen:")));
            self.rebuild_all();
        }
        self.theme.apply(&self.store.borrow());
        self.refresh_state();
        r.is_ok()
    }
    pub fn refresh_state(&self) {
        let st = self.store.borrow();
        let (text, btn) = match st.include_status() {
            Include::Missing => (
                format!("{} {}", tilde(&st.docs[st.managed].path), t("is not included in config.kdl yet, so changes there have no effect.", "ist in config.kdl noch nicht eingebunden, Änderungen dort wirken nicht.")),
                t("Include", "Einbinden"),
            ),
            Include::NotLast => (
                t("The settings file is not loaded last, other files can override your changes.", "Die Einstellungsdatei wird nicht als letzte geladen, andere Dateien können Änderungen überschreiben.").to_string(),
                t("Move to the end", "Ans Ende setzen"),
            ),
            _ => (String::new(), ""),
        };
        self.banner.set_title(&esc(&text));
        self.banner.set_button_label(Some(btn));
        self.banner.set_revealed(!text.is_empty());
        self.revealer.set_reveal_child(st.dirty());
        let busy = st.dirty() || self.trial.get();
        if !busy {
            self.edit.take();
        } else if self.edit.borrow().is_none() {
            self.edit.replace(profiles::lock("edit"));
        }
        for (id, (_, badge)) in self.nav_rows.borrow().iter() {
            let n = st.changes.iter().filter(|c| c.page == *id).count();
            badge.set_visible(n > 0);
            badge.set_label(&n.to_string());
        }
        self.pill.set_visible(!st.changes.is_empty());
        self.pill.set_label(&st.changes.len().to_string());
        let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).margin_top(10).margin_bottom(10).margin_start(12).margin_end(12).build();
        for Change { page, desc } in &st.changes {
            b.append(&gtk::Label::builder().label(format!("{}  ›  {desc}", page_title(page))).xalign(0.).build());
        }
        self.pill.set_popover(Some(&gtk::Popover::builder().child(&b).build()));
    }
    /// Endgültig übernehmen und als Version ablegen.
    pub fn commit(&self) {
        let notes: Vec<String> = self.store.borrow().changes.iter().map(|c| c.desc.clone()).filter(|d| !d.is_empty()).collect();
        self.store.borrow_mut().save();
        history::record(&self.store.borrow(), &notes);
        self.invalidate("history");
    }
    /// Wer Profile hat, braucht den Helfer, auch nach einem Umzug des Programms.
    fn start_helper(self: &U) {
        let root = self.store.borrow().root.clone();
        if profiles::Book::load(&root).0.is_empty() {
            return;
        }
        if !self.store.borrow().dirty() {
            let new = profiles::autostart(&mut self.store.borrow_mut(), true);
            if new && self.flush() {
                self.commit();
                self.refresh_state();
            }
        }
        if let Err(e) = profiles::start_helper() {
            eprintln!("{e}");
        }
    }
    pub fn fix_include(self: &U) {
        let was_dirty = self.store.borrow().dirty();
        let r = self.store.borrow_mut().add_include();
        match r {
            Err(e) => {
                let line = self.store.borrow().include_line();
                self.toast(&format!("{e}. {} {line}", t("Please add this as the last line yourself:", "Bitte selbst als letzte Zeile eintragen:")));
            }
            Ok(()) => {
                if self.flush() && !was_dirty {
                    self.commit();
                    self.toast(t("Done", "Erledigt"));
                }
                self.rebuild_all();
            }
        }
        self.refresh_state();
    }
    pub fn save(self: &U) {
        if !self.store.borrow().dirty() || !self.flush() {
            return;
        }
        self.commit();
        self.rebuild_all();
        self.refresh_state();
        self.toast(t("Saved", "Gespeichert"));
    }
    fn discard(self: &U) {
        if let Some(id) = self.flush_id.take() {
            id.remove();
        }
        let r = self.store.borrow_mut().discard();
        match r {
            Ok(()) => self.toast(t("Previous config restored", "Vorherige Config wiederhergestellt")),
            Err(e) => self.toast(&e),
        }
        self.mon.take();
        self.theme.apply(&self.store.borrow());
        self.rebuild_all();
        self.refresh_state();
    }
    pub fn need_clean(&self) -> bool {
        let d = self.store.borrow().dirty();
        if d {
            self.toast(t("Please save or discard your changes first", "Bitte erst Änderungen speichern oder verwerfen"));
        }
        !d
    }
    fn reload(self: &U) {
        if self.need_clean() {
            self.store.borrow_mut().load();
            self.mon.take();
            self.rebuild_all();
            self.refresh_state();
        }
    }
    /// Noctalia schreibt beim Themenwechsel noctalia.kdl und gtk-4.0/noctalia.css neu.
    fn watch_files(self: &U) {
        let root = self.store.borrow().root.clone();
        let pending = Rc::new(Cell::new(false));
        for d in [root.clone(), root.join("cfg"), config_home().join("gtk-4.0")] {
            let Ok(m) = gio::File::for_path(&d).monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) else { continue };
            let (u, p) = (self.clone(), pending.clone());
            m.connect_changed(move |_, _, _, _| {
                if p.replace(true) {
                    return;
                }
                let (u, p) = (u.clone(), p.clone());
                glib::timeout_add_local_once(Duration::from_millis(400), move || {
                    p.set(false);
                    if u.flush_id.borrow().is_some() {
                        return;
                    }
                    let new = u.store.borrow_mut().refresh_external();
                    u.theme.apply(&u.store.borrow());
                    if new {
                        u.rebuild_all();
                        u.refresh_state();
                    }
                });
            });
            self.monitors.borrow_mut().push(m);
        }
    }
    fn on_close(self: &U) -> glib::Propagation {
        if !self.store.borrow().dirty() {
            return glib::Propagation::Proceed;
        }
        let d = self.dialog(t("Keep changes?", "Änderungen behalten?"), t("They are already active but not saved yet.", "Sie sind schon aktiv, aber noch nicht gespeichert."),
            &[("cancel", t("Cancel", "Abbrechen")), ("discard", t("Discard", "Verwerfen")), ("save", t("Save", "Speichern"))]);
        d.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
        let u = self.clone();
        d.connect_response(None, move |_, r| {
            match r {
                "save" if u.flush() => u.commit(),
                "discard" => {
                    if let Err(e) = { let r = u.store.borrow_mut().discard(); r } {
                        return u.toast(&e);
                    }
                }
                _ => return,
            }
            u.win.destroy();
        });
        d.present(Some(&self.win));
        glib::Propagation::Stop
    }
    fn startup_dialog(self: &U) {
        let Some(p) = self.store.borrow().pending() else {
            let st = self.store.borrow();
            if let Some(d) = st.docs.iter().find(|d| d.error.is_some()) {
                self.toast(&format!("{}: {}", d.name(), d.error.as_ref().unwrap()));
            }
            return;
        };
        let d = self.dialog(t("Unsaved changes from last time", "Ungespeicherte Änderungen vom letzten Mal"),
            t("The app was closed before changes were saved. Keep them or restore the config from before?", "Die App wurde geschlossen, bevor gespeichert wurde. Änderungen behalten oder die Config von vorher wiederherstellen?"),
            &[("keep", t("Keep", "Behalten")), ("restore", t("Restore", "Wiederherstellen"))]);
        let u = self.clone();
        let p = RefCell::new(Some(p));
        d.connect_response(None, move |_, r| {
            if r == "restore" {
                let r = u.store.borrow_mut().restore_pending(p.take().unwrap_or_default());
                if let Err(e) = r {
                    u.toast(&e);
                }
                u.rebuild_all();
                u.refresh_state();
            } else {
                u.store.borrow().forget_pending();
            }
        });
        d.present(Some(&self.win));
    }

    // ---- Dialoge ----
    /// Erste Antwort = Abbrechen, letzte = hervorgehoben.
    pub fn dialog(&self, head: &str, body: &str, resp: &[(&str, &str)]) -> adw::AlertDialog {
        let d = adw::AlertDialog::new(Some(head), Some(body));
        for (id, label) in resp {
            d.add_response(id, label);
        }
        d.set_close_response(resp[0].0);
        if resp.len() > 1 {
            let last = resp[resp.len() - 1].0;
            d.set_default_response(Some(last));
            d.set_response_appearance(last, adw::ResponseAppearance::Suggested);
        }
        d
    }
    pub fn text_dialog(&self, head: &str, body: &str, text: &str, ok: impl Fn(String) + 'static) {
        let d = self.dialog(head, body, &[("cancel", t("Cancel", "Abbrechen")), ("ok", t("Apply", "Übernehmen"))]);
        let tv = gtk::TextView::builder().monospace(true).top_margin(8).bottom_margin(8).left_margin(8).right_margin(8).build();
        tv.buffer().set_text(text);
        let sw = gtk::ScrolledWindow::builder().child(&tv).min_content_height(240).min_content_width(440).css_classes(["card"]).build();
        d.set_extra_child(Some(&sw));
        d.connect_response(Some("ok"), move |_, _| {
            let b = tv.buffer();
            ok(b.text(&b.start_iter(), &b.end_iter(), false).into());
        });
        d.present(Some(&self.win));
    }

    // ---- Seiten aus der Tabelle ----
    fn spec_page(self: &U, id: &'static str) -> gtk::Widget {
        let pg = adw::PreferencesPage::new();
        for p in spec::PAGES.iter().filter(|p| p.id == id) {
            for g in p.groups {
                let grp = group(&pg, l(g.title), l(g.desc));
                for r in g.rows {
                    grp.add(&self.row(id, l(g.title), r));
                }
            }
        }
        pg.upcast()
    }
    pub fn row(self: &U, page: &'static str, grp: &str, r: &Row) -> gtk::Widget {
        let (title, sub, path) = (l(r.title), l(r.sub), r.path);
        let desc = if grp.is_empty() || grp == title { title.to_string() } else { format!("{grp}: {title}") };
        let st = self.store.borrow();
        let u = self.clone();
        match &r.kind {
            Kind::Flag | Kind::NotFlag | Kind::Section(_) => {
                let on = match r.kind {
                    Kind::Flag => st.flag(path),
                    Kind::NotFlag => !st.flag(path),
                    _ => st.section_on(path, matches!(r.kind, Kind::Section(true))),
                };
                let w = adw::SwitchRow::builder().title(esc(title)).subtitle(esc(sub)).active(on).build();
                let kind = match r.kind { Kind::Flag => 0, Kind::NotFlag => 1, _ => 2 };
                w.connect_active_notify(move |w| {
                    let on = w.is_active();
                    u.act_files(|s| match kind {
                        0 => s.set_flag(path, on, page, &desc),
                        1 => s.set_flag(path, !on, page, &desc),
                        _ => {
                            s.set_section(path, on, page, &desc);
                            vec![]
                        }
                    });
                });
                w.upcast()
            }
            Kind::Spin(lo, hi, step, digits, def) => {
                let (v, digits, lo) = (st.num(path, *def), *digits, *lo);
                let w = spin(title, sub, v, lo, *hi, *step, digits);
                w.connect_value_notify(move |w| {
                    let v = w.value();
                    // 0 bedeutet hier "nie ausblenden" und wird von niri als fehlender Eintrag erwartet.
                    if path == "cursor/hide-after-inactive-ms" && v == 0. {
                        return u.act_files(|s| s.remove(path, page, &desc));
                    }
                    let v = if digits == 0 || v.fract() == 0. && digits == 1 { Value::Int(v.round() as i64) } else { Value::Float((v * 1000.).round() / 1000.) };
                    u.act(|s| s.put(path, &[v], &[], page, &desc));
                });
                w.upcast()
            }
            Kind::Combo(opts) => {
                let opts: &'static [(&str, L)] = opts;
                let cur = st.text(path);
                let i = opts.iter().position(|o| o.0.eq_ignore_ascii_case(&cur)).unwrap_or(0);
                let names: Vec<&str> = opts.iter().map(|o| l(o.1)).collect();
                let w = combo(title, sub, &names, i);
                w.connect_selected_notify(move |w| {
                    let v = opts[w.selected() as usize].0;
                    u.act_files(|s| if v.is_empty() { s.remove(path, page, &desc) } else { s.set(path, v, page, &desc); vec![] });
                });
                w.upcast()
            }
            Kind::Text => {
                let w = adw::EntryRow::builder().title(esc(&if sub.is_empty() { title.to_string() } else { format!("{title} ({sub})") })).text(st.text(path)).show_apply_button(true).build();
                w.connect_apply(move |w| {
                    let v = w.text().trim().to_string();
                    u.act_files(|s| match (path, v.is_empty()) {
                        ("screenshot-path", true) => { s.put(path, &[Value::Null], &[], page, &desc); vec![] }
                        (_, true) => s.remove(path, page, &desc),
                        _ => { s.set(path, v, page, &desc); vec![] }
                    });
                });
                w.upcast()
            }
            Kind::Color(def) => {
                let cur = st.text(path);
                let w = adw::ActionRow::builder().title(esc(title)).subtitle(esc(sub)).build();
                let rgba = gdk::RGBA::parse(if cur.is_empty() { def } else { cur.as_str() }).or_else(|_| gdk::RGBA::parse(*def)).unwrap();
                let b = gtk::ColorDialogButton::builder().dialog(&gtk::ColorDialog::builder().with_alpha(true).build()).valign(gtk::Align::Center).rgba(&rgba).build();
                b.connect_rgba_notify(move |b| u.act(|s| s.set(path, hex(&b.rgba()), page, &desc)));
                w.add_suffix(&b);
                w.upcast()
            }
            Kind::Sizes => {
                let cur: Vec<String> = st.find(path).map(|l| l.node.kids().map(|c| if c.name == "fixed" { format!("{}px", c.arg_text()) } else { c.arg_text() }).collect()).unwrap_or_default();
                let w = adw::EntryRow::builder().title(esc(title)).text(cur.join(" ")).show_apply_button(true).build();
                w.connect_apply(move |w| match sizes(&w.text()) {
                    Ok(v) if v.is_empty() => u.act_files(|s| s.remove(path, page, &desc)),
                    Ok(v) if path.ends_with("column-width") && v.len() > 1 => u.toast(t("Only one value is possible here", "Hier ist nur ein Wert möglich")),
                    Ok(v) => u.act(|s| s.set_block(path, v, page, &desc)),
                    Err(e) => u.toast(&format!("{} {e}", t("Not a valid size:", "Keine gültige Größe:"))),
                });
                w.upcast()
            }
            Kind::CursorTheme => {
                let mut names = tools::cursor_themes();
                let cur = st.text(path);
                let cur = if cur.is_empty() { "default".to_string() } else { cur };
                if !names.contains(&cur) {
                    names.insert(0, cur.clone());
                }
                let i = names.iter().position(|n| *n == cur).unwrap_or(0);
                let w = combo(title, sub, &names.iter().map(String::as_str).collect::<Vec<_>>(), i);
                w.connect_selected_notify(move |w| {
                    let v = names[w.selected() as usize].clone();
                    u.act(|s| s.set(path, v, page, &desc));
                });
                w.upcast()
            }
        }
    }
    /// Einzelne Zeile aus der Tabelle auch auf einer anderen Seite verwenden.
    pub fn simple(self: &U, page: &'static str, title: L, sub: L, path: &'static str, kind: Kind) -> gtk::Widget {
        self.row(page, "", &Row { title, sub, path, kind })
    }
}

fn sizes(s: &str) -> Result<Vec<String>, String> {
    s.replace(';', " ").split_whitespace().map(|w| {
        let bad = || w.to_string();
        if let Some(p) = w.strip_suffix("px") {
            return p.parse::<i64>().ok().filter(|v| *v > 0).map(|v| format!("fixed {v}")).ok_or_else(bad);
        }
        let v = match w.strip_suffix('%') {
            Some(p) => p.replace(',', ".").parse::<f64>().map(|v| v / 100.),
            None => w.replace(',', ".").parse::<f64>(),
        };
        v.ok().filter(|v| *v > 0. && *v <= 10.).map(|v| format!("proportion {}", Value::Float(v).token())).ok_or_else(bad)
    }).collect()
}
pub fn hex(c: &gdk::RGBA) -> String {
    let b = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let s = format!("#{:02x}{:02x}{:02x}", b(c.red()), b(c.green()), b(c.blue()));
    if b(c.alpha()) == 255 { s } else { format!("{s}{:02x}", b(c.alpha())) }
}
fn scroller(w: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
    if let Some(s) = w.downcast_ref::<gtk::ScrolledWindow>() {
        return Some(s.clone());
    }
    let mut c = w.first_child();
    while let Some(x) = c {
        if let Some(s) = scroller(&x) {
            return Some(s);
        }
        c = x.next_sibling();
    }
    None
}

// ---- Bausteine ----
pub fn group(pg: &adw::PreferencesPage, title: &str, desc: &str) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::new();
    g.set_title(&esc(title));
    if !desc.is_empty() {
        g.set_description(Some(&esc(desc)));
    }
    pg.add(&g);
    g
}
pub fn spin(title: &str, sub: &str, v: f64, lo: f64, hi: f64, step: f64, digits: u32) -> adw::SpinRow {
    let a = gtk::Adjustment::new(v, lo.min(v), hi.max(v), step, step * 5., 0.);
    let w = adw::SpinRow::new(Some(&a), 0., digits);
    w.set_title(&esc(title));
    w.set_subtitle(&esc(sub));
    plus_minus(w.upcast_ref());
    w
}
/// Plus und Minus als Text: manche Symbolthemen (Tela) zeigen mit älterem GTK leere Knöpfe.
fn plus_minus(w: &gtk::Widget) {
    let mut c = w.first_child();
    while let Some(x) = c {
        if let Some(b) = x.downcast_ref::<gtk::Button>() {
            let l = match b.icon_name().as_deref() {
                Some("value-increase-symbolic") => "+",
                Some("value-decrease-symbolic") => "\u{2212}",
                _ => "",
            };
            if !l.is_empty() {
                b.set_child(Some(&gtk::Label::builder().label(l).css_classes(["plus-minus"]).build()));
            }
        }
        plus_minus(&x);
        c = x.next_sibling();
    }
}
pub fn combo(title: &str, sub: &str, items: &[&str], sel: usize) -> adw::ComboRow {
    adw::ComboRow::builder().title(esc(title)).subtitle(esc(sub)).model(&gtk::StringList::new(items)).selected(sel as u32).build()
}
pub fn info_row(title: &str, sub: &str) -> adw::ActionRow {
    adw::ActionRow::builder().title(esc(title)).subtitle(esc(sub)).build()
}
pub fn icon_btn(icon: &str, tip: &str, f: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tip).valign(gtk::Align::Center).css_classes(["flat"]).build();
    b.connect_clicked(move |_| f());
    b
}
pub fn text_btn(label: &str, suggested: bool, f: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().label(label).valign(gtk::Align::Center).build();
    if suggested {
        b.add_css_class("suggested-action");
    }
    b.connect_clicked(move |_| f());
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn size_list() {
        assert_eq!(sizes("0.5 66,7% 800px").unwrap(), ["proportion 0.5", "proportion 0.667", "fixed 800"]);
        assert!(sizes("abc").is_err() && sizes("-5px").is_err());
        assert!(sizes(" ").unwrap().is_empty());
    }
    #[test]
    fn colors() {
        assert_eq!(hex(&gdk::RGBA::parse("#12345678").unwrap()), "#12345678");
        assert_eq!(hex(&gdk::RGBA::parse("#abc").unwrap()), "#aabbcc");
    }
    #[test]
    fn every_spec_page_is_reachable() {
        for p in spec::PAGES {
            assert!(!page_title(p.id).is_empty(), "{}", p.id);
        }
    }
}

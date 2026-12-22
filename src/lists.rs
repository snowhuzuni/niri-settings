//! Seiten mit Listen: Tastenkürzel, Fensterregeln, Arbeitsflächen, Autostart, Umgebungsvariablen.
use crate::i18n::t;
use crate::kdl::{self, Node, Value};
use crate::store::Loc;
use crate::ui::{U, combo, esc, group, icon_btn, info_row, spin, text_btn};
use crate::ipc;
use adw::prelude::*;
use gtk::{gdk, glib};
use std::collections::HashMap;
use std::rc::Rc;

/// Bearbeiten/Löschen nur, wenn die Datei änderbar ist; Herkunft im Untertitel.
fn entry_row(ui: &U, l: &Loc, title: &str, sub: &str) -> adw::ActionRow {
    let st = ui.store.borrow();
    let from = if st.foreign(l.doc) { format!("{sub}   —   {}", st.docs[l.doc].name()) } else { sub.to_string() };
    info_row(title, from.trim_start_matches("   —   "))
}
fn delete_btn(ui: &U, page: &'static str, l: &Loc, desc: String) -> gtk::Button {
    let (u, doc, start, name) = (ui.clone(), l.doc, l.node.start, l.node.name.clone());
    let b = icon_btn("user-trash-symbolic", t("Delete", "Löschen"), move || {
        if let Some(l) = { let s = u.store.borrow(); s.at(doc, start) }.filter(|l| l.node.name == name) {
            u.act(|s| s.delete(l.doc, &l.node, page, &desc));
            u.rebuild(page);
        }
    });
    b.set_sensitive(ui.store.borrow().modifiable(l.doc));
    b
}

// ---------------------------------------------------------------- Tastenkürzel
/// Häufige Aktionen für die Auswahl im Dialog
const ACTIONS: &[(&str, &str, &str)] = &[
    ("spawn \"ghostty\"", "Start program", "Programm starten"),
    ("spawn-sh \"noctalia msg panel-toggle launcher\"", "Shell command", "Shell-Befehl"),
    ("close-window", "Close window", "Fenster schließen"),
    ("fullscreen-window", "Fullscreen", "Vollbild"),
    ("maximize-column", "Maximize column", "Spalte maximieren"),
    ("maximize-window-to-edges", "Maximize window", "Fenster maximieren"),
    ("toggle-window-floating", "Toggle floating", "Schwebend umschalten"),
    ("switch-focus-between-floating-and-tiling", "Focus floating/tiled windows", "Fokus schwebend/gekachelt"),
    ("focus-column-left", "Focus left", "Fokus nach links"),
    ("focus-column-right", "Focus right", "Fokus nach rechts"),
    ("focus-window-up", "Focus up", "Fokus nach oben"),
    ("focus-window-down", "Focus down", "Fokus nach unten"),
    ("move-column-left", "Move column left", "Spalte nach links"),
    ("move-column-right", "Move column right", "Spalte nach rechts"),
    ("move-window-up", "Move window up", "Fenster nach oben"),
    ("move-window-down", "Move window down", "Fenster nach unten"),
    ("consume-or-expel-window-left", "Into/out of column, left", "In/aus Spalte links"),
    ("consume-or-expel-window-right", "Into/out of column, right", "In/aus Spalte rechts"),
    ("toggle-column-tabbed-display", "Show column as tabs", "Spalte als Tabs"),
    ("center-column", "Center column", "Spalte zentrieren"),
    ("switch-preset-column-width", "Next column width", "Nächste Spaltenbreite"),
    ("switch-preset-window-height", "Next window height", "Nächste Fensterhöhe"),
    ("set-column-width \"+10%\"", "Wider", "Breiter"),
    ("set-column-width \"-10%\"", "Narrower", "Schmaler"),
    ("set-window-height \"+10%\"", "Taller", "Höher"),
    ("set-window-height \"-10%\"", "Shorter", "Niedriger"),
    ("expand-column-to-available-width", "Fill free width", "Freie Breite füllen"),
    ("focus-workspace 1", "Go to workspace 1", "Zu Arbeitsfläche 1"),
    ("focus-workspace-up", "Workspace up", "Arbeitsfläche hoch"),
    ("focus-workspace-down", "Workspace down", "Arbeitsfläche runter"),
    ("focus-workspace-previous", "Previous workspace", "Vorherige Arbeitsfläche"),
    ("move-column-to-workspace 1", "Move column to workspace 1", "Spalte zu Arbeitsfläche 1"),
    ("focus-monitor-left", "Focus left screen", "Linker Bildschirm"),
    ("focus-monitor-right", "Focus right screen", "Rechter Bildschirm"),
    ("move-column-to-monitor-left", "Move column to left screen", "Spalte auf linken Bildschirm"),
    ("move-column-to-monitor-right", "Move column to right screen", "Spalte auf rechten Bildschirm"),
    ("toggle-overview", "Overview", "Übersicht"),
    ("show-hotkey-overlay", "Show shortcuts", "Kürzel anzeigen"),
    ("screenshot", "Screenshot selection", "Screenshot mit Auswahl"),
    ("screenshot-screen", "Screenshot of the screen", "Screenshot vom Bildschirm"),
    ("screenshot-window", "Screenshot of the window", "Screenshot vom Fenster"),
    ("power-off-monitors", "Turn screens off", "Bildschirme ausschalten"),
    ("suspend", "Suspend", "Bereitschaft"),
    ("quit", "Quit niri", "niri beenden"),
];

/// Vergleichbare Form: Reihenfolge und Schreibweise der Zusatztasten sind egal.
pub fn bind_key(k: &str) -> String {
    let mut p: Vec<String> = k.split('+').map(|x| match x.to_lowercase().as_str() {
        "control" => "ctrl".into(),
        "super" | "win" => "mod".into(),
        "iso_level3_shift" => "mod5".into(),
        x => x.to_string(),
    }).collect();
    let key = p.pop().unwrap_or_default();
    p.sort();
    p.push(key);
    p.join("+")
}
pub fn binds(ui: &U) -> Vec<Loc> {
    let st = ui.store.borrow();
    st.tops(&["binds"]).into_iter().flat_map(|l| l.node.kids().map(|n| Loc { doc: l.doc, node: n.clone() }).collect::<Vec<_>>()).collect()
}
pub fn action_text(ui: &U, l: &Loc) -> String {
    ui.store.borrow().body_text(l).lines().map(|x| x.trim().trim_end_matches(';').to_string()).collect::<Vec<_>>().join("; ")
}
fn action_name(a: &str) -> Option<&'static str> {
    ACTIONS.iter().skip(2).find(|x| x.0 == a).map(|x| t(x.1, x.2))
}
/// Taste gibt es auf dieser Tastatur nur zusammen mit Umschalt/AltGr: niri löst das Kürzel dann nie aus.
pub fn unreachable(key: &str) -> bool {
    let name = key.rsplit('+').next().unwrap_or("");
    if name.starts_with("XF86") || name.contains("Scroll") || name.starts_with("Mouse") || name.starts_with("Touchpad") {
        return false;
    }
    let Some(k) = gdk::Key::from_name(name).or_else(|| gdk::Key::from_name(name.to_lowercase())) else { return false };
    let Some(d) = gdk::Display::default() else { return false };
    let find = |k: gdk::Key| d.map_keyval(k.to_lower()).map(|v| v.iter().map(|x| x.level()).collect::<Vec<_>>());
    find(k).is_some_and(|v| !v.is_empty() && !v.contains(&0))
}

pub fn keybinds(ui: &U) -> gtk::Widget {
    const PG: &str = "keybinds";
    let pg = adw::PreferencesPage::new();
    let search = gtk::SearchEntry::builder().placeholder_text(t("Filter by key or action…", "Nach Taste oder Aktion filtern …")).build();
    group(&pg, "", "").add(&search);
    let g = group(&pg, t("Key bindings", "Tastenkürzel"), "");
    let u = ui.clone();
    g.set_header_suffix(Some(&text_btn(t("Add", "Hinzufügen"), true, move || bind_dialog(&u, None))));
    let all = binds(ui);
    let last: HashMap<String, usize> = all.iter().enumerate().map(|(i, l)| (bind_key(&l.node.name), i)).collect();
    let mut rows = vec![];
    for (i, l) in all.iter().enumerate() {
        let act = action_text(ui, l);
        let nice = l.node.prop("hotkey-overlay-title").filter(|v| **v != Value::Null).map(|v| v.text()).or(action_name(&act).map(String::from));
        let mut sub = nice.map_or(act.clone(), |n| format!("{n}   ({act})"));
        let over = last[&bind_key(&l.node.name)] != i;
        if over {
            sub = format!("{} · {sub}", t("overridden below", "wird weiter unten überschrieben"));
        } else if unreachable(&l.node.name) {
            sub = format!("⚠ {} · {sub}", t("needs Shift/AltGr on your keyboard, never triggers", "auf deiner Tastatur nur mit Umschalt/AltGr, löst nie aus"));
        }
        let r = entry_row(ui, l, &l.node.name, &sub);
        r.set_subtitle_lines(2);
        if over {
            r.add_css_class("dim-label");
        }
        let (u, doc, start) = (ui.clone(), l.doc, l.node.start);
        let e = icon_btn("document-edit-symbolic", t("Edit", "Bearbeiten"), move || {
            let l = u.store.borrow().at(doc, start);
            bind_dialog(&u, l);
        });
        e.set_sensitive(ui.store.borrow().modifiable(l.doc));
        r.add_suffix(&e);
        r.add_suffix(&delete_btn(ui, PG, l, format!("− {}", l.node.name)));
        g.add(&r);
        rows.push((r, format!("{} {sub}", l.node.name).to_lowercase()));
    }
    if all.is_empty() {
        g.add(&info_row(t("No key bindings yet", "Noch keine Tastenkürzel"), ""));
    }
    search.connect_search_changed(move |e| {
        let q = e.text().to_lowercase();
        rows.iter().for_each(|(r, s)| r.set_visible(q.split_whitespace().all(|w| s.contains(w))));
    });
    pg.upcast()
}

fn bind_dialog(ui: &U, cur: Option<Loc>) {
    let d = ui.dialog(if cur.is_some() { t("Edit key binding", "Tastenkürzel bearbeiten") } else { t("New key binding", "Neues Tastenkürzel") }, "",
        &[("cancel", t("Cancel", "Abbrechen")), ("ok", t("Apply", "Übernehmen"))]);
    let g = adw::PreferencesGroup::new();
    let key = adw::EntryRow::builder().title(t("Keys", "Tasten")).text(cur.as_ref().map_or("Mod+", |l| &l.node.name)).build();
    let rec = gtk::ToggleButton::builder().label(t("Record", "Aufnehmen")).valign(gtk::Align::Center).css_classes(["flat"]).build();
    key.add_suffix(&rec);
    let mut names = vec![t("Choose…", "Auswählen …")];
    names.extend(ACTIONS.iter().map(|a| t(a.1, a.2)));
    let pick = combo(t("Common actions", "Häufige Aktionen"), "", &names, 0);
    let act = adw::EntryRow::builder().title(t("Action", "Aktion")).text(cur.as_ref().map(|l| action_text(ui, l)).unwrap_or_default()).build();
    let a2 = act.clone();
    pick.connect_selected_notify(move |p| {
        if let Some(a) = (p.selected() as usize).checked_sub(1).and_then(|i| ACTIONS.get(i)) {
            a2.set_text(a.0);
        }
    });
    let warn = gtk::Label::builder().wrap(true).xalign(0.).margin_top(8).css_classes(["dim-label"]).build();
    g.add(&key);
    g.add(&pick);
    g.add(&act);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.append(&g);
    b.append(&warn);
    d.set_extra_child(Some(&b));

    // Warnen, wenn die Taste schon belegt ist
    let used: Vec<(String, String, Option<usize>)> = binds(ui).iter().map(|l| (bind_key(&l.node.name), action_text(ui, l), Some(l.node.start))).collect();
    let own = cur.as_ref().map(|l| l.node.start);
    let (dd, a2) = (d.clone(), act.clone());
    let check = Rc::new(move |k: &str| {
        let k = k.trim();
        let hit = used.iter().find(|u| u.0 == bind_key(k) && u.2 != own);
        warn.set_label(&match hit {
            Some(h) => format!("{} {}", t("Already used, will be replaced:", "Schon belegt, wird ersetzt:"), h.1),
            None if unreachable(k) => t("This key needs Shift or AltGr on your keyboard and would never trigger.", "Diese Taste braucht auf deiner Tastatur Umschalt oder AltGr und würde nie auslösen.").into(),
            None => String::new(),
        });
        dd.set_response_enabled("ok", !k.is_empty() && !k.ends_with('+') && !a2.text().trim().is_empty());
    });
    let (c, k2) = (check.clone(), key.clone());
    act.connect_changed(move |_| c(&k2.text()));
    let c = check.clone();
    key.connect_changed(move |k| c(&k.text()));
    check(&key.text());

    // Aufnehmen: Systemkürzel solange an die App weitergeben
    let top = ui.win.surface().and_then(|s| s.downcast::<gdk::Toplevel>().ok());
    let tp = top.clone();
    rec.connect_toggled(move |r| {
        if let Some(tp) = &tp {
            if r.is_active() { tp.inhibit_system_shortcuts(None::<&gdk::Event>) } else { tp.restore_system_shortcuts() }
        }
        r.set_label(if r.is_active() { t("Press keys…", "Tasten drücken …") } else { t("Record", "Aufnehmen") });
    });
    let ctl = gtk::EventControllerKey::new();
    ctl.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (r2, k2) = (rec.clone(), key.clone());
    ctl.connect_key_pressed(move |c, kv, code, mods| {
        if !r2.is_active() {
            return glib::Propagation::Proceed;
        }
        let group = c.group();
        // Grundzeichen der Taste ohne Umschalt, so vergleicht auch niri.
        let base = gdk::Display::default()
            .and_then(|d| d.map_keycode(code))
            .and_then(|v| v.into_iter().find(|(k, _)| k.level() == 0 && k.group() as u32 == group).map(|x| x.1))
            .unwrap_or(kv);
        let Some(name) = base.name() else { return glib::Propagation::Stop };
        if ["Shift", "Control", "Alt", "Super", "Meta", "Hyper", "ISO_Level", "Caps_Lock", "Num_Lock"].iter().any(|p| name.starts_with(p)) {
            return glib::Propagation::Stop;
        }
        use gdk::ModifierType as M;
        let mut s = String::new();
        for (m, n) in [(M::SUPER_MASK, "Mod+"), (M::CONTROL_MASK, "Ctrl+"), (M::ALT_MASK, "Alt+"), (M::SHIFT_MASK, "Shift+")] {
            if mods.contains(m) {
                s += n;
            }
        }
        s += &if name.chars().count() == 1 { name.to_uppercase() } else { name.to_string() };
        k2.set_text(&s);
        r2.set_active(false);
        glib::Propagation::Stop
    });
    d.add_controller(ctl);

    let u = ui.clone();
    d.connect_response(None, move |_, r| {
        if let Some(tp) = &top {
            tp.restore_system_shortcuts();
        }
        if r != "ok" {
            return;
        }
        let (k, a) = (key.text().trim().to_string(), act.text().trim().trim_end_matches(';').to_string());
        // Aktion muss sich lesen lassen, sonst zerstört sie den Abschnitt.
        if kdl::parse(&a).map_or(true, |n| n.len() != 1) {
            return u.toast(t("The action is not valid", "Die Aktion ist ungültig"));
        }
        u.act(|s| set_bind(s, cur.as_ref(), &k, &a, "keybinds"));
        u.rebuild("keybinds");
    });
    d.present(Some(&ui.win));
}
/// Kürzel setzen; andere Einträge mit derselben Taste in änderbaren Dateien werden ersetzt.
pub fn set_bind(s: &mut crate::store::Store, cur: Option<&Loc>, key: &str, action: &str, page: &'static str) {
    let own = cur.map(|l| (l.doc, l.node.start));
    let find = |s: &crate::store::Store, skip: Option<(usize, usize)>| {
        s.tops(&["binds"]).into_iter().flat_map(|l| l.node.kids().map(|n| Loc { doc: l.doc, node: n.clone() }).collect::<Vec<_>>())
            .filter(|l| bind_key(&l.node.name) == bind_key(key) && Some((l.doc, l.node.start)) != skip && s.modifiable(l.doc)).last()
    };
    match cur {
        Some(l) => {
            s.rewrite_bind(l, key, action, page, key);
            // Position des bearbeiteten Eintrags bleibt gleich, solange davor nichts gelöscht wird.
            let mut own = own.unwrap();
            while let Some(o) = find(s, Some(own)) {
                let before = s.docs[o.doc].text.len();
                s.delete(o.doc, &o.node, page, key);
                if o.doc == own.0 && o.node.start < own.1 {
                    own.1 -= before - s.docs[o.doc].text.len();
                }
            }
        }
        None => match find(s, None) {
            Some(o) => s.rewrite_bind(&o, key, action, page, key),
            None => s.add_child("binds", &format!("{} {{ {action}; }}", crate::store::head(key, &[], &[])), page, key),
        },
    }
}

// ---------------------------------------------------------------- Regeln
fn rule_summary(n: &Node) -> (String, String) {
    let props = |m: &Node| m.props.iter().map(|(k, v)| format!("{k}: {}", v.value.text())).collect::<Vec<_>>().join(", ");
    let m: Vec<String> = n.kids_named("match").map(props).collect();
    let mut rest: Vec<String> = n.kids().filter(|c| c.name != "match" && c.name != "exclude")
        .map(|c| format!("{} {}", c.name, c.args.iter().map(|a| a.value.text()).collect::<Vec<_>>().join(" ")).trim().to_string()).collect();
    rest.extend(n.kids_named("exclude").map(|e| format!("{} {}", t("except", "außer"), props(e))));
    (if m.is_empty() { t("All", "Alle").into() } else { m.join("  |  ") }, rest.join(" · "))
}
pub fn rules(ui: &U) -> gtk::Widget {
    const PG: &str = "rules";
    let pg = adw::PreferencesPage::new();
    let n = ui.store.borrow().movable_rules().len();
    if n > 0 {
        let r = info_row(t("Collect rules in one file", "Regeln in einer Datei sammeln"), &format!("{n} {}", t("rule(s) are in other files. Order and effect stay the same.", "Regel(n) stehen in anderen Dateien. Reihenfolge und Wirkung bleiben gleich.")));
        let u = ui.clone();
        r.add_suffix(&text_btn(t("Move", "Verschieben"), false, move || {
            let n = { let n = u.store.borrow_mut().move_rules(); n };
            if n == 0 {
                return u.toast(t("Include the settings file first (see above)", "Erst die Einstellungsdatei einbinden (siehe oben)"));
            }
            u.changed();
            u.rebuild(PG);
        }));
        group(&pg, "", "").add(&r);
    }
    for (kind, title, desc, tmpl) in [
        ("window-rule", t("Window rules", "Fensterregeln"), "", "match app-id=\"^firefox$\"\nopen-floating true"),
        ("layer-rule", t("Layer rules", "Regeln für Leisten und Menüs"), "", "match namespace=\"^notifications$\"\nblock-out-from \"screencast\""),
    ] {
        let g = group(&pg, title, desc);
        let u = ui.clone();
        g.set_header_suffix(Some(&text_btn(t("Add", "Hinzufügen"), true, move || {
            if kind == "window-rule" {
                return rule_dialog(&u);
            }
            let u2 = u.clone();
            u.text_dialog(title, t("One property per line.", "Eine Eigenschaft pro Zeile."), tmpl, move |x| {
                u2.act(|s| s.add_top(kind, &[], Some(&x), PG, "+ layer-rule"));
                u2.rebuild(PG);
            });
        })));
        let list = ui.store.borrow().tops(&[kind]);
        for l in &list {
            let (a, b) = rule_summary(&l.node);
            let r = entry_row(ui, l, &a, &b);
            r.set_subtitle_lines(3);
            let (u, doc, start) = (ui.clone(), l.doc, l.node.start);
            let e = icon_btn("document-edit-symbolic", t("Edit", "Bearbeiten"), move || {
                let Some(l) = u.store.borrow().at(doc, start) else { return };
                let body = u.store.borrow().body_text(&l);
                let u2 = u.clone();
                u.text_dialog(title, t("One property per line.", "Eine Eigenschaft pro Zeile."), &body, move |x| {
                    u2.act(|s| s.set_body(&l, &x, PG, kind));
                    u2.rebuild(PG);
                });
            });
            e.set_sensitive(ui.store.borrow().modifiable(l.doc));
            r.add_suffix(&e);
            r.add_suffix(&delete_btn(ui, PG, l, format!("− {a}")));
            g.add(&r);
        }
        if list.is_empty() {
            g.add(&info_row(t("No rules yet", "Noch keine Regeln"), ""));
        }
    }
    pg.upcast()
}
fn rule_dialog(ui: &U) {
    let d = ui.dialog(t("New window rule", "Neue Fensterregel"), "", &[("cancel", t("Cancel", "Abbrechen")), ("ok", t("Add", "Hinzufügen"))]);
    let g = adw::PreferencesGroup::new();
    let wins = ipc::windows();
    let mut names = vec![t("Choose…", "Auswählen …").to_string()];
    names.extend(wins.iter().map(|w| format!("{} – {}", w.0, w.1.chars().take(40).collect::<String>())));
    let pick = combo(t("Open window", "Offenes Fenster"), "", &names.iter().map(String::as_str).collect::<Vec<_>>(), 0);
    let app = adw::EntryRow::builder().title(t("Program (app-id)", "Programm (app-id)")).build();
    let ttl = adw::EntryRow::builder().title(t("Title contains (optional)", "Titel enthält (optional)")).build();
    let a2 = app.clone();
    pick.connect_selected_notify(move |p| {
        if let Some(w) = (p.selected() as usize).checked_sub(1).and_then(|i| wins.get(i)) {
            a2.set_text(&w.0);
        }
    });
    let how = combo(t("Open as", "Öffnen als"), "", &[t("Default", "Standard"), t("Floating", "Schwebend"), t("Maximized", "Maximiert"), t("Fullscreen", "Vollbild")], 0);
    let mut outs = vec![t("Anywhere", "Egal").to_string()];
    outs.extend(ipc::outputs().unwrap_or_default().into_iter().map(|o| o.id.connector));
    let out = combo(t("On screen", "Auf Bildschirm"), "", &outs.iter().map(String::as_str).collect::<Vec<_>>(), 0);
    let width = spin(t("Width in %", "Breite in %"), t("0 = default", "0 = Standard"), 0., 0., 100., 5., 0);
    let op = spin(t("Opacity in %", "Deckkraft in %"), "", 100., 10., 100., 5., 0);
    let hide = adw::SwitchRow::builder().title(t("Hide in screen sharing", "Bei Bildschirmübertragung verbergen")).build();
    g.add(&pick);
    g.add(&app);
    g.add(&ttl);
    g.add(&how);
    g.add(&out);
    g.add(&width);
    g.add(&op);
    g.add(&hide);
    d.set_extra_child(Some(&gtk::ScrolledWindow::builder().child(&g).propagate_natural_height(true).max_content_height(460).hscrollbar_policy(gtk::PolicyType::Never).build()));
    d.set_response_enabled("ok", false);
    let dd = d.clone();
    app.connect_changed(move |a| dd.set_response_enabled("ok", !a.text().trim().is_empty()));
    let u = ui.clone();
    d.connect_response(Some("ok"), move |_, _| {
        let mut m = format!("match app-id={}", kdl::quote(&format!("^{}$", regex::escape(app.text().trim()))));
        if !ttl.text().trim().is_empty() {
            m += &format!(" title={}", kdl::quote(&regex::escape(ttl.text().trim())));
        }
        let mut v = vec![m];
        if let Some(h) = [None, Some("open-floating true"), Some("open-maximized true"), Some("open-fullscreen true")][how.selected() as usize] {
            v.push(h.into());
        }
        if out.selected() > 0 {
            v.push(format!("open-on-output {}", kdl::quote(&outs[out.selected() as usize])));
        }
        if width.value() > 0. {
            v.push(format!("default-column-width {{ proportion {}; }}", Value::Float(width.value() / 100.).token()));
        }
        if op.value() < 100. {
            v.push(format!("opacity {}", Value::Float(op.value() / 100.).token()));
        }
        if hide.is_active() {
            v.push("block-out-from \"screencast\"".into());
        }
        u.act(|s| s.add_top("window-rule", &[], Some(&v.join("\n")), "rules", &format!("+ {}", app.text())));
        u.rebuild("rules");
    });
    d.present(Some(&ui.win));
}

// ---------------------------------------------------------------- Arbeitsflächen
pub fn workspaces(ui: &U) -> gtk::Widget {
    const PG: &str = "workspaces";
    let pg = adw::PreferencesPage::new();
    let g = group(&pg, t("Named workspaces", "Benannte Arbeitsflächen"), t("They always exist, even without windows. Others are created by niri as needed.", "Sie sind immer da, auch ohne Fenster. Weitere legt niri bei Bedarf selbst an."));
    let outs: Vec<String> = ipc::outputs().unwrap_or_default().into_iter().map(|o| o.id.connector).collect();
    let list = ui.store.borrow().tops(&["workspace"]);
    for l in &list {
        let name = l.node.arg_text();
        let cur = l.node.child("open-on-output").map(|n| n.arg_text()).unwrap_or_default();
        let mut opts = vec![t("Any screen", "Beliebiger Bildschirm").to_string()];
        opts.extend(outs.clone());
        if !cur.is_empty() && !opts.contains(&cur) {
            opts.push(cur.clone());
        }
        let i = opts.iter().position(|o| *o == cur).unwrap_or(0);
        let r = combo(&name, "", &opts.iter().map(String::as_str).collect::<Vec<_>>(), i);
        r.set_sensitive(ui.store.borrow().modifiable(l.doc));
        let (u, doc, start) = (ui.clone(), l.doc, l.node.start);
        r.connect_selected_notify(move |w| {
            let Some(l) = u.store.borrow().at(doc, start) else { return };
            let v = &opts[w.selected() as usize];
            let mut body: Vec<String> = u.store.borrow().body_text(&l).lines().filter(|x| !x.trim_start().starts_with("open-on-output")).map(String::from).collect();
            if w.selected() > 0 {
                body.insert(0, format!("open-on-output {}", kdl::quote(v)));
            }
            u.act(|s| s.set_body(&l, &body.join("\n"), PG, &l.node.arg_text()));
            u.rebuild(PG);
        });
        r.add_suffix(&delete_btn(ui, PG, l, format!("− {name}")));
        g.add(&r);
    }
    let e = adw::EntryRow::builder().title(t("New workspace", "Neue Arbeitsfläche")).show_apply_button(true).build();
    let (u, names) = (ui.clone(), list.iter().map(|l| l.node.arg_text().to_lowercase()).collect::<Vec<_>>());
    e.connect_apply(move |e| {
        let n = e.text().trim().to_string();
        if n.is_empty() || names.contains(&n.to_lowercase()) {
            return u.toast(t("This name already exists", "Den Namen gibt es schon"));
        }
        u.act(|s| s.add_top("workspace", &[n.as_str().into()], None, PG, &format!("+ {n}")));
        u.rebuild(PG);
    });
    g.add(&e);
    pg.upcast()
}

// ---------------------------------------------------------------- Autostart
pub fn autostart(ui: &U) -> gtk::Widget {
    const PG: &str = "autostart";
    let pg = adw::PreferencesPage::new();
    let g = group(&pg, t("Started together with niri", "Startet zusammen mit niri"), t("Takes effect at the next login.", "Wirkt ab der nächsten Anmeldung."));
    let list = ui.store.borrow().tops(&["spawn-at-startup", "spawn-sh-at-startup"]);
    for l in &list {
        let sh = l.node.name.contains("-sh-");
        let args: Vec<String> = l.node.args.iter().map(|a| a.value.text()).collect();
        let text = if sh { args.join(" ") } else { shlex::try_join(args.iter().map(String::as_str)).unwrap_or_default() };
        let missing = !crate::transfer::missing_programs({ let mut v = vec![]; crate::transfer::commands(std::slice::from_ref(&l.node), "", &mut v); v }).is_empty();
        let mut title = if sh { t("Shell command", "Shell-Befehl") } else { t("Program", "Programm") }.to_string();
        if missing {
            title = format!("⚠ {title} – {}", t("not installed", "nicht installiert"));
        }
        let r = adw::EntryRow::builder().title(&title).text(&text).show_apply_button(true).build();
        let (u, doc, start) = (ui.clone(), l.doc, l.node.start);
        r.connect_apply(move |r| {
            let x = r.text().trim().to_string();
            let Some(args) = (if sh { Some(vec![x]) } else { shlex::split(&x) }).filter(|a| !a.is_empty() && !a[0].is_empty()) else {
                return u.toast(t("Empty command or open quotes", "Befehl leer oder Anführungszeichen offen"));
            };
            let Some(l) = u.store.borrow().at(doc, start) else { return };
            let v: Vec<Value> = args.iter().map(|a| a.as_str().into()).collect();
            u.act(|s| s.set_args(&l, &v, PG, &args[0]));
            u.rebuild(PG);
        });
        r.set_editable(ui.store.borrow().modifiable(l.doc));
        r.add_suffix(&delete_btn(ui, PG, l, format!("− {}", args.first().cloned().unwrap_or_default())));
        g.add(&r);
    }
    if list.is_empty() {
        g.add(&info_row(t("Nothing yet", "Noch nichts"), ""));
    }
    let g = group(&pg, t("Add", "Hinzufügen"), "");
    let shell = adw::SwitchRow::builder().title(t("Run in a shell", "In einer Shell ausführen")).subtitle(t("Needed for variables and pipes", "Nötig für Variablen und Pipes")).build();
    let e = adw::EntryRow::builder().title(t("Command, e.g. steam -silent", "Befehl, z. B. steam -silent")).show_apply_button(true).build();
    let (u, sh) = (ui.clone(), shell.clone());
    e.connect_apply(move |e| {
        let x = e.text().trim().to_string();
        let sh = sh.is_active();
        let Some(args) = (if sh { Some(vec![x]) } else { shlex::split(&x) }).filter(|a| !a.is_empty() && !a[0].is_empty()) else {
            return u.toast(t("Empty command or open quotes", "Befehl leer oder Anführungszeichen offen"));
        };
        let v: Vec<Value> = args.iter().map(|a| a.as_str().into()).collect();
        u.act(|s| s.add_top(if sh { "spawn-sh-at-startup" } else { "spawn-at-startup" }, &v, None, PG, &format!("+ {}", args[0])));
        u.rebuild(PG);
    });
    g.add(&e);
    g.add(&shell);
    pg.upcast()
}

// ---------------------------------------------------------------- Umgebungsvariablen
pub fn env(ui: &U) -> gtk::Widget {
    const PG: &str = "env";
    let pg = adw::PreferencesPage::new();
    let g = group(&pg, t("Environment variables", "Umgebungsvariablen"), t("For every program started by niri.", "Für jedes Programm, das niri startet."));
    let mut vars: Vec<(String, String)> = vec![];
    for l in ui.store.borrow().tops(&["environment"]) {
        for n in l.node.kids() {
            vars.retain(|v| v.0 != n.name);
            vars.push((n.name.clone(), if n.arg0() == Some(&Value::Null) { String::new() } else { n.arg_text() }));
        }
    }
    for (k, v) in &vars {
        let r = adw::EntryRow::builder().title(esc(k)).text(v).show_apply_button(true).build();
        let (u, p) = (ui.clone(), format!("environment/{k}"));
        let (k2, p2) = (k.clone(), p.clone());
        r.connect_apply(move |r| u.act(|s| s.set(&p2, r.text().to_string(), PG, &k2)));
        let (u, k) = (ui.clone(), k.clone());
        r.add_suffix(&icon_btn("user-trash-symbolic", t("Delete", "Löschen"), move || {
            u.act_files(|s| s.remove(&p, PG, &format!("− {k}")));
            u.rebuild(PG);
        }));
        g.add(&r);
    }
    let e = adw::EntryRow::builder().title(t("New: NAME=value", "Neu: NAME=Wert")).show_apply_button(true).build();
    let u = ui.clone();
    e.connect_apply(move |e| {
        let x = e.text().to_string();
        let Some((k, v)) = x.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())) else {
            return u.toast(t("Please write NAME=value", "Bitte NAME=Wert schreiben"));
        };
        if k.is_empty() || k.starts_with(|c: char| c.is_ascii_digit()) || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return u.toast(t("Invalid name", "Ungültiger Name"));
        }
        u.act(|s| s.set(&format!("environment/{k}"), v, PG, &k));
        u.rebuild(PG);
    });
    g.add(&e);
    pg.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    #[test]
    fn keys() {
        assert_eq!(bind_key("Shift+Mod+ESCAPE"), bind_key("Super+shift+Escape"));
        assert_ne!(bind_key("Mod+1"), bind_key("Mod+2"));
    }
    #[test]
    fn set_bind_replaces_conflicts_and_actions_are_valid() {
        let d = std::env::temp_dir().join(format!("ns-bind-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("niri")).unwrap();
        std::fs::write(d.join("niri/config.kdl"), "binds {\n    Mod+A { close-window; }\n    // Kommentar\n    Mod+B allow-when-locked=true { spawn \"x\"; }\n}\ninclude \"niri-settings.kdl\"\n").unwrap();
        std::fs::write(d.join("niri/niri-settings.kdl"), "").unwrap();
        let mut s = Store::with(d.join("niri"), true, d.join("j"));
        let all = |s: &Store| s.tops(&["binds"]).into_iter().flat_map(|l| l.node.kids().map(|n| Loc { doc: l.doc, node: n.clone() }).collect::<Vec<_>>()).collect::<Vec<_>>();
        let b = all(&s)[1].clone();
        set_bind(&mut s, Some(&b), "Mod+A", "spawn \"y\"", "keybinds");
        s.flush().unwrap();
        assert_eq!(all(&s).len(), 1);
        let txt = &s.docs[0].text;
        assert!(txt.contains("Mod+A allow-when-locked=true { spawn \"y\"; }") && txt.contains("// Kommentar"), "{txt}");
        for (i, a) in ACTIONS.iter().enumerate() {
            set_bind(&mut s, None, &format!("Mod+{}F{}", if i < 20 { "" } else { "Ctrl+" }, i % 20 + 1), a.0, "keybinds");
        }
        s.flush().unwrap();
        s.validate().unwrap();
    }
}

//! Bildschirme: Änderungen werden gesammelt, zusammen angewendet und ohne Bestätigung nach 15 s zurückgenommen.
use crate::geometry::{self as geo, Rect};
use crate::i18n::t;
use crate::ipc::{self, Mode, Output};
use crate::profiles::{self, Book, Profile};
use crate::store::Store;
use crate::theme;
use crate::ui::{U, Ui, combo, esc, group, icon_btn, info_row, spin, text_btn};
use adw::prelude::*;
use gtk::{cairo, gdk, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

const PG: &str = "monitors";

#[derive(Debug, Clone, PartialEq)]
pub enum ModeSel {
    Auto,
    Fixed(Mode),
    /// eigener Modus oder modeline aus der Config
    Custom(i32, i32),
}
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub on: bool,
    pub mode: ModeSel,
    pub scale: Option<f64>,
    pub transform: String,
    pub x: i32,
    pub y: i32,
    /// 0 aus, 1 an, 2 bei Bedarf
    pub vrr: u32,
    pub focus: bool,
}
#[derive(Clone)]
pub struct Mon {
    pub out: Output,
    pub orig: Draft,
    pub draft: Draft,
}
#[derive(Default)]
pub struct MonState {
    pub mons: Vec<Mon>,
    pub sel: usize,
    /// Anzeige nach einer Änderung auffrischen
    update: Option<Rc<dyn Fn()>>,
    polling: bool,
}

impl Draft {
    pub fn read(o: &Output, st: &Store) -> Draft {
        let n = st.output(&o.id).map(|l| l.node);
        let c = |k: &str| n.as_ref().and_then(|n| n.child(k)).cloned();
        let log = o.logical.as_ref();
        let live = o.current.map(|i| o.modes[i]);
        let mode = match (c("modeline"), c("mode")) {
            (Some(m), _) => {
                let d = |i: usize| m.args.get(i).and_then(|a| a.value.num()).unwrap_or(0.) as i32;
                ModeSel::Custom(d(1), d(5))
            }
            (_, Some(m)) => {
                let s = m.arg_text();
                let (wh, hz) = s.split_once('@').unwrap_or((&s, ""));
                let (w, h) = wh.split_once('x').map(|(a, b)| (a.parse().unwrap_or(0), b.parse().unwrap_or(0))).unwrap_or((0, 0));
                let hz = hz.parse::<f64>().ok().map(|v| (v * 1000.).round() as i64);
                let same = o.modes.iter().filter(|m| m.w == w && m.h == h && hz.is_none_or(|z| (m.hz - z).abs() <= 50));
                match same.max_by_key(|m| (hz.map(|z| -(m.hz - z).abs()), m.hz)) {
                    Some(m) if !c("mode").unwrap().prop("custom").is_some_and(|v| v.text() == "true") => ModeSel::Fixed(*m),
                    _ => ModeSel::Custom(w, h),
                }
            }
            _ => ModeSel::Auto,
        };
        let _ = live;
        let pos = c("position");
        let p = |k: &str| pos.as_ref().and_then(|p| p.prop(k)).and_then(|v| v.num()).map(|v| v as i32);
        Draft {
            on: c("off").is_none(),
            mode,
            scale: c("scale").and_then(|n| n.arg0().and_then(|v| v.num())),
            transform: c("transform").map(|n| n.arg_text()).unwrap_or("normal".into()),
            // Was niri gerade wirklich benutzt, geht vor.
            x: log.map(|l| l.x).or(p("x")).unwrap_or(0),
            y: log.map(|l| l.y).or(p("y")).unwrap_or(0),
            vrr: c("variable-refresh-rate").map_or(0, |n| if n.prop("on-demand").is_some_and(|v| v.text() == "true") { 2 } else { 1 }),
            focus: c("focus-at-startup").is_some(),
        }
    }
    pub fn pixels(&self, o: &Output) -> (i32, i32) {
        match self.mode {
            ModeSel::Fixed(m) => (m.w, m.h),
            ModeSel::Custom(w, h) if w > 0 && h > 0 => (w, h),
            _ => o.preferred().map_or_else(|| o.logical.as_ref().map_or((1920, 1080), |l| ((l.w as f64 * l.scale) as i32, (l.h as f64 * l.scale) as i32)), |m| (m.w, m.h)),
        }
    }
    pub fn eff_scale(&self, o: &Output) -> f64 {
        let (w, h) = self.pixels(o);
        self.scale.filter(|s| *s > 0.).unwrap_or_else(|| geo::guess_scale(o.phys, w, h))
    }
    pub fn rect(&self, o: &Output) -> Rect {
        let (w, h) = self.pixels(o);
        let (w, h) = geo::logical_size(w, h, self.eff_scale(o), &self.transform);
        Rect { x: self.x, y: self.y, w, h }
    }
}

impl MonState {
    pub fn load(&mut self, outs: Vec<Output>, st: &Store) {
        let keep = self.pending() && self.mons.len() == outs.len() && self.mons.iter().zip(&outs).all(|(m, o)| m.out.id == o.id && m.out.modes == o.modes);
        self.mons = outs
            .into_iter()
            .enumerate()
            .map(|(i, out)| {
                let orig = Draft::read(&out, st);
                let draft = if keep { self.mons[i].draft.clone() } else { orig.clone() };
                Mon { out, orig, draft }
            })
            .collect();
        // Vom Helfer abgeschaltet: steht nicht in der Config, gehört aber zur Einstellung.
        let outs: Vec<Output> = self.mons.iter().map(|m| m.out.clone()).collect();
        if let Some(p) = Book::load(&st.root).active(&outs) {
            for m in self.mons.iter_mut().filter(|m| m.out.internal() && p.laptop_off(&m.out.id)) {
                m.orig.on = false;
                if !keep {
                    m.draft.on = false;
                }
            }
        }
        self.sel = self.sel.min(self.mons.len().saturating_sub(1));
    }
    /// Überlappungen und Lücken beseitigen.
    pub fn settle(&mut self) {
        let v = self.rects();
        let mut r: Vec<Rect> = v.iter().map(|x| x.1).collect();
        let bad = r.iter().enumerate().any(|(a, p)| r.iter().enumerate().any(|(b, q)| a != b && p.overlaps(q)));
        if bad { geo::repair(&mut r) } else { geo::normalize(&mut r) }
        let v: Vec<_> = v.iter().zip(r).map(|(a, b)| (a.0, b)).collect();
        self.store_rects(&v);
    }
    fn laptop_off(&self) -> bool {
        self.mons.iter().any(|m| m.out.internal() && !m.draft.on) && self.mons.iter().any(|m| m.draft.on)
    }
    /// An/Aus der internen Bildschirme, die niri per Befehl gesagt werden müssen.
    fn internal(&self, f: impl Fn(&Mon) -> &Draft) -> Vec<(String, bool)> {
        self.mons.iter().filter(|m| m.out.internal()).map(|m| (m.out.id.connector.clone(), f(m).on)).collect()
    }
    pub fn pending(&self) -> bool {
        self.mons.iter().any(|m| m.draft != m.orig)
    }
    fn active(&self) -> Vec<usize> {
        (0..self.mons.len()).filter(|&i| self.mons[i].draft.on).collect()
    }
    pub fn rects(&self) -> Vec<(usize, Rect)> {
        self.active().into_iter().map(|i| (i, self.mons[i].draft.rect(&self.mons[i].out))).collect()
    }
    fn store_rects(&mut self, r: &[(usize, Rect)]) {
        for (i, r) in r {
            (self.mons[*i].draft.x, self.mons[*i].draft.y) = (r.x, r.y);
        }
    }
    /// Einstellung ändern, die die Größe beeinflusst: Nachbarn rücken nach.
    pub fn change(&mut self, i: usize, f: impl FnOnce(&mut Draft)) {
        let mut v = self.rects();
        f(&mut self.mons[i].draft);
        let new = self.mons[i].draft.rect(&self.mons[i].out);
        let mut r: Vec<Rect> = v.iter().map(|x| x.1).collect();
        match v.iter().position(|x| x.0 == i) {
            Some(k) if self.mons[i].draft.on => geo::resize(&mut r, k, new.w, new.h),
            Some(k) => {
                v.remove(k);
                r.remove(k);
                geo::repair(&mut r);
            }
            None if self.mons[i].draft.on => {
                // Wieder eingeschaltet: rechts anfügen.
                let x = r.iter().map(|r| r.x + r.w).max().unwrap_or(0);
                v.push((i, new));
                r.push(Rect { x, y: 0, ..new });
                geo::repair(&mut r);
            }
            None => {}
        }
        let v: Vec<_> = v.iter().zip(r).map(|(a, b)| (a.0, b)).collect();
        self.store_rects(&v);
    }
    /// Bildschirm an neue Stelle legen, nichts überlappt und nichts hängt in der Luft.
    pub fn drop_at(&mut self, i: usize, x: i32, y: i32) {
        let v = self.rects();
        let others: Vec<Rect> = v.iter().filter(|r| r.0 != i).map(|r| r.1).collect();
        let Some(me) = v.iter().find(|r| r.0 == i) else { return };
        let placed = geo::attach(Rect { x, y, ..me.1 }, &others);
        let mut r: Vec<Rect> = v.iter().map(|q| if q.0 == i { placed } else { q.1 }).collect();
        // Auch die übrigen können den Anschluss verloren haben.
        let loose = r.iter().enumerate().any(|(a, p)| r.len() > 1 && !r.iter().enumerate().any(|(b, q)| a != b && p.touches(q)));
        if loose { geo::repair(&mut r) } else { geo::normalize(&mut r) }
        let v: Vec<_> = v.iter().zip(r).map(|(a, b)| (a.0, b)).collect();
        self.store_rects(&v);
    }
    /// Alle eingeschalteten nebeneinander, Reihenfolge wie bisher von links nach rechts.
    pub fn line_up(&mut self) {
        let mut v = self.rects();
        v.sort_by_key(|r| (r.1.x, r.1.y));
        let mut x = 0;
        for (_, r) in &mut v {
            (r.x, r.y) = (x, 0);
            x += r.w;
        }
        self.store_rects(&v);
    }
    /// Alle Entwürfe in die Config schreiben.
    pub fn write(&self, st: &mut Store) -> Result<(), String> {
        let active = self.active();
        for (i, m) in self.mons.iter().enumerate() {
            let (id, d, o) = (&m.out.id, &m.draft, &m.orig);
            let desc = |what: &str| format!("{} {what}", id.connector);
            if m.out.internal() {
                // Nie fest ausschalten: ohne externen Bildschirm bliebe der Laptop schwarz. Das übernimmt der Helfer.
                if st.output(id).is_some_and(|l| l.node.child("off").is_some()) {
                    st.out_del(id, "off", PG, &desc(t("on", "an")))?;
                }
            } else if d.on != o.on {
                let what = desc(if d.on { t("on", "an") } else { t("off", "aus") });
                if d.on { st.out_del(id, "off", PG, &what)? } else { st.out_put(id, "off", &[], &[], PG, &what)? }
            }
            if d.mode != o.mode {
                let what = desc(t("resolution", "Auflösung"));
                st.out_del(id, "modeline", PG, &what)?;
                match d.mode {
                    ModeSel::Fixed(m) => st.out_put(id, "mode", &[m.config().into()], &[], PG, &what)?,
                    _ => st.out_del(id, "mode", PG, &what)?,
                }
            }
            if d.scale != o.scale {
                let what = desc(t("scale", "Skalierung"));
                match d.scale {
                    Some(s) => st.out_put(id, "scale", &[s.into()], &[], PG, &what)?,
                    None => st.out_del(id, "scale", PG, &what)?,
                }
            }
            if d.transform != o.transform {
                let what = desc(t("rotation", "Drehung"));
                if d.transform == "normal" { st.out_del(id, "transform", PG, &what)? } else { st.out_put(id, "transform", &[d.transform.as_str().into()], &[], PG, &what)? }
            }
            if d.vrr != o.vrr {
                let what = desc("VRR");
                match d.vrr {
                    0 => st.out_del(id, "variable-refresh-rate", PG, &what)?,
                    1 => st.out_put(id, "variable-refresh-rate", &[], &[], PG, &what)?,
                    _ => st.out_put(id, "variable-refresh-rate", &[], &[("on-demand", true.into())], PG, &what)?,
                }
            }
            if d.focus != o.focus {
                let what = desc(t("primary", "Hauptbildschirm"));
                if d.focus { st.out_put(id, "focus-at-startup", &[], &[], PG, &what)? } else { st.out_del(id, "focus-at-startup", PG, &what)? }
            }
            // niri ordnet Bildschirme ohne Position selbst an. Deshalb bei mehreren immer alle festlegen.
            if d.on {
                let cur = st.output(id).and_then(|l| l.node.child("position").cloned());
                let want = (active.len() > 1).then_some((d.x, d.y)).or(cur.as_ref().map(|_| (0, 0)));
                let have = cur.as_ref().map(|n| (n.prop("x").and_then(|v| v.num()).unwrap_or(0.) as i32, n.prop("y").and_then(|v| v.num()).unwrap_or(0.) as i32));
                if let Some((x, y)) = want.filter(|w| Some(*w) != have) {
                    st.out_put(id, "position", &[], &[("x", x.into()), ("y", y.into())], PG, &desc("Position"))?;
                }
            }
            let _ = i;
        }
        Ok(())
    }
}

// ---- Seite ----
const ROT: [(&str, &str, &str); 8] = [
    ("normal", "None", "Keine"), ("90", "90° left", "90° links"), ("180", "180°", "180°"), ("270", "90° right", "90° rechts"),
    ("flipped", "Mirrored", "Gespiegelt"), ("flipped-90", "Mirrored, 90° left", "Gespiegelt, 90° links"),
    ("flipped-180", "Mirrored, 180°", "Gespiegelt, 180°"), ("flipped-270", "Mirrored, 90° right", "Gespiegelt, 90° rechts"),
];

pub fn page(ui: &U) -> gtk::Widget {
    let pg = adw::PreferencesPage::new();
    let outs = match ipc::outputs() {
        Ok(o) => o,
        Err(e) => {
            let g = group(&pg, "", "");
            g.add(&adw::StatusPage::builder().icon_name("video-display-symbolic").title(t("No connection to niri", "Keine Verbindung zu niri")).description(esc(&e)).build());
            return pg.upcast();
        }
    };
    ui.mon.borrow_mut().load(outs, &ui.store.borrow());
    let n = ui.mon.borrow().mons.len();
    let updates: Rc<RefCell<Vec<Box<dyn Fn(&MonState)>>>> = Default::default();

    let g = group(&pg, t("Arrangement", "Anordnung"), if n > 1 {
        t("Drag the screens to where they stand.", "Bildschirme so hinziehen, wie sie stehen.")
    } else { "" });
    let cv = canvas(ui);
    g.add(&cv);
    {
        let cv = cv.clone();
        updates.borrow_mut().push(Box::new(move |_| cv.queue_draw()));
    }
    if n > 1 {
        let u = ui.clone();
        g.set_header_suffix(Some(&text_btn(t("Side by side", "Nebeneinander"), false, move || {
            u.mon.borrow_mut().line_up();
            refresh(&u);
        })));
        cv.set_margin_top(12);
        quick_modes(ui, &g);
    }
    for i in 0..n {
        monitor_group(ui, &pg, i, &updates);
    }
    profile_group(ui, &pg);
    offline_group(ui, &pg);

    // Leiste zum Anwenden
    let apply = text_btn(t("Apply", "Anwenden"), true, { let u = ui.clone(); move || apply(&u) });
    let reset = text_btn(t("Reset", "Zurücksetzen"), false, {
        let u = ui.clone();
        move || {
            u.mon.borrow_mut().mons.iter_mut().for_each(|m| m.draft = m.orig.clone());
            u.rebuild(PG);
        }
    });
    let bar = gtk::Box::builder().spacing(12).css_classes(["dirty-bar"]).build();
    bar.append(&gtk::Label::builder().label(t("New screen settings, not applied yet", "Neue Bildschirm-Einstellungen, noch nicht angewendet")).xalign(0.).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
    bar.append(&reset);
    bar.append(&apply);
    let rev = gtk::Revealer::builder().child(&bar).transition_type(gtk::RevealerTransitionType::SlideUp).build();
    let tb = adw::ToolbarView::builder().content(&pg).build();
    tb.add_bottom_bar(&rev);
    updates.borrow_mut().push(Box::new(move |s| {
        rev.set_reveal_child(s.pending());
        apply.set_sensitive(!s.active().is_empty());
    }));

    let u = Rc::downgrade(ui);
    ui.mon.borrow_mut().update = Some(Rc::new(move || {
        if let Some(u) = u.upgrade() {
            let s = u.mon.borrow();
            updates.borrow().iter().for_each(|f| f(&s));
        }
    }));
    refresh(ui);
    poll(ui);
    tb.upcast()
}
fn refresh(ui: &Ui) {
    let f = ui.mon.borrow().update.clone();
    if let Some(f) = f {
        f();
    }
}
/// An- und Abstecken bemerken, solange die Seite offen ist.
fn poll(ui: &U) {
    if std::mem::replace(&mut ui.mon.borrow_mut().polling, true) {
        return;
    }
    let u = ui.clone();
    glib::timeout_add_local(Duration::from_secs(2), move || {
        if u.current() != PG || !u.win.is_visible() {
            u.mon.borrow_mut().polling = false;
            return glib::ControlFlow::Break;
        }
        if let Ok(outs) = ipc::outputs() {
            let s = u.mon.borrow();
            let same = s.mons.len() == outs.len() && s.mons.iter().zip(&outs).all(|(m, o)| m.out == *o);
            let plugged = s.mons.iter().map(|m| &m.out.id).ne(outs.iter().map(|o| &o.id));
            if plugged || (!same && !s.pending()) {
                drop(s);
                u.rebuild(PG);
            }
        }
        glib::ControlFlow::Continue
    });
}

fn quick_modes(ui: &U, g: &adw::PreferencesGroup) {
    let s = ui.mon.borrow();
    let internal = s.mons.iter().position(|m| m.out.internal());
    let Some(int) = internal else { return };
    drop(s);
    let row = info_row(t("Laptop", "Laptop"), t("Which screens should be on?", "Welche Bildschirme sollen an sein?"));
    let b = gtk::Box::builder().css_classes(["linked"]).valign(gtk::Align::Center).build();
    for (label, want) in [(t("Laptop only", "Nur Laptop"), 0), (t("External only", "Nur extern"), 1), (t("Both", "Beide"), 2)] {
        let u = ui.clone();
        b.append(&text_btn(label, false, move || {
            let n = u.mon.borrow().mons.len();
            for i in 0..n {
                let on = match want { 0 => i == int, 1 => i != int, _ => true };
                let mut s = u.mon.borrow_mut();
                if s.mons[i].draft.on != on {
                    s.change(i, |d| d.on = on);
                }
            }
            u.rebuild(PG);
        }));
    }
    row.add_suffix(&b);
    g.add(&row);
}

fn monitor_group(ui: &U, pg: &adw::PreferencesPage, i: usize, updates: &Rc<RefCell<Vec<Box<dyn Fn(&MonState)>>>>) {
    let m = ui.mon.borrow().mons[i].clone();
    let (o, d) = (m.out, m.draft);
    let total = ui.mon.borrow().mons.len();
    let size = o.phys.filter(|p| p.0 > 0).map(|(w, h)| format!(", {:.0}\"", ((w * w + h * h) as f64).sqrt() / 25.4)).unwrap_or_default();
    let g = group(pg, &format!("{}. {}", i + 1, o.title()), &format!("{}{size}", o.id.connector));
    if total > 1 {
        let sw = gtk::Switch::builder().valign(gtk::Align::Center).active(d.on).tooltip_text(t("Use this screen", "Bildschirm benutzen")).build();
        let u = ui.clone();
        sw.connect_active_notify(move |w| {
            u.mon.borrow_mut().change(i, |d| d.on = w.is_active());
            refresh(&u);
        });
        g.set_header_suffix(Some(&sw));
    }

    if let Some((now, best)) = faster(&o, &d) {
        let r = info_row(t("More is possible", "Es geht mehr"), &format!("{} {}", t("This screen", "Dieser Bildschirm"), faster_text(now, best)));
        let u = ui.clone();
        r.add_suffix(&text_btn(&format!("{:.0} Hz", best.hz as f64 / 1000.), true, move || {
            u.mon.borrow_mut().change(i, |d| d.mode = ModeSel::Fixed(best));
            apply(&u);
        }));
        g.add(&r);
    }

    // Auflösung und Bildwiederholrate getrennt
    let mut res: Vec<(i32, i32)> = o.modes.iter().map(|m| (m.w, m.h)).collect();
    res.sort_by_key(|r| (-(r.0 as i64 * r.1 as i64), -r.0));
    res.dedup();
    let custom = matches!(d.mode, ModeSel::Custom(..));
    let mut names = vec![match o.preferred() {
        Some(m) => format!("{} ({} × {})", t("Automatic", "Automatisch"), m.w, m.h),
        None => t("Automatic", "Automatisch").to_string(),
    }];
    names.extend(res.iter().map(|r| format!("{} × {}", r.0, r.1)));
    if let ModeSel::Custom(w, h) = d.mode {
        names.push(format!("{} ({w} × {h})", t("Custom mode from config", "Eigener Modus aus der Config")));
    }
    let sel = match d.mode {
        ModeSel::Auto => 0,
        ModeSel::Fixed(m) => res.iter().position(|r| *r == (m.w, m.h)).map_or(0, |p| p + 1),
        ModeSel::Custom(..) => names.len() - 1,
    };
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let r_res = combo(t("Resolution", "Auflösung"), "", &names, sel);
    let r_hz = combo(t("Refresh rate", "Bildwiederholrate"), "", &[], 0);
    let rates: Rc<RefCell<Vec<Mode>>> = Default::default();
    let busy = Rc::new(Cell::new(false));
    let fill = {
        let (o, r_hz, rates, busy) = (o.clone(), r_hz.clone(), rates.clone(), busy.clone());
        move |d: &Draft| {
            busy.set(true);
            let mut v: Vec<Mode> = match d.mode {
                ModeSel::Fixed(m) => o.modes.iter().filter(|x| x.w == m.w && x.h == m.h).copied().collect(),
                ModeSel::Auto => o.preferred().map_or(vec![], |p| o.modes.iter().filter(|x| x.w == p.w && x.h == p.h).copied().collect()),
                _ => vec![],
            };
            v.sort_by_key(|m| -m.hz);
            v.dedup_by_key(|m| m.hz);
            let n: Vec<String> = v.iter().map(|m| format!("{:.2} Hz", m.hz as f64 / 1000.)).collect();
            r_hz.set_model(Some(&gtk::StringList::new(&n.iter().map(String::as_str).collect::<Vec<_>>())));
            let hz = match d.mode {
                ModeSel::Fixed(m) => Some(m.hz),
                _ => o.preferred().map(|m| m.hz),
            };
            let cur = v.iter().position(|x| Some(x.hz) == hz).unwrap_or(0);
            r_hz.set_selected(cur as u32);
            r_hz.set_sensitive(v.len() > 1);
            rates.replace(v);
            busy.set(false);
        }
    };
    fill(&d);
    let (u, o2, res2, orig) = (ui.clone(), o.clone(), res.clone(), m.orig.mode.clone());
    let busy2 = busy.clone();
    r_res.connect_selected_notify(move |w| {
        if busy2.get() {
            return;
        }
        let k = w.selected() as usize;
        let mode = match k {
            0 => ModeSel::Auto,
            k if k <= res2.len() => {
                let (rw, rh) = res2[k - 1];
                // Höchste Bildwiederholrate dieser Auflösung vorschlagen
                o2.modes.iter().filter(|m| m.w == rw && m.h == rh).max_by_key(|m| m.hz).map_or(ModeSel::Auto, |m| ModeSel::Fixed(*m))
            }
            _ => orig.clone(),
        };
        u.mon.borrow_mut().change(i, |d| d.mode = mode);
        let d = u.mon.borrow().mons[i].draft.clone();
        fill(&d);
        refresh(&u);
    });
    let (u, r_res2, res2) = (ui.clone(), r_res.clone(), res.clone());
    r_hz.connect_selected_notify(move |w| {
        if busy.get() {
            return;
        }
        if let Some(m) = rates.borrow().get(w.selected() as usize) {
            u.mon.borrow_mut().change(i, |d| d.mode = ModeSel::Fixed(*m));
            // Aus „Automatisch" wird damit eine feste Auflösung
            if let Some(p) = res2.iter().position(|r| *r == (m.w, m.h)) {
                busy.set(true);
                r_res2.set_selected(p as u32 + 1);
                busy.set(false);
            }
        }
        refresh(&u);
    });
    g.add(&r_res);
    g.add(&r_hz);
    let _ = custom;

    // Skalierung in Prozent
    let r_scale = spin(t("Scale", "Skalierung"), "", (d.eff_scale(&o) * 100.).round(), 50., 400., 5., 0);
    let auto = gtk::ToggleButton::builder().label(t("Automatic", "Automatisch")).valign(gtk::Align::Center).active(d.scale.is_none()).css_classes(["flat"]).build();
    r_scale.add_suffix(&auto);
    let lock = Rc::new(Cell::new(false));
    let (u, a, lk) = (ui.clone(), auto.clone(), lock.clone());
    r_scale.connect_value_notify(move |w| {
        if lk.get() {
            return;
        }
        lk.set(true);
        a.set_active(false);
        lk.set(false);
        u.mon.borrow_mut().change(i, |d| d.scale = Some(w.value().round() / 100.));
        refresh(&u);
    });
    let (u, lk) = (ui.clone(), lock.clone());
    auto.connect_toggled(move |b| {
        if lk.get() {
            return;
        }
        let on = b.is_active();
        u.mon.borrow_mut().change(i, |d| d.scale = if on { None } else { Some(d.scale.unwrap_or(1.)) });
        refresh(&u);
    });
    {
        let (w, o, lk) = (r_scale.clone(), o.clone(), lock.clone());
        updates.borrow_mut().push(Box::new(move |s| {
            let d = &s.mons[i].draft;
            let r = d.rect(&o);
            w.set_subtitle(&format!("{} {} × {}", t("Usable area:", "Nutzbare Fläche:"), r.w, r.h));
            lk.set(true);
            w.set_value((d.eff_scale(&o) * 100.).round());
            lk.set(false);
        }));
    }
    g.add(&r_scale);

    let rot: Vec<&str> = ROT.iter().map(|r| t(r.1, r.2)).collect();
    let r_rot = combo(t("Rotation", "Drehung"), "", &rot, ROT.iter().position(|r| r.0 == d.transform).unwrap_or(0));
    let u = ui.clone();
    r_rot.connect_selected_notify(move |w| {
        u.mon.borrow_mut().change(i, |d| d.transform = ROT[w.selected() as usize].0.into());
        refresh(&u);
    });
    g.add(&r_rot);

    if o.vrr || d.vrr > 0 {
        let r = combo(t("Variable refresh rate (VRR)", "Variable Bildwiederholrate (VRR)"), t("On demand needs a window rule with variable-refresh-rate", "„Bei Bedarf“ braucht eine Fensterregel mit variable-refresh-rate"),
            &[t("Off", "Aus"), t("On", "An"), t("On demand", "Bei Bedarf")], d.vrr as usize);
        let u = ui.clone();
        r.connect_selected_notify(move |w| {
            u.mon.borrow_mut().mons[i].draft.vrr = w.selected();
            refresh(&u);
        });
        g.add(&r);
    }
    if total > 1 {
        let r = adw::SwitchRow::builder().title(t("Main screen", "Hauptbildschirm")).subtitle(t("Focused when niri starts", "Beim Start von niri aktiv")).active(d.focus).build();
        let u = ui.clone();
        r.connect_active_notify(move |w| {
            if u.mon.borrow().mons[i].draft.focus == w.is_active() {
                return;
            }
            {
                let mut s = u.mon.borrow_mut();
                let on = w.is_active();
                s.mons.iter_mut().enumerate().for_each(|(k, m)| m.draft.focus = if k == i { on } else { m.draft.focus && !on });
            }
            refresh(&u);
        });
        let w = r.clone();
        updates.borrow_mut().push(Box::new(move |s| {
            let f = s.mons[i].draft.focus;
            if w.is_active() != f {
                w.set_active(f);
            }
        }));
        g.add(&r);

        let ex = adw::ExpanderRow::builder().title("Position").build();
        let lock = Rc::new(Cell::new(false));
        let mk = |axis: &'static str, v: i32| {
            let r = spin(axis, "", v as f64, -32000., 32000., 1., 0);
            let (u, lk) = (ui.clone(), lock.clone());
            r.connect_value_notify(move |w| {
                if lk.get() {
                    return;
                }
                let v = w.value() as i32;
                let d = &mut u.mon.borrow_mut().mons[i].draft;
                if axis == "X" { d.x = v } else { d.y = v }
                drop_refresh(&u);
            });
            ex.add_row(&r);
            r
        };
        let (rx, ry) = (mk("X", d.x), mk("Y", d.y));
        let (e2, lk) = (ex.clone(), lock.clone());
        updates.borrow_mut().push(Box::new(move |s| {
            let d = &s.mons[i].draft;
            let r = s.rects();
            let over = r.iter().find(|r| r.0 == i).is_some_and(|me| r.iter().any(|o| o.0 != i && o.1.overlaps(&me.1)));
            e2.set_subtitle(&if over { t("Overlaps another screen, will be corrected", "Überlappt einen anderen, wird beim Anwenden korrigiert").to_string() } else { format!("{}, {}", d.x, d.y) });
            lk.set(true);
            rx.set_value(d.x as f64);
            ry.set_value(d.y as f64);
            lk.set(false);
        }));
        g.add(&ex);
    }

    let adv = info_row(t("Advanced", "Erweitert"), t("Edit this screen's config block as text", "Config-Block dieses Bildschirms als Text bearbeiten"));
    let (u, id) = (ui.clone(), o.id.clone());
    adv.add_suffix(&icon_btn("document-edit-symbolic", t("Edit", "Bearbeiten"), move || {
        let body = { let s = u.store.borrow(); s.output(&id).map(|l| s.body_text(&l)).unwrap_or_default() };
        let (u2, id) = (u.clone(), id.clone());
        u.text_dialog(&format!("output \"{}\"", id.connector), t("For example custom modes, hot-corners or layout only for this screen.", "Zum Beispiel eigene Modi, hot-corners oder layout nur für diesen Bildschirm."), &body, move |text| {
            let id = id.clone();
            guarded(&u2, None, move |st| {
                match st.output(&id) {
                    Some(l) if st.modifiable(l.doc) => st.set_body(&l, &text, PG, &id.connector),
                    Some(_) => return Err(t("The file is read-only", "Die Datei ist schreibgeschützt").into()),
                    None => st.add_top("output", &[id.connector.as_str().into()], Some(&text), PG, &id.connector),
                }
                Ok(())
            });
        });
    }));
    g.add(&adv);

    let dup = ui.store.borrow().ignored_outputs(&o.id);
    if !dup.is_empty() {
        let files: Vec<String> = dup.iter().map(|l| ui.store.borrow().docs[l.doc].name()).collect();
        let r = info_row(t("Ignored duplicate settings", "Wirkungslose doppelte Einträge"), &format!("{} {}", t("niri only uses the first block for a screen. Also found in:", "niri nutzt nur den ersten Block je Bildschirm. Außerdem gefunden in:"), files.join(", ")));
        let (u, id) = (ui.clone(), o.id.clone());
        r.add_suffix(&text_btn(t("Clean up", "Aufräumen"), false, move || {
            remove_duplicates(&u, &id);
            u.rebuild(PG);
        }));
        g.add(&r);
    }
}
pub fn remove_duplicates(ui: &U, id: &crate::store::OutputId) {
    ui.act(|s| {
        while let Some(l) = s.ignored_outputs(id).into_iter().find(|l| s.modifiable(l.doc)) {
            s.delete(l.doc, &l.node, PG, &format!("{} {}", id.connector, t("duplicate", "doppelt")));
        }
    });
}
fn drop_refresh(u: &U) {
    let u = u.clone();
    glib::idle_add_local_once(move || refresh(&u));
}

fn offline_group(ui: &U, pg: &adw::PreferencesPage) {
    let st = ui.store.borrow();
    let s = ui.mon.borrow();
    let off: Vec<_> = st.tops(&["output"]).into_iter().filter(|l| !s.mons.iter().any(|m| m.out.id.matches(&l.node.arg_text()))).collect();
    if off.is_empty() {
        return;
    }
    let g = group(pg, t("Saved, but not connected", "Gespeichert, aber nicht angeschlossen"), t("These settings apply again as soon as the screen is connected.", "Diese Einstellungen gelten wieder, sobald der Bildschirm angeschlossen ist."));
    for l in off {
        let r = info_row(&l.node.arg_text(), &st.body_text(&l).replace('\n', " · "));
        r.set_subtitle_lines(2);
        let (u, doc, start) = (ui.clone(), l.doc, l.node.start);
        let b = icon_btn("user-trash-symbolic", t("Remove", "Entfernen"), move || {
            let Some(l) = u.store.borrow().at(doc, start) else { return };
            u.act(|s| s.delete(l.doc, &l.node, PG, &format!("{} {}", l.node.arg_text(), t("removed", "entfernt"))));
            u.rebuild(PG);
        });
        b.set_sensitive(st.modifiable(l.doc));
        r.add_suffix(&b);
        g.add(&r);
    }
}

fn apply(ui: &U) {
    ui.mon.borrow_mut().settle();
    let mons = ui.mon.borrow().mons.clone();
    let u = ui.clone();
    // Gehört zu diesen Bildschirmen ein Profil, lernt es die Änderung. "Laptop aus" braucht immer eins.
    let book = {
        let s = ui.mon.borrow();
        let outs: Vec<Output> = mons.iter().map(|m| m.out.clone()).collect();
        let mut b = Book::load(&ui.store.borrow().root);
        let name = b.active(&outs).map(|p| p.name.clone()).or_else(|| s.laptop_off().then(|| b.free_name(&suggest(&s))));
        name.map(|n| {
            b.put(Profile::from(&n, &s));
            b
        })
    };
    let power = { let s = ui.mon.borrow(); (s.internal(|m| &m.draft), s.internal(|m| &m.orig)) };
    guarded(ui, Some((book, power)), move |st| u.mon.borrow().write(st));
    // Hat niri den Modus wirklich angenommen?
    let u = ui.clone();
    glib::timeout_add_local_once(Duration::from_millis(1800), move || {
        let Ok(outs) = ipc::outputs() else { return };
        for m in &mons {
            let (ModeSel::Fixed(want), true) = (&m.draft.mode, m.draft.on) else { continue };
            let got = outs.iter().find(|o| o.id == m.out.id).and_then(|o| o.current.map(|i| o.modes[i]));
            if let Some(g) = got.filter(|g| (g.w, g.h, g.hz) != (want.w, want.h, want.hz) && m.draft != m.orig) {
                u.toast(&format!("{}: {} {}", m.out.id.connector, t("niri uses a different mode:", "niri nutzt einen anderen Modus:"), g.config()));
            }
        }
    });
}

/// Schreiben, anwenden und nachfragen. Ohne Antwort wird nach 15 Sekunden alles zurückgenommen.
type Power = (Vec<(String, bool)>, Vec<(String, bool)>);
fn guarded(ui: &U, screens: Option<(Option<Book>, Power)>, f: impl FnOnce(&mut Store) -> Result<(), String>) {
    if !ui.flush() {
        return;
    }
    let was_dirty = ui.store.borrow().dirty();
    let snap = ui.store.borrow().snapshot();
    let root = ui.store.borrow().root.clone();
    let old = Book::load(&root);
    let (book, (want, before)) = screens.unwrap_or_default();
    let helper = book.is_some();
    ui.trial.set(true);
    ui.refresh_state();
    let r = {
        let mut st = ui.store.borrow_mut();
        f(&mut st).and_then(|()| {
            if let Some(b) = &book {
                b.save(&root)?;
                profiles::autostart(&mut st, true);
            }
            st.flush()
        })
    };
    if let Err(e) = r {
        let _ = old.save(&root);
        ui.trial.set(false);
        let r = ui.store.borrow_mut().restore(snap);
        ui.toast(&format!("{} {}", t("Not applied:", "Nicht angewendet:"), r.err().unwrap_or(e)));
        ui.refresh_state();
        return;
    }
    power(&want);
    ui.refresh_state();
    let text = |s: u32| format!("{} {s} {}", t("Without an answer the previous settings return in", "Ohne Antwort gelten die vorherigen Einstellungen wieder in"), t("seconds.", "Sekunden."));
    let d = ui.dialog(t("Keep these screen settings?", "Bildschirm-Einstellungen behalten?"), &text(15), &[("revert", t("Revert", "Zurück")), ("keep", t("Keep", "Behalten"))]);
    let left = Rc::new(Cell::new(15u32));
    let (dd, lf) = (d.downgrade(), left.clone());
    glib::timeout_add_seconds_local(1, move || {
        let (Some(d), true) = (dd.upgrade(), lf.get() > 0) else { return glib::ControlFlow::Break };
        lf.set(lf.get() - 1);
        d.set_body(&text(lf.get()));
        if lf.get() == 0 {
            d.force_close();
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
    let u = ui.clone();
    let snap = RefCell::new(Some(snap));
    d.connect_response(None, move |_, r| {
        left.set(0);
        let Some(snap) = snap.take() else { return };
        if r == "keep" {
            if !was_dirty {
                u.commit();
            }
            if helper {
                start_helper(&u);
            }
        } else {
            let _ = old.save(&root);
            if let Err(e) = { let r = u.store.borrow_mut().restore(snap.clone()); r } {
                u.toast(&e);
            }
            power(&before);
        }
        u.trial.set(false);
        // Entwürfe sind jetzt entweder übernommen oder verworfen.
        u.mon.borrow_mut().mons.clear();
        u.refresh_state();
        let u = u.clone();
        glib::timeout_add_local_once(Duration::from_millis(400), move || u.rebuild(PG));
    });
    d.present(Some(&ui.win));
}

/// Interne Bildschirme schalten. Zweimal, weil niri die Config erst kurz danach neu liest und den Befehl dabei vergisst.
fn power(want: &[(String, bool)]) {
    for ms in [50, 900] {
        let want = want.to_vec();
        glib::timeout_add_local_once(Duration::from_millis(ms), move || {
            let outs = ipc::outputs().unwrap_or_default();
            for (c, on) in &want {
                let Some(o) = outs.iter().find(|o| o.id.connector == *c) else { continue };
                let other = outs.iter().any(|o| o.id.connector != *c && o.logical.is_some());
                if *on != o.logical.is_some() && (*on || other) {
                    let _ = profiles::switch(c, *on);
                }
            }
        });
    }
}
/// Helfer starten und nachsehen, ob er läuft. Ohne ihn darf der Laptop-Bildschirm nicht aus bleiben.
fn start_helper(ui: &U) {
    let r = profiles::start_helper();
    let u = ui.clone();
    glib::timeout_add_local_once(Duration::from_secs(4), move || {
        if profiles::running() {
            return;
        }
        u.toast(&format!("{} {}", t("The background helper did not start, screens will not switch by themselves.", "Der Helfer im Hintergrund startet nicht, die Bildschirme schalten nicht von selbst um."), r.err().unwrap_or_default()));
        for o in ipc::outputs().unwrap_or_default().iter().filter(|o| o.internal() && o.logical.is_none()) {
            let _ = profiles::switch(&o.id.connector, true);
        }
    });
}
/// Name nach dem ersten externen Bildschirm
fn suggest(s: &MonState) -> String {
    s.mons.iter().find(|m| !m.out.internal()).map_or_else(|| t("Laptop", "Laptop").into(), |m| m.out.title())
}
/// Nach dem Ändern der Liste: speichern, Helfer passend ein- oder austragen.
fn set_book(ui: &U, b: &Book) {
    let root = ui.store.borrow().root.clone();
    if let Err(e) = b.save(&root) {
        return ui.toast(&e);
    }
    let was_dirty = ui.store.borrow().dirty();
    let new = profiles::autostart(&mut ui.store.borrow_mut(), !b.0.is_empty());
    if new && ui.flush() && !was_dirty {
        ui.commit();
        ui.refresh_state();
    }
    if !b.0.is_empty() {
        start_helper(ui);
    }
    ui.rebuild(PG);
}
fn profile_group(ui: &U, pg: &adw::PreferencesPage) {
    let s = ui.mon.borrow();
    let outs: Vec<Output> = s.mons.iter().map(|m| m.out.clone()).collect();
    let book = Book::load(&ui.store.borrow().root);
    let g = group(pg, t("Profiles", "Profile"), t("A profile remembers the settings for exactly these screens. Plugging in or unplugging switches by itself.", "Ein Profil merkt sich die Einstellungen für genau diese Bildschirme. Beim An- und Abstecken wird von selbst umgeschaltet."));
    let active = book.active(&outs).map(|p| p.name.clone());
    for p in &book.0 {
        let on = active.as_deref() == Some(&p.name);
        let r = info_row(&p.name, &if on { format!("{} · {}", p.describe(), t("active", "aktiv")) } else { p.describe() });
        r.set_subtitle_lines(2);
        if !on && p.fits(&outs) {
            let (u, p) = (ui.clone(), p.clone());
            r.add_suffix(&text_btn(t("Use", "Benutzen"), false, move || {
                p.apply_to(&mut u.mon.borrow_mut());
                // Das gewählte Profil soll gelten, nicht das bisherige überschrieben werden.
                let mut b = Book::load(&u.store.borrow().root);
                b.put(p.clone());
                let power = { let s = u.mon.borrow(); (s.internal(|m| &m.draft), s.internal(|m| &m.orig)) };
                u.mon.borrow_mut().settle();
                let u2 = u.clone();
                guarded(&u, Some((Some(b), power)), move |st| u2.mon.borrow().write(st));
            }));
        }
        let (u, name) = (ui.clone(), p.name.clone());
        r.add_suffix(&icon_btn("document-edit-symbolic", t("Rename", "Umbenennen"), move || {
            let d = u.dialog(t("Rename profile", "Profil umbenennen"), "", &[("cancel", t("Cancel", "Abbrechen")), ("ok", t("Apply", "Übernehmen"))]);
            let e = gtk::Entry::builder().text(&name).activates_default(true).build();
            d.set_extra_child(Some(&e));
            let (u, name) = (u.clone(), name.clone());
            let win = u.win.clone();
            d.connect_response(Some("ok"), move |_, _| {
                let n = e.text().trim().to_string();
                let mut b = Book::load(&u.store.borrow().root);
                if n.is_empty() || n == name {
                    return;
                }
                let n = b.free_name(&n);
                b.0.iter_mut().filter(|p| p.name == name).for_each(|p| p.name = n.clone());
                set_book(&u, &b);
            });
            d.present(Some(&win));
        }));
        let (u, p, on) = (ui.clone(), p.clone(), on);
        r.add_suffix(&icon_btn("user-trash-symbolic", t("Delete", "Löschen"), move || {
            let mut b = Book::load(&u.store.borrow().root);
            b.0.retain(|x| x.name != p.name);
            if on {
                // Ohne Profil schaltet niemand mehr den Laptop-Bildschirm.
                let v: Vec<_> = u.mon.borrow().mons.iter().filter(|m| m.out.internal()).map(|m| (m.out.id.connector.clone(), true)).collect();
                power(&v);
            }
            u.mon.borrow_mut().mons.clear();
            set_book(&u, &b);
        }));
        g.add(&r);
    }
    let e = adw::EntryRow::builder().title(t("Save current settings as a new profile", "Jetzige Einstellungen als neues Profil speichern")).text(if active.is_none() { book.free_name(&suggest(&s)) } else { String::new() }).show_apply_button(true).build();
    let save = {
        let u = ui.clone();
        Rc::new(move |e: &adw::EntryRow| {
            let n = e.text().trim().to_string();
            if n.is_empty() {
                return;
            }
            if u.mon.borrow().pending() {
                return u.toast(t("Please apply or reset the new screen settings first", "Bitte erst die neuen Bildschirm-Einstellungen anwenden oder zurücksetzen"));
            }
            let mut b = Book::load(&u.store.borrow().root);
            let p = Profile::from(&b.free_name(&n), &u.mon.borrow());
            b.put(p);
            set_book(&u, &b);
        })
    };
    if active.is_none() {
        // Der vorgeschlagene Name lässt sich ohne Tippen übernehmen.
        e.set_show_apply_button(false);
        let (s2, e2) = (save.clone(), e.clone());
        e.add_suffix(&text_btn(t("Save", "Speichern"), false, move || s2(&e2)));
    }
    let s2 = save.clone();
    e.connect_apply(move |e| s2(e));
    e.connect_entry_activated(move |e| if !e.shows_apply_button() { save(e) });
    g.add(&e);
}

/// Läuft automatisch, könnte bei gleicher Auflösung aber deutlich schneller: (jetzt, möglich)
pub fn faster(o: &Output, d: &Draft) -> Option<(Mode, Mode)> {
    if !d.on || d.mode != ModeSel::Auto {
        return None;
    }
    let now = o.current.map(|i| o.modes[i])?;
    let best = o.modes.iter().filter(|m| m.w == now.w && m.h == now.h).max_by_key(|m| m.hz)?;
    (best.hz * 10 > now.hz * 12).then_some((now, *best))
}
pub fn faster_text(now: Mode, best: Mode) -> String {
    let hz = |m: Mode| (m.hz as f64 / 1000.).round();
    format!("{} {} Hz, {} {} Hz", t("runs at", "läuft mit"), hz(now), t("can do", "kann"), hz(best))
}

// ---- Zeichenfläche ----
type Xf = (f64, f64, f64);
fn transform(r: &[(usize, Rect)], w: f64, h: f64) -> Xf {
    let f = |g: fn(&Rect) -> i32, max: bool| {
        let it = r.iter().map(|r| g(&r.1));
        (if max { it.max() } else { it.min() }).unwrap_or(0) as f64
    };
    let (x0, y0, x1, y1) = (f(|r| r.x, false), f(|r| r.y, false), f(|r| r.x + r.w, true), f(|r| r.y + r.h, true));
    let pad = 28.;
    let s = ((w - 2. * pad) / (x1 - x0).max(1.)).min((h - 2. * pad) / (y1 - y0).max(1.)).max(0.001);
    (s, (w - (x1 - x0) * s) / 2. - x0 * s, (h - (y1 - y0) * s) / 2. - y0 * s)
}
struct Drag {
    i: usize,
    from: Rect,
    xf: Xf,
    now: Rect,
}
fn canvas(ui: &U) -> gtk::DrawingArea {
    let a = gtk::DrawingArea::builder().content_height(250).hexpand(true).css_classes(["monitor-canvas"]).build();
    let drag: Rc<RefCell<Option<Drag>>> = Default::default();
    let (u, dr) = (Rc::downgrade(ui), drag.clone());
    a.set_draw_func(move |a, cr, w, h| {
        if let Some(u) = u.upgrade() {
            draw(a, cr, &u.mon.borrow(), dr.borrow().as_ref(), w as f64, h as f64);
        }
    });
    let g = gtk::GestureDrag::new();
    let (u, dr, ar) = (ui.clone(), drag.clone(), a.clone());
    g.connect_drag_begin(move |g, x, y| {
        let r = u.mon.borrow().rects();
        let xf = transform(&r, ar.width() as f64, ar.height() as f64);
        let (px, py) = ((x - xf.1) / xf.0, (y - xf.2) / xf.0);
        let hit = r.iter().find(|(_, r)| px >= r.x as f64 && px < (r.x + r.w) as f64 && py >= r.y as f64 && py < (r.y + r.h) as f64);
        if let Some((i, rect)) = hit {
            // Sonst würde die Seite mitscrollen.
            g.set_state(gtk::EventSequenceState::Claimed);
            u.mon.borrow_mut().sel = *i;
            dr.replace((r.len() > 1).then_some(Drag { i: *i, from: *rect, xf, now: *rect }));
            ar.queue_draw();
        }
    });
    let (u, dr, ar) = (ui.clone(), drag.clone(), a.clone());
    g.connect_drag_update(move |_, dx, dy| {
        if let Some(d) = dr.borrow_mut().as_mut() {
            let others: Vec<Rect> = u.mon.borrow().rects().into_iter().filter(|r| r.0 != d.i).map(|r| r.1).collect();
            let to = Rect { x: d.from.x + (dx / d.xf.0) as i32, y: d.from.y + (dy / d.xf.0) as i32, ..d.from };
            d.now = geo::snap(to, &others, (12. / d.xf.0) as i32);
            ar.queue_draw();
        }
    });
    let (u, dr) = (ui.clone(), drag);
    g.connect_drag_end(move |_, _, _| {
        let d = dr.take();
        if let Some(d) = d.filter(|d| d.now != d.from) {
            u.mon.borrow_mut().drop_at(d.i, d.now.x, d.now.y);
        }
        refresh(&u);
    });
    a.add_controller(g);
    a
}
fn draw(a: &gtk::DrawingArea, cr: &cairo::Context, s: &MonState, drag: Option<&Drag>, w: f64, h: f64) {
    let rects = s.rects();
    let (sc, ox, oy) = drag.map_or_else(|| transform(&rects, w, h), |d| d.xf);
    let (fg, ac) = (a.color(), theme::accent(a));
    let set = |c: &gdk::RGBA, al: f64| cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, al);
    for (i, mut r) in rects {
        if let Some(d) = drag.filter(|d| d.i == i) {
            r = d.now;
        }
        let m = &s.mons[i];
        let (x, y, rw, rh) = (r.x as f64 * sc + ox + 1.5, r.y as f64 * sc + oy + 1.5, r.w as f64 * sc - 3., r.h as f64 * sc - 3.);
        let sel = i == s.sel;
        let rad = 8f64.min(rw / 4.).min(rh / 4.).max(0.);
        use std::f64::consts::PI;
        cr.new_sub_path();
        cr.arc(x + rw - rad, y + rad, rad, -PI / 2., 0.);
        cr.arc(x + rw - rad, y + rh - rad, rad, 0., PI / 2.);
        cr.arc(x + rad, y + rh - rad, rad, PI / 2., PI);
        cr.arc(x + rad, y + rad, rad, PI, 1.5 * PI);
        cr.close_path();
        if sel { set(&ac, 0.25) } else { set(&fg, 0.08) }
        let _ = cr.fill_preserve();
        if sel { set(&ac, 1.) } else { set(&fg, 0.4) }
        cr.set_line_width(2.);
        let _ = cr.stroke();
        let text = |s: &str, size: f64, cy: f64, al: f64| {
            cr.set_font_size(size);
            if let Ok(e) = cr.text_extents(s) {
                let k = ((rw - 8.) / e.width().max(1.)).min(1.);
                cr.set_font_size(size * k);
                set(&fg, al);
                cr.move_to(x + rw / 2. - (e.width() / 2. + e.x_bearing()) * k, cy);
                let _ = cr.show_text(s);
            }
        };
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        let big = (rh * 0.3).clamp(12., 40.);
        text(&(i + 1).to_string(), big, y + rh / 2. + big * 0.2, 0.95);
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        if rh > 60. {
            text(&m.out.id.connector, 12., y + rh - 24., 0.85);
            text(&format!("{} × {}", r.w, r.h), 11., y + rh - 9., 0.65);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::OutputId;
    fn out(c: &str, modes: &[(i32, i32, i64)], phys: (i32, i32), x: i32) -> Output {
        let modes: Vec<Mode> = modes.iter().enumerate().map(|(i, m)| Mode { w: m.0, h: m.1, hz: m.2, preferred: i == 0 }).collect();
        Output {
            id: OutputId { connector: c.into(), make: "Dell".into(), model: c.into(), serial: None },
            phys: Some(phys), current: Some(0), custom: false, vrr: true, vrr_on: false,
            logical: Some(ipc::Logical { x, y: 0, w: modes[0].w, h: modes[0].h, scale: 1., transform: "normal".into() }),
            modes,
        }
    }
    fn store(tag: &str) -> Store {
        let d = std::env::temp_dir().join(format!("ns-mon-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("niri/cfg")).unwrap();
        std::fs::write(d.join("niri/config.kdl"), "include \"cfg/display.kdl\"\ninclude \"cfg/niri-settings.kdl\"\n").unwrap();
        std::fs::write(d.join("niri/cfg/display.kdl"), " output \"eDP-1\" {\n     mode \"1920x1080@60.008\"\n     scale 1.00\n     position x=0 y=0\n }\n").unwrap();
        std::fs::write(d.join("niri/cfg/niri-settings.kdl"), "").unwrap();
        Store::with(d.join("niri"), true, d.join("j"))
    }
    fn two() -> Vec<Output> {
        vec![out("eDP-1", &[(1920, 1080, 60008), (1920, 1080, 48002), (1280, 720, 60008)], (309, 174), 0), out("HDMI-A-1", &[(3840, 2160, 60000), (2560, 1440, 143912)], (598, 336), 1920)]
    }
    #[test]
    fn full_round_trip() {
        let mut st = store("rt");
        let mut s = MonState::default();
        s.load(two(), &st);
        assert!(!s.pending());
        let m = s.mons[1].out.modes[1];
        s.change(1, |d| d.mode = ModeSel::Fixed(m));
        s.change(1, |d| d.scale = Some(1.25));
        s.change(1, |d| d.transform = "90".into());
        s.change(0, |d| d.scale = Some(1.5));
        s.mons[1].draft.vrr = 2;
        s.mons[1].draft.focus = true;
        assert_eq!(s.mons[1].draft.x, 1280); // rückt an den jetzt schmaleren Laptop heran
        s.drop_at(1, -5000, 0); // links daneben
        assert_eq!((s.mons[1].draft.x, s.mons[0].draft.x), (0, 1152));
        s.write(&mut st).unwrap();
        st.flush().unwrap();
        st.validate().unwrap();
        // Neu eingelesen kommt genau der Entwurf heraus.
        let mut live = two();
        for (o, m) in live.iter_mut().zip(&s.mons) {
            let r = m.draft.rect(&m.out);
            o.logical = Some(ipc::Logical { x: r.x, y: r.y, w: r.w, h: r.h, scale: 1., transform: String::new() });
        }
        let want: Vec<Draft> = s.mons.iter().map(|m| m.draft.clone()).collect();
        let mut s2 = MonState::default();
        s2.load(live, &st);
        assert_eq!(s2.mons.iter().map(|m| m.draft.clone()).collect::<Vec<_>>(), want);
        let txt = &st.docs.iter().find(|d| d.name() == "display.kdl").unwrap().text;
        assert!(txt.contains("position x=1152 y=0") && txt.contains("scale 1.5"), "{txt}");
    }
    #[test]
    fn turning_screens_off_and_back_to_auto() {
        let mut st = store("off");
        let mut s = MonState::default();
        s.load(two(), &st);
        s.change(0, |d| d.on = false);
        assert_eq!(s.mons[1].draft.x, 0);
        s.change(0, |d| d.on = true);
        s.change(1, |d| d.on = false);
        s.write(&mut st).unwrap();
        st.flush().unwrap();
        assert!(st.output(&s.mons[1].out.id).unwrap().node.child("off").is_some());
        let mut outs = two();
        outs[1].logical = None;
        outs[1].current = None;
        s.load(vec![], &st);
        s.load(outs, &st);
        assert!(!s.mons[1].draft.on);
        s.change(1, |d| d.on = true);
        s.change(0, |d| { d.mode = ModeSel::Auto; d.scale = None; });
        let r = s.rects();
        assert!(!r[0].1.overlaps(&r[1].1) && r[0].1.touches(&r[1].1));
        s.write(&mut st).unwrap();
        st.flush().unwrap();
        assert!(st.output(&s.mons[1].out.id).unwrap().node.child("off").is_none());
        let n = st.output(&s.mons[0].out.id).unwrap().node;
        assert!(["off", "mode", "scale"].iter().all(|k| n.child(k).is_none()));
    }
    #[test]
    fn custom_modes_are_kept() {
        let mut st = store("cust");
        let id = two()[1].id.clone();
        st.out_put(&id, "mode", &["2560x1440@100".into()], &[("custom", true.into())], PG, "x").unwrap();
        st.flush().unwrap();
        let mut s = MonState::default();
        s.load(two(), &st);
        assert_eq!(s.mons[1].draft.mode, ModeSel::Custom(2560, 1440));
        s.change(1, |d| d.scale = Some(2.));
        s.write(&mut st).unwrap();
        st.flush().unwrap();
        assert!(st.output(&id).unwrap().node.child("mode").unwrap().prop("custom").is_some());
        let m = s.mons[1].out.modes[0];
        s.change(1, |d| d.mode = ModeSel::Fixed(m));
        s.write(&mut st).unwrap();
        st.flush().unwrap();
        let n = st.output(&id).unwrap().node;
        assert!(n.child("mode").unwrap().prop("custom").is_none());
        assert_eq!(n.child("mode").unwrap().arg_text(), "3840x2160@60.000");
    }
}

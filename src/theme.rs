//! Farben der App: Noctalia (gtk-4.0/gtk.css) live übernehmen, sonst die Fokusring-Farbe aus niri.
use crate::store::{Store, config_home, pref};
use gtk::{gdk, glib::prelude::*};
use std::cell::RefCell;

const CSS: &str = "
.plus-minus { font-size: 16px; font-weight: bold; }
.sidebar-header { font-size: 0.72rem; font-weight: 800; letter-spacing: 0.08em; opacity: 0.55; padding: 14px 14px 4px 14px; }
.nav-badge, .changes-pill { background: alpha(@accent_bg_color, 0.25); border-radius: 99px; padding: 0 8px; font-weight: 700; font-size: 0.8rem; }
.dirty-bar { padding: 10px 14px; border-top: 1px solid alpha(currentColor, 0.12); }
.monitor-canvas { border-radius: 14px; border: 1px solid alpha(currentColor, 0.12); background: alpha(currentColor, 0.04); }
";

pub struct Theme {
    gtk: gtk::CssProvider,
    niri: gtk::CssProvider,
    last: RefCell<String>,
}
/// Dunkle oder helle Schrift, je nachdem, was auf der Farbe besser lesbar ist.
fn readable_on(c: &gdk::RGBA) -> &'static str {
    let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let l = 0.2126 * f(c.red()) + 0.7152 * f(c.green()) + 0.0722 * f(c.blue());
    if l > 0.18 { "#11111b" } else { "#ffffff" }
}
impl Theme {
    pub fn new() -> Self {
        let t = Theme { gtk: gtk::CssProvider::new(), niri: gtk::CssProvider::new(), last: Default::default() };
        if let Some(d) = gdk::Display::default() {
            let base = gtk::CssProvider::new();
            base.load_from_string(CSS);
            gtk::style_context_add_provider_for_display(&d, &base, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
            gtk::style_context_add_provider_for_display(&d, &t.gtk, gtk::STYLE_PROVIDER_PRIORITY_USER + 1);
            gtk::style_context_add_provider_for_display(&d, &t.niri, gtk::STYLE_PROVIDER_PRIORITY_USER + 2);
        }
        t
    }
    pub fn apply(&self, st: &Store) {
        let dir = config_home().join("gtk-4.0");
        let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap_or_default();
        let (css, noctalia) = (read("gtk.css"), read("noctalia.css"));
        let has = css.contains("accent_bg_color") || (css.contains("noctalia.css") && noctalia.contains("accent_bg_color"));
        let color = st.text("layout/focus-ring/active-color");
        let force = pref("theme").as_deref() == Some("niri");
        let key = format!("{css}\0{noctalia}\0{color}\0{force}");
        if *self.last.borrow() == key {
            return;
        }
        self.last.replace(key);
        if css.is_empty() {
            self.gtk.load_from_string("");
        } else {
            self.gtk.load_from_path(dir.join("gtk.css"));
        }
        let c = gdk::RGBA::parse(color.as_str()).ok().filter(|c| c.alpha() > 0.2 && (force || !has));
        self.niri.load_from_string(&c.map_or(String::new(), |mut c| {
            c.set_alpha(1.);
            let (h, f) = (crate::ui::hex(&c), readable_on(&c));
            format!(
                "@define-color accent_color {h}; @define-color accent_bg_color {h}; @define-color accent_fg_color {f};
                 :root {{ --accent-color: {h}; --accent-bg-color: {h}; --accent-fg-color: {f}; }}"
            )
        }));
    }
}
/// Akzentfarbe für selbst gezeichnete Flächen.
#[allow(deprecated)]
pub fn accent(w: &impl IsA<gtk::Widget>) -> gdk::RGBA {
    use gtk::prelude::*;
    w.style_context().lookup_color("accent_bg_color").unwrap_or(gdk::RGBA::new(0.21, 0.52, 0.89, 1.))
}

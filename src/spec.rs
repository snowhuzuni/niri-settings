//! Beschreibung aller einfachen Einstellungen. Die Seiten werden daraus gebaut und die Tests prüfen jede gegen niri.
pub type L = (&'static str, &'static str); // (Englisch, Deutsch)

pub enum Kind {
    /// Schalter: vorhanden / nicht vorhanden
    Flag,
    /// Schalter mit umgekehrter Bedeutung (`off`)
    NotFlag,
    /// Abschnitt mit on/off, Standardwert
    Section(bool),
    /// min, max, Schritt, Nachkommastellen, Standard
    Spin(f64, f64, f64, u32, f64),
    /// (Wert, Bezeichnung); der erste Eintrag ist der Standard von niri und wird als "nicht gesetzt" gespeichert
    Combo(&'static [(&'static str, L)]),
    Text,
    Color(&'static str),
    /// Liste von Anteilen/Pixeln, z. B. preset-column-widths
    Sizes,
    CursorTheme,
}
pub struct Row {
    pub title: L,
    pub sub: L,
    pub path: &'static str,
    pub kind: Kind,
}
pub struct Group {
    pub title: L,
    pub desc: L,
    pub rows: &'static [Row],
}
pub struct Page {
    pub id: &'static str,
    pub groups: &'static [Group],
}

const fn r(title: L, sub: L, path: &'static str, kind: Kind) -> Row {
    Row { title, sub, path, kind }
}
const N: L = ("", "");
use Kind::*;

macro_rules! anim {
    ($en:expr, $de:expr, $p:expr) => {
        r(($en, $de), N, concat!("animations/", $p, "/off"), NotFlag)
    };
}
macro_rules! pointer_common {
    ($d:literal) => {
        [
            r(("Enabled", "Eingeschaltet"), N, concat!("input/", $d, "/off"), NotFlag),
            r(("Natural scrolling", "Natürliches Scrollen"), ("Content follows the movement", "Inhalt folgt der Bewegung"), concat!("input/", $d, "/natural-scroll"), Flag),
            r(("Pointer speed", "Zeigertempo"), ("-1 slowest, 1 fastest", "-1 am langsamsten, 1 am schnellsten"), concat!("input/", $d, "/accel-speed"), Spin(-1., 1., 0.05, 2, 0.)),
            r(("Acceleration", "Beschleunigung"), N, concat!("input/", $d, "/accel-profile"), Combo(ACCEL)),
            r(("Left-handed", "Linkshänder"), ("Swap left and right button", "Linke und rechte Taste tauschen"), concat!("input/", $d, "/left-handed"), Flag),
            r(("Middle-click emulation", "Mittelklick nachbilden"), ("Press both buttons at once", "Beide Tasten gleichzeitig drücken"), concat!("input/", $d, "/middle-emulation"), Flag),
        ]
    };
}
const ACCEL: &[(&str, L)] = &[("", ("Default", "Standard")), ("adaptive", ("Adaptive", "Adaptiv")), ("flat", ("Off (flat)", "Aus (flach)"))];
const POS: &[(&str, L)] = &[("left", ("Left", "Links")), ("right", ("Right", "Rechts")), ("top", ("Top", "Oben")), ("bottom", ("Bottom", "Unten"))];

pub const PAGES: &[Page] = &[
    Page {
        id: "layout",
        groups: &[
            Group {
                title: ("General", "Allgemein"),
                desc: N,
                rows: &[
                    r(("Gaps", "Abstände"), ("Space between windows in pixels", "Platz zwischen Fenstern in Pixeln"), "layout/gaps", Spin(0., 128., 1., 0, 16.)),
                    r(("Center focused column", "Aktive Spalte zentrieren"), N, "layout/center-focused-column", Combo(&[
                        ("never", ("Never", "Nie")), ("always", ("Always", "Immer")), ("on-overflow", ("When it does not fit", "Wenn sie nicht passt"))])),
                    r(("Center a single column", "Einzelne Spalte zentrieren"), N, "layout/always-center-single-column", Flag),
                    r(("Empty workspace above the first", "Leere Arbeitsfläche über der ersten"), N, "layout/empty-workspace-above-first", Flag),
                    r(("New columns", "Neue Spalten"), N, "layout/default-column-display", Combo(&[
                        ("normal", ("Stacked", "Gestapelt")), ("tabbed", ("Tabbed", "Als Tabs"))])),
                    r(("Background color", "Hintergrundfarbe"), ("Noctalia needs a transparent background for its wallpaper", "Noctalia braucht hier „transparent“ für das Hintergrundbild"), "layout/background-color", Color("#404040")),
                ],
            },
            Group {
                title: ("Column widths", "Spaltenbreiten"),
                desc: ("Share of the screen (0.5 = half) or pixels (800px), separated by spaces.", "Anteil am Bildschirm (0.5 = halb) oder Pixel (800px), mit Leerzeichen getrennt."),
                rows: &[
                    r(("Default width for new windows", "Standardbreite neuer Fenster"), N, "layout/default-column-width", Sizes),
                    r(("Widths to switch through", "Breiten zum Durchschalten"), N, "layout/preset-column-widths", Sizes),
                    r(("Window heights to switch through", "Fensterhöhen zum Durchschalten"), N, "layout/preset-window-heights", Sizes),
                ],
            },
            Group {
                title: ("Focus ring", "Fokusring"),
                desc: ("Drawn around the focused window.", "Wird um das aktive Fenster gezeichnet."),
                rows: &[
                    r(("Enabled", "Eingeschaltet"), N, "layout/focus-ring", Section(true)),
                    r(("Width", "Breite"), N, "layout/focus-ring/width", Spin(0., 32., 0.5, 1, 4.)),
                    r(("Active color", "Farbe aktiv"), N, "layout/focus-ring/active-color", Color("#7fc8ff")),
                    r(("Inactive color", "Farbe inaktiv"), N, "layout/focus-ring/inactive-color", Color("#505050")),
                    r(("Urgent color", "Farbe dringend"), N, "layout/focus-ring/urgent-color", Color("#9b0000")),
                ],
            },
            Group {
                title: ("Border", "Rahmen"),
                desc: ("Takes up space and is visible on every window.", "Nimmt Platz ein und ist an jedem Fenster sichtbar."),
                rows: &[
                    r(("Enabled", "Eingeschaltet"), N, "layout/border", Section(false)),
                    r(("Width", "Breite"), N, "layout/border/width", Spin(0., 32., 0.5, 1, 4.)),
                    r(("Active color", "Farbe aktiv"), N, "layout/border/active-color", Color("#ffc87f")),
                    r(("Inactive color", "Farbe inaktiv"), N, "layout/border/inactive-color", Color("#505050")),
                    r(("Urgent color", "Farbe dringend"), N, "layout/border/urgent-color", Color("#9b0000")),
                ],
            },
            Group {
                title: ("Shadow", "Schatten"),
                desc: N,
                rows: &[
                    r(("Enabled", "Eingeschaltet"), N, "layout/shadow", Section(false)),
                    r(("Softness", "Weichheit"), N, "layout/shadow/softness", Spin(0., 200., 1., 0, 30.)),
                    r(("Spread", "Ausdehnung"), N, "layout/shadow/spread", Spin(-100., 100., 1., 0, 5.)),
                    r(("Color", "Farbe"), N, "layout/shadow/color", Color("#00000077")),
                ],
            },
            Group {
                title: ("Tab indicator", "Tab-Anzeige"),
                desc: N,
                rows: &[
                    r(("Enabled", "Eingeschaltet"), N, "layout/tab-indicator", Section(true)),
                    r(("Hide with a single tab", "Bei nur einem Tab ausblenden"), N, "layout/tab-indicator/hide-when-single-tab", Flag),
                    r(("Place within column", "Innerhalb der Spalte"), N, "layout/tab-indicator/place-within-column", Flag),
                    r(("Position", "Position"), N, "layout/tab-indicator/position", Combo(POS)),
                    r(("Width", "Breite"), N, "layout/tab-indicator/width", Spin(0., 32., 1., 0, 4.)),
                    r(("Distance to window", "Abstand zum Fenster"), N, "layout/tab-indicator/gap", Spin(-32., 64., 1., 0, 5.)),
                    r(("Corner radius", "Eckenradius"), N, "layout/tab-indicator/corner-radius", Spin(0., 32., 1., 0, 0.)),
                ],
            },
            Group {
                title: ("Insert hint", "Einfüge-Vorschau"),
                desc: ("Shows where a dragged window will land.", "Zeigt, wo ein gezogenes Fenster landet."),
                rows: &[
                    r(("Enabled", "Eingeschaltet"), N, "layout/insert-hint", Section(true)),
                    r(("Color", "Farbe"), N, "layout/insert-hint/color", Color("#7fc8ff80")),
                ],
            },
            Group {
                title: ("Outer margins", "Außenränder"),
                desc: ("Extra space at the screen edges. Negative values let windows stick out.", "Zusätzlicher Platz am Bildschirmrand. Negative Werte lassen Fenster überstehen."),
                rows: &[
                    r(("Left", "Links"), N, "layout/struts/left", Spin(-200., 800., 1., 0, 0.)),
                    r(("Right", "Rechts"), N, "layout/struts/right", Spin(-200., 800., 1., 0, 0.)),
                    r(("Top", "Oben"), N, "layout/struts/top", Spin(-200., 800., 1., 0, 0.)),
                    r(("Bottom", "Unten"), N, "layout/struts/bottom", Spin(-200., 800., 1., 0, 0.)),
                ],
            },
        ],
    },
    Page {
        id: "animations",
        groups: &[
            Group {
                title: ("Animations", "Animationen"),
                desc: N,
                rows: &[
                    r(("Enabled", "Eingeschaltet"), N, "animations", Section(true)),
                    r(("Slowdown", "Verlangsamung"), ("1 = normal, smaller = faster, larger = slower", "1 = normal, kleiner = schneller, größer = langsamer"), "animations/slowdown", Spin(0.1, 10., 0.1, 1, 1.)),
                ],
            },
            Group {
                title: ("Single animations", "Einzelne Animationen"),
                desc: ("Curves and durations in your files are kept.", "Kurven und Dauer aus deinen Dateien bleiben erhalten."),
                rows: &[
                    anim!("Switch workspace", "Arbeitsfläche wechseln", "workspace-switch"),
                    anim!("Open window", "Fenster öffnen", "window-open"),
                    anim!("Close window", "Fenster schließen", "window-close"),
                    anim!("Scroll columns", "Spalten verschieben", "horizontal-view-movement"),
                    anim!("Move window", "Fenster bewegen", "window-movement"),
                    anim!("Resize window", "Fenstergröße ändern", "window-resize"),
                    anim!("Overview", "Übersicht", "overview-open-close"),
                    anim!("Window switcher", "Fensterwechsler", "recent-windows-close"),
                    anim!("Screenshot dialog", "Screenshot-Auswahl", "screenshot-ui-open"),
                    anim!("Config notification", "Config-Meldung", "config-notification-open-close"),
                    anim!("Exit dialog", "Beenden-Dialog", "exit-confirmation-open-close"),
                ],
            },
        ],
    },
    Page {
        id: "overview",
        groups: &[
            Group {
                title: ("Overview", "Übersicht"),
                desc: N,
                rows: &[
                    r(("Zoom", "Zoom"), ("Size of the workspaces", "Größe der Arbeitsflächen"), "overview/zoom", Spin(0.1, 0.75, 0.05, 2, 0.5)),
                    r(("Backdrop color", "Hintergrundfarbe"), N, "overview/backdrop-color", Color("#262626")),
                    r(("Shadow behind workspaces", "Schatten hinter Arbeitsflächen"), N, "overview/workspace-shadow", Section(true)),
                ],
            },
            Group {
                title: ("Hot corners", "Aktive Ecken"),
                desc: ("Move the pointer into a corner to open the overview. Without a selection niri uses the top left corner.", "Zeiger in die Ecke schieben öffnet die Übersicht. Ohne Auswahl nimmt niri oben links."),
                rows: &[
                    r(("Enabled", "Eingeschaltet"), N, "gestures/hot-corners/off", NotFlag),
                    r(("Top left", "Oben links"), N, "gestures/hot-corners/top-left", Flag),
                    r(("Top right", "Oben rechts"), N, "gestures/hot-corners/top-right", Flag),
                    r(("Bottom left", "Unten links"), N, "gestures/hot-corners/bottom-left", Flag),
                    r(("Bottom right", "Unten rechts"), N, "gestures/hot-corners/bottom-right", Flag),
                ],
            },
            Group {
                title: ("Window switcher (Alt+Tab)", "Fensterwechsler (Alt+Tab)"),
                desc: N,
                rows: &[
                    r(("Enabled", "Eingeschaltet"), N, "recent-windows", Section(true)),
                    r(("Delay before it opens (ms)", "Verzögerung beim Öffnen (ms)"), N, "recent-windows/open-delay-ms", Spin(0., 2000., 10., 0, 150.)),
                    r(("Preview height", "Höhe der Vorschau"), N, "recent-windows/previews/max-height", Spin(50., 2000., 10., 0, 480.)),
                    r(("Highlight color", "Farbe der Auswahl"), N, "recent-windows/highlight/active-color", Color("#999999")),
                    r(("Highlight corner radius", "Eckenradius der Auswahl"), N, "recent-windows/highlight/corner-radius", Spin(0., 64., 1., 0, 0.)),
                ],
            },
            Group {
                title: ("Drag windows to the screen edge", "Fenster an den Rand ziehen"),
                desc: N,
                rows: &[
                    r(("Edge width", "Breite des Randes"), N, "gestures/dnd-edge-view-scroll/trigger-width", Spin(0., 400., 5., 0, 30.)),
                    r(("Delay (ms)", "Verzögerung (ms)"), N, "gestures/dnd-edge-view-scroll/delay-ms", Spin(0., 2000., 10., 0, 100.)),
                    r(("Scroll speed", "Tempo"), N, "gestures/dnd-edge-view-scroll/max-speed", Spin(0., 10000., 100., 0, 1500.)),
                ],
            },
        ],
    },
    Page {
        id: "cursor",
        groups: &[Group {
            title: ("Cursor", "Mauszeiger"),
            desc: N,
            rows: &[
                r(("Theme", "Design"), N, "cursor/xcursor-theme", CursorTheme),
                r(("Size", "Größe"), N, "cursor/xcursor-size", Spin(8., 128., 1., 0, 24.)),
                r(("Hide while typing", "Beim Tippen ausblenden"), N, "cursor/hide-when-typing", Flag),
                r(("Hide after inactivity (ms)", "Nach Ruhe ausblenden (ms)"), ("0 = always visible", "0 = immer sichtbar"), "cursor/hide-after-inactive-ms", Spin(0., 60000., 500., 0, 0.)),
            ],
        }],
    },
    Page {
        id: "keyboard",
        groups: &[
            Group {
                title: ("Layout (XKB)", "Belegung (XKB)"),
                desc: ("For example layout „de“ with variant „nodeadkeys“. Several layouts: „de,us“.", "Zum Beispiel Belegung „de“ mit Variante „nodeadkeys“. Mehrere: „de,us“."),
                rows: &[
                    r(("Layout", "Belegung"), N, "input/keyboard/xkb/layout", Text),
                    r(("Variant", "Variante"), N, "input/keyboard/xkb/variant", Text),
                    r(("Options", "Optionen"), N, "input/keyboard/xkb/options", Text),
                    r(("Model", "Modell"), N, "input/keyboard/xkb/model", Text),
                ],
            },
            Group {
                title: ("Typing", "Tippen"),
                desc: N,
                rows: &[
                    r(("Repeat delay (ms)", "Wiederholverzögerung (ms)"), N, "input/keyboard/repeat-delay", Spin(50., 2000., 10., 0, 600.)),
                    r(("Repeat rate", "Wiederholrate"), ("Characters per second", "Zeichen pro Sekunde"), "input/keyboard/repeat-rate", Spin(1., 120., 1., 0, 25.)),
                    r(("Num Lock at startup", "Num-Taste beim Start an"), N, "input/keyboard/numlock", Flag),
                    r(("Remember layout", "Belegung merken"), N, "input/keyboard/track-layout", Combo(&[
                        ("global", ("For everything", "Für alles")), ("window", ("Per window", "Pro Fenster"))])),
                    r(("Mod key", "Mod-Taste"), ("„Mod“ in key bindings", "Steht für „Mod“ in Tastenkürzeln"), "input/mod-key", Combo(&[
                        ("super", ("Super (Windows)", "Super (Windows)")), ("alt", ("Alt", "Alt")), ("ctrl", ("Ctrl", "Strg"))])),
                    r(("Let other programs handle the power button", "Ein/Aus-Taste anderen Programmen überlassen"), N, "input/disable-power-key-handling", Flag),
                ],
            },
        ],
    },
    Page {
        id: "pointer",
        groups: &[
            Group {
                title: ("Focus", "Fokus"),
                desc: N,
                rows: &[
                    r(("Focus follows mouse", "Fokus folgt der Maus"), N, "input/focus-follows-mouse", Flag),
                    r(("Move pointer to focused window", "Zeiger zum aktiven Fenster bewegen"), N, "input/warp-mouse-to-focus", Flag),
                    r(("Same workspace shortcut jumps back", "Gleiches Arbeitsflächen-Kürzel springt zurück"), N, "input/workspace-auto-back-and-forth", Flag),
                ],
            },
            Group { title: ("Touchpad", "Touchpad"), desc: N, rows: &pointer_common!("touchpad") },
            Group {
                title: ("Touchpad: tapping and scrolling", "Touchpad: Tippen und Scrollen"),
                desc: N,
                rows: &[
                    r(("Tap to click", "Tippen zum Klicken"), N, "input/touchpad/tap", Flag),
                    r(("Keep dragging after lifting", "Ziehen nach Loslassen fortsetzen"), N, "input/touchpad/drag-lock", Flag),
                    r(("Off while typing", "Beim Tippen aus"), N, "input/touchpad/dwt", Flag),
                    r(("Off while using the trackpoint", "Bei Trackpoint-Nutzung aus"), N, "input/touchpad/dwtp", Flag),
                    r(("Off when a mouse is connected", "Bei angeschlossener Maus aus"), N, "input/touchpad/disabled-on-external-mouse", Flag),
                    r(("Scroll method", "Scrollmethode"), N, "input/touchpad/scroll-method", Combo(&[
                        ("", ("Default", "Standard")), ("two-finger", ("Two fingers", "Zwei Finger")), ("edge", ("Edge", "Rand")),
                        ("on-button-down", ("Button held", "Taste gedrückt")), ("no-scroll", ("Off", "Aus"))])),
                    r(("Scroll speed", "Scrolltempo"), N, "input/touchpad/scroll-factor", Spin(0.1, 10., 0.1, 2, 1.)),
                    r(("Click method", "Klickmethode"), N, "input/touchpad/click-method", Combo(&[
                        ("", ("Default", "Standard")), ("button-areas", ("Button areas", "Tastenbereiche")), ("clickfinger", ("Number of fingers", "Fingeranzahl"))])),
                ],
            },
            Group { title: ("Mouse", "Maus"), desc: N, rows: &pointer_common!("mouse") },
            Group {
                title: N,
                desc: N,
                rows: &[r(("Mouse wheel speed", "Mausrad-Tempo"), N, "input/mouse/scroll-factor", Spin(0.1, 10., 0.1, 2, 1.))],
            },
            Group { title: ("Trackpoint", "Trackpoint"), desc: N, rows: &pointer_common!("trackpoint") },
        ],
    },
    Page {
        id: "misc",
        groups: &[
            Group {
                title: ("General", "Allgemein"),
                desc: N,
                rows: &[
                    r(("No title bars from programs", "Keine Titelleisten von Programmen"), ("Programs must be restarted", "Programme müssen neu gestartet werden"), "prefer-no-csd", Flag),
                    r(("Screenshot path", "Speicherort für Screenshots"), ("Empty = only to the clipboard", "Leer = nur in die Zwischenablage"), "screenshot-path", Text),
                    r(("Skip shortcut overview at startup", "Kürzel-Übersicht beim Start überspringen"), N, "hotkey-overlay/skip-at-startup", Flag),
                    r(("Hide unbound entries in the shortcut overview", "Nicht belegte Einträge dort ausblenden"), N, "hotkey-overlay/hide-not-bound", Flag),
                    r(("Disable middle-click paste", "Einfügen per Mittelklick aus"), N, "clipboard/disable-primary", Flag),
                    r(("Hide config error message", "Meldung bei Config-Fehlern ausblenden"), N, "config-notification/disable-failed", Flag),
                ],
            },
            Group {
                title: ("X11 programs", "X11-Programme"),
                desc: ("Needs xwayland-satellite.", "Benötigt xwayland-satellite."),
                rows: &[r(("Enabled", "Eingeschaltet"), N, "xwayland-satellite", Section(true))],
            },
            Group {
                title: ("Troubleshooting", "Problembehebung"),
                desc: ("Only change these if something does not work.", "Nur ändern, wenn etwas nicht funktioniert."),
                rows: &[
                    r(("Keep laptop panel on with closed lid", "Laptop-Bildschirm bei geschlossenem Deckel anlassen"), N, "debug/keep-laptop-panel-on-when-lid-is-closed", Flag),
                    r(("No hardware cursor", "Kein Hardware-Mauszeiger"), ("Helps with a stuttering pointer", "Hilft bei ruckelndem Zeiger"), "debug/disable-cursor-plane", Flag),
                    r(("No direct scanout", "Kein direktes Scanout"), ("Helps with flickering in fullscreen", "Hilft bei Flackern im Vollbild"), "debug/disable-direct-scanout", Flag),
                    r(("Skip cursor-only updates with VRR", "Reine Zeiger-Updates bei VRR überspringen"), N, "debug/skip-cursor-only-updates-during-vrr", Flag),
                    r(("Keep color depth unchanged", "Farbtiefe nicht ändern"), ("Helps if a monitor stays black", "Hilft, wenn ein Bildschirm schwarz bleibt"), "debug/keep-max-bpc-unchanged", Flag),
                ],
            },
        ],
    },
];

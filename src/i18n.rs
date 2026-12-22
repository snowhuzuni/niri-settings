//! Deutsch/Englisch, gewählt über die Locale.
use std::sync::OnceLock;

pub fn german() -> bool {
    static G: OnceLock<bool> = OnceLock::new();
    *G.get_or_init(|| {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
            .is_some_and(|v| v.starts_with("de"))
    })
}

/// `t("English", "Deutsch")`
pub fn t(en: &'static str, de: &'static str) -> &'static str {
    if german() { de } else { en }
}

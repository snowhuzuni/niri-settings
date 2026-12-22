//! Verbindung zum laufenden niri über den Socket (braucht kein `niri`-Programm im PATH).
use crate::i18n::t;
use crate::store::OutputId;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

pub fn request(req: &Value) -> Result<Value, String> {
    let path = std::env::var("NIRI_SOCKET")
        .map_err(|_| t("niri is not running or the app was not started inside niri", "niri läuft nicht oder die App wurde nicht in niri gestartet").to_string())?;
    let mut s = UnixStream::connect(path).map_err(|e| format!("niri: {e}"))?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    s.write_all(format!("{req}\n").as_bytes()).map_err(|e| format!("niri: {e}"))?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(|e| format!("niri: {e}"))?;
    let v: Value = serde_json::from_str(&line).map_err(|e| format!("niri: {e}"))?;
    match v.get("Ok") {
        Some(ok) => Ok(ok.clone()),
        None => Err(format!("niri: {}", v["Err"].as_str().unwrap_or("?"))),
    }
}

/// Programm über niri starten: bekommt die saubere Umgebung der Sitzung statt der des AppImages.
pub fn spawn(cmd: &[&str]) -> Result<(), String> {
    request(&json!({"Action": {"Spawn": {"command": cmd}}})).map(|_| ())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mode {
    pub w: i32,
    pub h: i32,
    /// Millihertz
    pub hz: i64,
    pub preferred: bool,
}
impl Mode {
    /// Genau drei Nachkommastellen: niri vergleicht exakt.
    pub fn config(&self) -> String {
        format!("{}x{}@{}.{:03}", self.w, self.h, self.hz / 1000, self.hz % 1000)
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Logical {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: f64,
    pub transform: String,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub id: OutputId,
    pub phys: Option<(i32, i32)>,
    pub modes: Vec<Mode>,
    pub current: Option<usize>,
    pub custom: bool,
    pub vrr: bool,
    pub vrr_on: bool,
    pub logical: Option<Logical>,
}
impl Output {
    pub fn title(&self) -> String {
        let known = |s: &str| !s.is_empty() && s != "Unknown";
        // niri meldet unbekannte Hersteller als "PNP(AOC)"
        let make = self.id.make.strip_prefix("PNP(").and_then(|m| m.strip_suffix(')')).unwrap_or(&self.id.make);
        match (known(make), known(&self.id.model)) {
            (true, true) => format!("{make} {}", self.id.model),
            (false, true) => self.id.model.clone(),
            _ => self.id.connector.clone(),
        }
    }
    pub fn internal(&self) -> bool {
        ["eDP", "LVDS", "DSI"].iter().any(|p| self.id.connector.starts_with(p))
    }
    pub fn preferred(&self) -> Option<Mode> {
        self.modes.iter().find(|m| m.preferred).or(self.modes.first()).copied()
    }
}

/// Bildschirm, von dem nur der Name bekannt ist.
pub fn bare(id: &OutputId) -> Output {
    Output { id: id.clone(), phys: None, modes: vec![], current: None, custom: false, vrr: false, vrr_on: false, logical: None }
}
pub fn parse_outputs(v: &Value) -> Vec<Output> {
    let int = |v: &Value| v.as_i64().unwrap_or(0) as i32;
    let mut out: Vec<Output> = v["Outputs"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, o)| {
            let modes: Vec<Mode> = o["modes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|m| Mode { w: int(&m["width"]), h: int(&m["height"]), hz: m["refresh_rate"].as_i64().unwrap_or(0), preferred: m["is_preferred"] == true })
                .collect();
            let s = |k: &str| o[k].as_str().unwrap_or("").to_string();
            let l = &o["logical"];
            Output {
                id: OutputId { connector: name.clone(), make: s("make"), model: s("model"), serial: o["serial"].as_str().map(String::from) },
                phys: o["physical_size"].as_array().filter(|a| a.len() == 2).map(|a| (int(&a[0]), int(&a[1]))),
                current: o["current_mode"].as_u64().map(|i| i as usize).filter(|i| *i < modes.len()),
                custom: o["is_custom_mode"] == true,
                modes,
                vrr: o["vrr_supported"] == true,
                vrr_on: o["vrr_enabled"] == true,
                logical: l.is_object().then(|| Logical {
                    x: int(&l["x"]),
                    y: int(&l["y"]),
                    w: int(&l["width"]),
                    h: int(&l["height"]),
                    scale: l["scale"].as_f64().unwrap_or(1.),
                    transform: match l["transform"].as_str().unwrap_or("Normal") {
                        "Normal" => "normal".into(),
                        // IPC schreibt "Flipped90", die Config "flipped-90".
                        x => x.to_lowercase().replace("flipped-", "flipped").replacen("flipped", "flipped-", 1).trim_end_matches('-').to_string(),
                    },
                }),
            }
        })
        .collect();
    out.sort_by(|a, b| a.id.connector.cmp(&b.id.connector));
    out
}
pub fn outputs() -> Result<Vec<Output>, String> {
    Ok(parse_outputs(&request(&json!("Outputs"))?))
}
/// (app_id, Titel) der offenen Fenster
pub fn windows() -> Vec<(String, String)> {
    let v = request(&json!("Windows")).unwrap_or_default();
    let mut w: Vec<_> = v["Windows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|w| (w["app_id"].as_str().unwrap_or("").to_string(), w["title"].as_str().unwrap_or("").to_string()))
        .filter(|w| !w.0.is_empty() && w.0 != crate::APP_ID)
        .collect();
    w.sort();
    w.dedup_by(|a, b| a.0 == b.0);
    w
}
pub fn version() -> Option<(u32, u32)> {
    let v = request(&json!("Version")).ok()?;
    let mut n = v["Version"].as_str()?.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok());
    Some((n.next()?, n.next()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse() {
        let v = json!({"Outputs": {"DP-1": {"make":"Dell","model":"U","serial":null,"physical_size":[600,340],
            "modes":[{"width":2560,"height":1440,"refresh_rate":59951,"is_preferred":true}],"current_mode":0,
            "vrr_supported":true,"vrr_enabled":false,"logical":{"x":0,"y":0,"width":1440,"height":2560,"scale":1.0,"transform":"Flipped90"}},
            "HDMI-A-1":{"make":"Unknown","model":"Unknown","modes":[],"current_mode":null,"logical":null}}});
        let o = parse_outputs(&v);
        assert_eq!(o[0].modes[0].config(), "2560x1440@59.951");
        assert_eq!(o[0].logical.as_ref().unwrap().transform, "flipped-90");
        assert_eq!(o[1].title(), "HDMI-A-1");
        assert!(o[1].logical.is_none());
        for (a, b) in [("Normal", "normal"), ("90", "90"), ("Flipped", "flipped"), ("Flipped180", "flipped-180")] {
            let mut w = v.clone();
            w["Outputs"]["DP-1"]["logical"]["transform"] = json!(a);
            assert_eq!(parse_outputs(&w)[0].logical.as_ref().unwrap().transform, b);
        }
    }
    #[test]
    fn mode_digits() {
        assert_eq!(Mode { w: 1, h: 2, hz: 60008, preferred: false }.config(), "1x2@60.008");
    }
}

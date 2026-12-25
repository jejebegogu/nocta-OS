//! Wetter über Open-Meteo (frei für private Nutzung, ohne Schlüssel). Nocta fragt nur, wenn der
//! Nutzer selbst einen Ort eingetragen hat, und schickt dann nur dessen gerundete Koordinaten.
//! Ort: `~/.config/nocta/weather` (JSON), letzte Antwort: `~/.cache/nocta/weather.json`.

use nocta_i18n::tr;
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

impl Place {
    fn path() -> Option<PathBuf> {
        crate::config_dir().map(|d| d.join("weather"))
    }
    pub fn load() -> Option<Place> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(Self::path()?).ok()?).ok()?;
        Self::from_json(&v)
    }
    pub fn from_json(v: &Value) -> Option<Place> {
        let (lat, lon) = (v["lat"].as_f64()?, v["lon"].as_f64()?);
        let ok = lat.abs() <= 90.0 && lon.abs() <= 180.0;
        ok.then(|| Place { name: v["name"].as_str().unwrap_or("").chars().take(60).collect(), lat, lon })
    }
    pub fn json(&self) -> Value {
        json!({"name": self.name, "lat": self.lat, "lon": self.lon})
    }
    pub fn save(&self) -> std::io::Result<()> {
        Self::path().map_or(Ok(()), |p| crate::write_atomic(&p, &self.json().to_string()))
    }
    /// Ort vergessen: danach geht keine Anfrage mehr hinaus
    pub fn clear() {
        if let Some(p) = Self::path() {
            let _ = std::fs::remove_file(p);
        }
        if let Some(p) = cache() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Bild zum Wetter
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear,
    Partly,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Storm,
}

/// WMO-Wettercode → Bild und Beschreibung
pub fn describe(code: i64) -> (Sky, &'static str) {
    match code {
        0 => (Sky::Clear, tr("Klar")),
        1 => (Sky::Clear, tr("Überwiegend klar")),
        2 => (Sky::Partly, tr("Teils bewölkt")),
        3 => (Sky::Cloudy, tr("Bedeckt")),
        45 | 48 => (Sky::Fog, tr("Nebel")),
        51..=55 => (Sky::Rain, tr("Nieselregen")),
        56 | 57 | 66 | 67 => (Sky::Rain, tr("Gefrierender Regen")),
        61 => (Sky::Rain, tr("Leichter Regen")),
        63 => (Sky::Rain, tr("Regen")),
        65 => (Sky::Rain, tr("Starker Regen")),
        71..=77 => (Sky::Snow, tr("Schnee")),
        80..=82 => (Sky::Rain, tr("Regenschauer")),
        85 | 86 => (Sky::Snow, tr("Schneeschauer")),
        95..=99 => (Sky::Storm, tr("Gewitter")),
        _ => (Sky::Cloudy, tr("Unbekannt")),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    /// „Mo.“
    pub name: String,
    pub code: i64,
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    pub place: String,
    pub temp: f64,
    pub feels: f64,
    pub wind: f64,
    pub humidity: f64,
    pub code: i64,
    pub day: bool,
    pub days: Vec<Day>,
    /// Zeitpunkt der Antwort (Sekunden seit 1970)
    pub at: i64,
}

fn cache() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .map(|d| d.join("nocta/weather.json"))
}

/// Antwort von Open-Meteo lesen
pub fn parse(v: &Value, place: &str, at: i64) -> Option<Weather> {
    use chrono::Datelike;
    let c = &v["current"];
    let d = &v["daily"];
    let names = ["Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa.", "So."];
    let days = d["time"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, t)| {
            let date = chrono::NaiveDate::parse_from_str(t.as_str()?, "%Y-%m-%d").ok()?;
            Some(Day {
                name: tr(names[date.weekday().num_days_from_monday() as usize]).into(),
                code: d["weather_code"][i].as_i64()?,
                min: d["temperature_2m_min"][i].as_f64()?,
                max: d["temperature_2m_max"][i].as_f64()?,
            })
        })
        .collect();
    Some(Weather {
        place: place.into(),
        temp: c["temperature_2m"].as_f64()?,
        feels: c["apparent_temperature"].as_f64().or(c["temperature_2m"].as_f64())?,
        wind: c["wind_speed_10m"].as_f64().unwrap_or(0.0),
        humidity: c["relative_humidity_2m"].as_f64().unwrap_or(0.0),
        code: c["weather_code"].as_i64()?,
        day: c["is_day"].as_i64() != Some(0),
        days,
        at,
    })
}

/// HTTPS-Abfrage; Adressen lassen sich für Tests ersetzen
fn get(base_env: &str, base: &str, params: &[(&str, String)]) -> Option<Value> {
    let base = std::env::var(base_env).unwrap_or_else(|_| base.into());
    let mut cmd = std::process::Command::new("curl");
    cmd.args(["-sfG", "--proto", "=https,file", "--max-time", "10", "--max-filesize", "1000000"]);
    for (k, v) in params {
        cmd.arg("--data-urlencode").arg(format!("{k}={v}"));
    }
    let out = cmd.arg("--").arg(base).output().ok()?;
    out.status.success().then(|| serde_json::from_slice(&out.stdout).ok()).flatten()
}

/// Aktuelles Wetter: aus dem Zwischenspeicher (bis 20 Minuten alt), sonst frisch geladen.
/// Ohne Netz bleibt die letzte Antwort bis zu 6 Stunden stehen.
pub fn load(place: &Place, now: i64) -> Option<Weather> {
    let stored = cache().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let stored = stored.filter(|v| Place::from_json(&v["place"]).as_ref() == Some(place));
    let age = stored.as_ref().and_then(|v| v["at"].as_i64()).map_or(i64::MAX, |t| (now - t).max(0));
    let old = |max: i64| stored.as_ref().filter(|_| age < max).and_then(|v| parse(&v["data"], &place.name, now - age));
    if let Some(w) = old(20 * 60) {
        return Some(w);
    }
    let fresh = get(
        "NOCTA_WEATHER_URL",
        "https://api.open-meteo.com/v1/forecast",
        &[
            // Zwei Nachkommastellen (rund 1 km) reichen und verraten nicht die Hausnummer
            ("latitude", format!("{:.2}", place.lat)),
            ("longitude", format!("{:.2}", place.lon)),
            ("current", "temperature_2m,apparent_temperature,relative_humidity_2m,is_day,weather_code,wind_speed_10m".into()),
            ("daily", "weather_code,temperature_2m_max,temperature_2m_min".into()),
            ("timezone", "auto".into()),
            ("forecast_days", "5".into()),
        ],
    );
    match fresh.as_ref().and_then(|v| parse(v, &place.name, now)) {
        Some(w) => {
            if let Some(p) = cache() {
                let _ = crate::write_atomic(&p, &json!({"at": now, "place": place.json(), "data": fresh}).to_string());
            }
            Some(w)
        }
        None => old(6 * 3600),
    }
}

/// Orte zu einem Namen suchen: (Anzeige, Ort)
pub fn search(name: &str) -> Option<Vec<(String, Place)>> {
    let v = get(
        "NOCTA_GEOCODING_URL",
        "https://geocoding-api.open-meteo.com/v1/search",
        &[("name", name.trim().into()), ("count", "6".into()), ("language", "de".into()), ("format", "json".into())],
    )?;
    Some(parse_places(&v))
}

fn parse_places(v: &Value) -> Vec<(String, Place)> {
    let list = v["results"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter_map(|r| {
            let name = r["name"].as_str()?.to_string();
            let mut parts = vec![name.clone()];
            for k in ["admin1", "country"] {
                if let Some(s) = r[k].as_str().filter(|s| !parts.iter().any(|p| p == s)) {
                    parts.push(s.into());
                }
            }
            Some((parts.join(", "), Place { name, lat: r["latitude"].as_f64()?, lon: r["longitude"].as_f64()? }))
        })
        .collect()
}

/// „−3°“
pub fn degrees(t: f64) -> String {
    let r = t.round() as i64;
    if r < 0 {
        format!("−{}°", -r)
    } else {
        format!("{r}°")
    }
}

/// Beispielantwort im Format von Open-Meteo (Tests, Vorschaubilder)
pub const SAMPLE: &str = r#"{"current":{"time":"2026-12-24T10:00","interval":900,"temperature_2m":-2.6,"apparent_temperature":-6.1,
"relative_humidity_2m":81,"is_day":1,"weather_code":73,"wind_speed_10m":14.4},"daily":{"time":["2026-12-24","2026-12-25","2026-12-26",
"2026-12-27","2026-12-28"],"weather_code":[73,3,0,61,95],"temperature_2m_max":[-1.2,0.4,3.8,6.1,7.9],"temperature_2m_min":[-5.9,-4.4,-2.0,1.2,3.3]}}"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_open_meteo() {
        let w = parse(&serde_json::from_str(SAMPLE).unwrap(), "Köln", 7).unwrap();
        assert_eq!((degrees(w.temp), degrees(w.feels), w.day), ("−3°".into(), "−6°".into(), true));
        assert_eq!(describe(w.code), (Sky::Snow, "Schnee"));
        assert_eq!(w.days.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["Do.", "Fr.", "Sa.", "So.", "Mo."]);
        assert!(parse(&json!({"error": true}), "x", 0).is_none());
        assert_eq!(degrees(-0.4), "0°");
    }

    #[test]
    fn places_need_valid_coordinates() {
        let v = json!({"results": [
            {"name": "Köln", "latitude": 50.93, "longitude": 6.95, "admin1": "Nordrhein-Westfalen", "country": "Deutschland"},
            {"name": "Berlin", "latitude": 52.52, "longitude": 13.41, "admin1": "Berlin", "country": "Deutschland"}, {"name": "ohne"}]});
        let p = parse_places(&v);
        assert_eq!(
            p.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(),
            ["Köln, Nordrhein-Westfalen, Deutschland", "Berlin, Deutschland"]
        );
        assert!(parse_places(&json!({})).is_empty());
        assert!(Place::from_json(&json!({"lat": 123.0, "lon": 0.0})).is_none());
    }
}

//! Echte App-Symbole für die beliebten Apps (D-057): Sie liegen nicht im Repository, sondern
//! werden zur Laufzeit aus der offiziellen Quelle geladen und im Benutzerkonto zwischengespeichert
//! (`~/.cache/nocta/brand-icons/<app>.png`): Flathub-Katalog (Steam, Discord, Spotify, Obsidian),
//! Webseite des Herstellers (WhatsApp Web, Claude, ChatGPT) bzw. das GitHub-Profil des
//! Herstellers (ArtCraft). Ohne Internet bleibt der Platzhalter.
//!
//! Damit Dock, Starter und Alt+Tab das Symbol auch für Nocta-eigene Einträge zeigen (WhatsApp
//! als Web-App, „… installieren“-Verknüpfungen), wird für sie eine Kopie des Desktop-Eintrags mit
//! dem Bildpfad unter `~/.local/share/applications` abgelegt; sie überdeckt die Systemdatei.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

pub enum Source {
    /// App-ID im Flathub-Katalog
    Flathub(&'static str),
    /// Startseite: Symbol aus `apple-touch-icon` bzw. Web-App-Manifest, sonst /apple-touch-icon.png
    Site(&'static str),
    /// Fertige Bildadresse (PNG)
    Url(&'static str),
}

pub struct Brand {
    pub id: &'static str,
    pub source: Source,
    /// Nocta-eigene Desktop-Einträge, die das Symbol bekommen
    pub desktop_ids: &'static [&'static str],
}

pub const BRANDS: &[Brand] = &[
    Brand { id: "steam", source: Source::Flathub("com.valvesoftware.Steam"), desktop_ids: &["nocta-steam-install"] },
    Brand { id: "discord", source: Source::Flathub("com.discordapp.Discord"), desktop_ids: &[] },
    Brand { id: "spotify", source: Source::Flathub("com.spotify.Client"), desktop_ids: &[] },
    Brand { id: "obsidian", source: Source::Flathub("md.obsidian.Obsidian"), desktop_ids: &[] },
    Brand { id: "obs", source: Source::Flathub("com.obsproject.Studio"), desktop_ids: &[] },
    Brand { id: "gimp", source: Source::Flathub("org.gimp.GIMP"), desktop_ids: &[] },
    Brand { id: "azahar", source: Source::Flathub("org.azahar_emu.Azahar"), desktop_ids: &[] },
    Brand { id: "whatsapp", source: Source::Site("https://web.whatsapp.com/"), desktop_ids: &["nocta-whatsapp"] },
    Brand { id: "claude", source: Source::Site("https://claude.ai/"), desktop_ids: &["nocta-install-claude"] },
    Brand { id: "chatgpt", source: Source::Site("https://chatgpt.com/"), desktop_ids: &["nocta-install-chatgpt"] },
    Brand { id: "artcraft", source: Source::Url("https://github.com/storytold.png?size=256"), desktop_ids: &["nocta-install-artcraft"] },
];

/// Höchstens so alt, dann neu laden (Hersteller ändern ihr Logo selten)
const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
const MAX_BYTES: &str = "2000000";

pub fn cache_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("nocta/brand-icons"))
}

/// Pfad des zwischengespeicherten Symbols, falls vorhanden
pub fn cached(id: &str) -> Option<PathBuf> {
    let p = cache_dir()?.join(format!("{id}.png"));
    p.is_file().then_some(p)
}

fn fresh(p: &Path) -> bool {
    std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| SystemTime::now().duration_since(t).unwrap_or_default() < MAX_AGE)
}

fn curl(url: &str, out: Option<&Path>) -> Option<Vec<u8>> {
    let mut c = Command::new("curl");
    c.args(["-fsSL", "--max-time", "15", "--max-filesize", MAX_BYTES, "--proto", "=https", "-A", "Mozilla/5.0 (X11; Linux x86_64) Nocta"]);
    if let Some(o) = out {
        c.arg("-o").arg(o);
    }
    let r = c.arg(url).output().ok()?;
    r.status.success().then_some(r.stdout)
}

/// Erstes `href` eines `<link rel="…">` mit passendem rel (einfacher Textscan, reicht für Kopfzeilen)
fn link_href(html: &str, rel: &str) -> Option<String> {
    for tag in html.split("<link").skip(1) {
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        let attr = |name: &str| {
            let i = tag.find(&format!("{name}="))? + name.len() + 1;
            let q = tag[i..].chars().next()?;
            let rest = &tag[i + 1..];
            Some(rest[..rest.find(q)?].to_string())
        };
        if attr("rel").is_some_and(|r| r.split_whitespace().any(|x| x == rel)) {
            return attr("href");
        }
    }
    None
}

/// Relative Adresse gegen eine Basis auflösen (nur was Webseiten hier brauchen)
pub fn resolve(base: &str, href: &str) -> String {
    if href.starts_with("https://") {
        return href.to_string();
    }
    if let Some(rest) = href.strip_prefix("//") {
        return format!("https://{rest}");
    }
    let origin_end = base.find("://").map(|i| i + 3).and_then(|i| base[i..].find('/').map(|j| i + j)).unwrap_or(base.len());
    if href.starts_with('/') {
        return format!("{}{href}", &base[..origin_end]);
    }
    let dir_end = base.rfind('/').filter(|&i| i >= origin_end).map(|i| i + 1).unwrap_or(base.len());
    format!("{}{href}", &base[..dir_end])
}

/// Größtes PNG-Symbol eines Web-App-Manifests
fn manifest_icon(manifest: &str, base: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(manifest).ok()?;
    let size = |s: &str| s.split_whitespace().filter_map(|x| x.split('x').next()?.parse::<u32>().ok()).max().unwrap_or(0);
    v["icons"]
        .as_array()?
        .iter()
        .filter(|i| i["type"].as_str().is_none_or(|t| t == "image/png"))
        .filter_map(|i| Some((size(i["sizes"].as_str().unwrap_or("")), i["src"].as_str()?)))
        .max_by_key(|(s, _)| *s)
        .map(|(_, src)| resolve(base, src))
}

fn candidates(src: &Source) -> Vec<String> {
    match src {
        Source::Url(u) => vec![u.to_string()],
        Source::Flathub(id) => {
            let mut v = Vec::new();
            // Katalog-Schnittstelle nennt die aktuelle Bildadresse
            if let Some(body) = curl(&format!("https://flathub.org/api/v2/appstream/{id}"), None) {
                if let Some(icon) =
                    serde_json::from_slice::<serde_json::Value>(&body).ok().and_then(|j| j["icon"].as_str().map(String::from))
                {
                    v.push(icon);
                }
            }
            v.push(format!("https://dl.flathub.org/repo/appstream/x86_64/icons/128x128/{id}.png"));
            v
        }
        Source::Site(home) => site_candidates(home),
    }
}

/// Bildadressen einer Startseite: apple-touch-icon, größtes PNG im Web-App-Manifest, Standardpfad
fn site_candidates(home: &str) -> Vec<String> {
    let mut v = Vec::new();
    if let Some(html) = curl(home, None).map(|b| String::from_utf8_lossy(&b).into_owned()) {
        for rel in ["apple-touch-icon", "apple-touch-icon-precomposed"] {
            if let Some(h) = link_href(&html, rel) {
                v.push(resolve(home, &h));
            }
        }
        if let Some(m) = link_href(&html, "manifest").map(|h| resolve(home, &h)) {
            if let Some(icon) = curl(&m, None).and_then(|b| manifest_icon(&String::from_utf8_lossy(&b), &m)) {
                v.push(icon);
            }
        }
    }
    v.push(resolve(home, "/apple-touch-icon.png"));
    v
}

/// github.com/<Besitzer>[/…] → Profilbild des Besitzers (wie bei ArtCraft)
pub fn github_avatar(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://github.com/").or_else(|| url.strip_prefix("https://www.github.com/"))?;
    let owner = rest.split(['/', '?', '#']).next().filter(|o| !o.is_empty())?;
    Some(format!("https://github.com/{owner}.png?size=128"))
}

/// Dateiname im Zwischenspeicher für eine Adresse: „site-<host><pfad>“ ohne Sonderzeichen
pub fn cache_key(prefix: &str, url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest).trim_end_matches('/');
    let clean: String = rest.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).take(120).collect();
    format!("{prefix}-{}", clean.to_ascii_lowercase())
}

/// Symbol zu einer beliebigen Startseite (Windows-Apps im App-Center: PackageUrl aus dem Katalog)
/// bzw. zu einer fertigen Bildadresse (`direct`). Nur https; Fehlschläge werden einen Tag lang
/// gemerkt, damit eine Suche nicht jedes Mal dieselben Seiten abfragt.
pub fn icon_for_url(url: &str, direct: bool) -> Option<PathBuf> {
    let url = url.trim();
    let url = if let Some(r) = url.strip_prefix("http://") { format!("https://{r}") } else { url.to_string() };
    if !url.starts_with("https://") {
        return None;
    }
    // GitHub-Seiten haben alle dasselbe GitHub-Logo: dort das Profilbild des Herstellers nehmen
    let (url, direct) = match github_avatar(&url) {
        Some(a) if !direct => (a, true),
        _ => (url, direct),
    };
    let dir = cache_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let key = cache_key(if direct { "url" } else { "site" }, &url);
    let dest = dir.join(format!("{key}.png"));
    if dest.is_file() && fresh(&dest) {
        return Some(dest);
    }
    let miss = dir.join(format!(".{key}.none"));
    let day = Duration::from_secs(24 * 3600);
    if std::fs::metadata(&miss).and_then(|m| m.modified()).is_ok_and(|t| SystemTime::now().duration_since(t).unwrap_or_default() < day) {
        return dest.is_file().then_some(dest);
    }
    let tmp = dir.join(format!(".{key}.part"));
    let list = if direct { vec![url.clone()] } else { site_candidates(&url) };
    let mut ok = false;
    for u in list {
        if curl(&u, Some(&tmp)).is_some() && is_image(&tmp) {
            ok = std::fs::rename(&tmp, &dest).is_ok();
            break;
        }
    }
    let _ = std::fs::remove_file(&tmp);
    if !ok {
        let _ = std::fs::write(&miss, b"");
    }
    dest.is_file().then_some(dest)
}

/// PNG oder JPEG (Profilbilder von GitHub sind oft JPEG; Qt erkennt das Format am Inhalt)
fn is_image(p: &Path) -> bool {
    std::fs::read(p).is_ok_and(|b| b.starts_with(b"\x89PNG\r\n\x1a\n") || b.starts_with(&[0xFF, 0xD8, 0xFF]))
}

fn is_png(p: &Path) -> bool {
    std::fs::read(p).is_ok_and(|b| b.starts_with(b"\x89PNG\r\n\x1a\n"))
}

/// Symbol laden (falls nicht frisch im Zwischenspeicher) und Desktop-Einträge anpassen.
/// Gibt den Bildpfad zurück.
pub fn fetch(b: &Brand) -> Option<PathBuf> {
    let dir = cache_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let dest = dir.join(format!("{}.png", b.id));
    if !(dest.is_file() && fresh(&dest)) {
        let tmp = dir.join(format!(".{}.part", b.id));
        for url in candidates(&b.source) {
            if curl(&url, Some(&tmp)).is_some() && is_png(&tmp) {
                let _ = std::fs::rename(&tmp, &dest);
                break;
            }
        }
        let _ = std::fs::remove_file(&tmp);
    }
    let icon = dest.is_file().then_some(dest)?;
    for id in b.desktop_ids {
        patch_desktop(id, &icon);
    }
    Some(icon)
}

/// Systemeintrag `id` als Benutzerkopie mit `Icon=<Pfad>` ablegen (nur wenn es ihn gibt und die
/// Benutzerkopie nicht schon von Hand geändert wurde)
fn patch_desktop(id: &str, icon: &Path) {
    let Some(home) = std::env::var_os("HOME") else { return };
    let user = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(&home).join(".local/share"));
    let dest = user.join("applications").join(format!("{id}.desktop"));
    let marker = "X-Nocta-Brand-Icon=true";
    if let Ok(cur) = std::fs::read_to_string(&dest) {
        if !cur.contains(marker) {
            return;
        }
    }
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let Some(src) = data.split(':').map(|d| Path::new(d).join("applications").join(format!("{id}.desktop"))).find(|p| p.is_file()) else {
        return;
    };
    let Ok(text) = std::fs::read_to_string(src) else { return };
    let out = with_icon(&text, icon, marker);
    let _ = std::fs::create_dir_all(dest.parent().unwrap_or(Path::new("/")));
    let _ = std::fs::write(dest, out);
}

/// `Icon=` im Abschnitt [Desktop Entry] ersetzen und die Markierung anhängen
pub fn with_icon(text: &str, icon: &Path, marker: &str) -> String {
    let mut out = String::new();
    let mut main = false;
    let mut done = false;
    for line in text.lines() {
        if line.starts_with('[') {
            if main && !done {
                out.push_str(&format!("Icon={}\n{marker}\n", icon.display()));
                done = true;
            }
            main = line.trim() == "[Desktop Entry]";
        }
        if main && (line.starts_with("Icon=") || line.starts_with("X-Nocta-Brand-Icon=")) {
            if !done {
                out.push_str(&format!("Icon={}\n{marker}\n", icon.display()));
                done = true;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if main && !done {
        out.push_str(&format!("Icon={}\n{marker}\n", icon.display()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keys_are_safe_file_names() {
        assert_eq!(cache_key("site", "https://OpenAI.com/chatgpt/?x=1"), "site-openai.com_chatgpt");
        assert_eq!(cache_key("url", "https://a.b/i con.png"), "url-a.b_i_con.png");
        assert!(icon_for_url("ftp://example.org", false).is_none(), "nur https/http");
        assert_eq!(github_avatar("https://github.com/lencx/ChatGPT").as_deref(), Some("https://github.com/lencx.png?size=128"));
        assert_eq!(github_avatar("https://github.com/"), None);
        assert_eq!(github_avatar("https://example.org/github.com/x"), None);
    }

    #[test]
    fn finds_touch_icon_and_manifest_links() {
        let html = r#"<head><link rel="stylesheet" href="a.css"><link rel="apple-touch-icon" sizes="180x180" href="/img/touch.png"><link href='/m.json' rel='manifest'></head>"#;
        assert_eq!(link_href(html, "apple-touch-icon").as_deref(), Some("/img/touch.png"));
        assert_eq!(link_href(html, "manifest").as_deref(), Some("/m.json"));
        assert_eq!(link_href(html, "icon"), None);
    }

    #[test]
    fn resolves_relative_addresses() {
        assert_eq!(resolve("https://web.whatsapp.com/", "/img/x.png"), "https://web.whatsapp.com/img/x.png");
        assert_eq!(resolve("https://a.com/data/m.json", "icons/i.png"), "https://a.com/data/icons/i.png");
        assert_eq!(resolve("https://a.com", "/x.png"), "https://a.com/x.png");
        assert_eq!(resolve("https://a.com/", "//cdn.b.com/x.png"), "https://cdn.b.com/x.png");
    }

    #[test]
    fn picks_largest_png_from_manifest() {
        let m = r#"{"icons":[{"src":"s.png","sizes":"48x48","type":"image/png"},{"src":"/big.png","sizes":"512x512"},{"src":"v.svg","sizes":"1024x1024","type":"image/svg+xml"}]}"#;
        assert_eq!(manifest_icon(m, "https://a.com/x/m.json").as_deref(), Some("https://a.com/big.png"));
    }

    #[test]
    fn replaces_icon_only_in_main_section() {
        let d = "[Desktop Entry]\nName=W\nIcon=nocta-whatsapp\nExec=x\n[Desktop Action n]\nIcon=other\n";
        let o = with_icon(d, Path::new("/c/w.png"), "X-Nocta-Brand-Icon=true");
        assert!(o.contains("Icon=/c/w.png\nX-Nocta-Brand-Icon=true\n"), "{o}");
        assert!(o.contains("[Desktop Action n]\nIcon=other"), "{o}");
        assert!(!o.contains("Icon=nocta-whatsapp"));
        // zweimal anwenden ändert nichts mehr
        assert_eq!(with_icon(&o, Path::new("/c/w.png"), "X-Nocta-Brand-Icon=true"), o);
    }
}

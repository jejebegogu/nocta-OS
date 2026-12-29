//! Einstellungen → Terminal (D-197): Tasten, Schrift und Tab-Leiste des Nocta-Terminals sowie die
//! Aliase der Shell. Aliase stehen in einer eigenen Datei, die fish bzw. bash von selbst liest;
//! schon vorhandene in der Hauptdatei der Shell werden mit angezeigt und dort geändert.

use crate::shortcuts::normalize_step;
use nocta_design::terminal::{self as prefs, Prefs, ACTIONS};
use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shell {
    Fish,
    Bash,
}

struct Files {
    shell: Shell,
    /// Eigene Datei für Aliase, neue kommen hierhin
    main: PathBuf,
    /// Hauptdatei der Shell
    config: PathBuf,
}

fn files() -> Result<Files, String> {
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or(tr("Kein Konfigurationsordner"))?;
    let shell = std::env::var("SHELL").unwrap_or_default();
    match shell.rsplit('/').next().unwrap_or("") {
        "fish" | "" => {
            let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or(home.join(".config")).join("fish");
            Ok(Files { shell: Shell::Fish, main: base.join("conf.d/aliases.fish"), config: base.join("config.fish") })
        }
        "bash" => Ok(Files { shell: Shell::Bash, main: home.join(".bash_aliases"), config: home.join(".bashrc") }),
        other => Err(tf!(
            "Für die Shell „{other}“ gibt es hier keine Alias-Verwaltung.",
            "There is no alias editor for the shell “{other}” here."
        )),
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Alias {
    name: String,
    command: String,
}

/// Ein Wort nach den Regeln der Shell lesen; zurück kommen Inhalt und Rest
fn word(s: &str, shell: Shell) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut quote = None;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        match (quote, c) {
            (None, c) if c.is_whitespace() || c == ';' => return Some((out, &s[i..])),
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            // In '…' entwertet fish nur \ und ', bash gar nichts; in "…" beide \, " und $
            (Some('\''), '\\') if shell == Shell::Fish && matches!(it.peek(), Some((_, '\\' | '\''))) => out.push(it.next()?.1),
            (Some('"'), '\\') if matches!(it.peek(), Some((_, '\\' | '"' | '$'))) => out.push(it.next()?.1),
            (None, '\\') => out.push(it.next()?.1),
            (_, c) => out.push(c),
        }
    }
    quote.is_none().then_some((out, ""))
}

/// `alias name='befehl'` bzw. in fish auch `alias name 'befehl'`. Zeilen, die noch mehr tun,
/// bleiben unerkannt und damit unangetastet.
fn parse_line(line: &str, shell: Shell) -> Option<Alias> {
    let rest = line.trim_start().strip_prefix("alias")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let (first, rest) = word(rest.trim_start(), shell)?;
    let (name, command, rest) = match first.split_once('=') {
        Some((n, c)) => (n.to_string(), c.to_string(), rest),
        None if shell == Shell::Fish => {
            let (c, rest) = word(rest.trim_start(), shell)?;
            (first, c, rest)
        }
        None => return None,
    };
    let rest = rest.trim();
    (valid_name(&name) && !command.is_empty() && (rest.is_empty() || rest.starts_with('#'))).then_some(Alias { name, command })
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && !n.starts_with('-') && n.chars().all(|c| c.is_alphanumeric() || "_-.+:".contains(c))
}

fn format_line(a: &Alias, shell: Shell) -> String {
    let quoted = match shell {
        Shell::Fish => a.command.replace('\\', "\\\\").replace('\'', "\\'"),
        Shell::Bash => a.command.replace('\'', "'\\''"),
    };
    format!("alias {}='{quoted}'", a.name)
}

fn read(p: &Path) -> Result<String, String> {
    match std::fs::read_to_string(p) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        // Nicht lesbar heißt auch: nicht überschreiben
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

fn write(p: &Path, text: &str) -> Result<(), String> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(p, text).map_err(|e| format!("{}: {e}", p.display()))
}

const HEADER: &str = "# Aliase (Nocta: Einstellungen → Terminal). Je Zeile: alias name='befehl'\n";

/// So viele Ordner hoch reichen die Punkte-Aliase
const UP_MAX: usize = 16;

/// Aliase, die ab Werk in der Alias-Datei stehen: `..` geht einen Ordner hoch, jeder weitere Punkt
/// einen mehr. Ein einziges `cd` statt mehrerer, damit `cd -` zum Ausgangsordner zurückführt.
fn defaults() -> Vec<Alias> {
    let alias = |name: String, command: String| Alias { name, command };
    (1..=UP_MAX)
        .map(|n| alias(".".repeat(n + 1), format!("cd {}", vec![".."; n].join("/"))))
        .chain([alias("ll".into(), "ls -lh".into()), alias("la".into(), "ls -lah".into())])
        .collect()
}

/// Mitgelieferte Aliase einmalig eintragen. Danach gehört die Datei dem Benutzer: Was er löscht,
/// kommt auch nach einem Update nicht wieder.
pub fn add_defaults() -> Result<(), String> {
    let mut p = prefs::load();
    if p.aliases_added {
        return Ok(());
    }
    add_defaults_in(&files()?)?;
    p.aliases_added = true;
    prefs::save(&p).map_err(|e| e.to_string())
}

fn add_defaults_in(f: &Files) -> Result<(), String> {
    let mut texts = vec![read(&f.main)?, read(&f.config)?];
    if f.shell == Shell::Fish {
        // fish liest jede Datei in conf.d und findet Funktionen unter functions/NAME.fish
        for p in f.main.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path()) {
            if p != f.main && p.extension().is_some_and(|e| e == "fish") {
                texts.push(read(&p)?);
            }
        }
    }
    let functions = f.config.with_file_name("functions");
    let own =
        |name: &str| texts.iter().any(|t| defines(t, name)) || (f.shell == Shell::Fish && functions.join(format!("{name}.fish")).exists());
    for a in defaults().iter().filter(|a| !own(&a.name)) {
        set_alias_in(f, a, "")?;
    }
    Ok(())
}

/// Legt der Benutzer `name` irgendwo selbst an? Absichtlich großzügig (auch `alias a=b; alias c=d`,
/// Funktionen und Abkürzungen), damit eine Vorgabe nie etwas Eigenes verdeckt.
fn defines(text: &str, name: &str) -> bool {
    text.lines().filter(|l| !l.trim_start().starts_with('#')).any(|l| {
        let words: Vec<&str> = l.split(|c: char| c.is_whitespace() || "=;(){}'\"".contains(c)).filter(|w| !w.is_empty()).collect();
        let keyword = words.iter().position(|w| ["alias", "function", "abbr"].contains(w));
        keyword.is_some_and(|i| words[i + 1..].contains(&name)) || l.trim_start().starts_with(&format!("{name}()"))
    })
}

/// Zeilen mit dem Alias `name` durch `new` ersetzen (None = löschen); true, wenn es ihn gab.
/// Steht er mehrfach da, bleibt nur eine Zeile, sonst käme die alte wieder zum Vorschein.
fn replace(text: &str, name: &str, new: Option<&str>, shell: Shell) -> (String, bool) {
    let mut out = String::new();
    let mut hit = false;
    for line in text.split_inclusive('\n') {
        if parse_line(line, shell).is_none_or(|a| a.name != name) {
            out.push_str(line);
            continue;
        }
        if let (false, Some(new)) = (hit, new) {
            out.push_str(&line[..line.len() - line.trim_start().len()]);
            out.push_str(new);
            out.push('\n');
        }
        hit = true;
    }
    (out, hit)
}

/// `{"name","command","old"}`; `old` ist der bisherige Name beim Ändern
pub fn set_alias(text: &str) -> Result<(), String> {
    let v: Value = serde_json::from_str(text).map_err(|e| tf!("Kein gültiges JSON: {e}", "Not valid JSON: {e}"))?;
    let get = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
    let (a, old) = (Alias { name: get("name"), command: get("command") }, get("old"));
    set_alias_in(&files()?, &a, &old)
}

fn set_alias_in(f: &Files, a: &Alias, old: &str) -> Result<(), String> {
    if !valid_name(&a.name) {
        return Err(tr("Der Name darf nur Buchstaben, Ziffern und _ - . + : enthalten.").into());
    }
    if a.command.is_empty() || a.command.contains(['\n', '\r']) {
        return Err(tr("Bitte einen Befehl eingeben.").into());
    }
    let mut texts = Vec::new();
    for p in [&f.main, &f.config] {
        texts.push((p, read(p)?));
    }
    let taken = texts.iter().flat_map(|(_, t)| t.lines()).filter_map(|l| parse_line(l, f.shell)).any(|x| x.name == a.name);
    if taken && a.name != old {
        let name = &a.name;
        return Err(tf!("Den Alias „{name}“ gibt es schon.", "The alias “{name}” already exists."));
    }
    let line = format_line(a, f.shell);
    let mut done = false;
    if !old.is_empty() {
        for (p, t) in &texts {
            // Die Zeile bleibt in ihrer Datei; in der anderen fällt eine Dopplung weg
            let (new, hit) = replace(t, old, (!done).then_some(line.as_str()), f.shell);
            if hit {
                write(p, &new)?;
                done = true;
            }
        }
    }
    if !done {
        let mut t = texts.swap_remove(0).1;
        if t.is_empty() {
            t.push_str(HEADER);
        } else if !t.ends_with('\n') {
            t.push('\n');
        }
        write(&f.main, &format!("{t}{line}\n"))?;
    }
    Ok(())
}

pub fn remove_alias(name: &str) -> Result<(), String> {
    remove_alias_in(&files()?, name)
}

fn remove_alias_in(f: &Files, name: &str) -> Result<(), String> {
    let mut found = false;
    for p in [&f.main, &f.config] {
        let (new, hit) = replace(&read(p)?, name, None, f.shell);
        if hit {
            write(p, &new)?;
            found = true;
        }
    }
    found.then_some(()).ok_or_else(|| tf!("Den Alias „{name}“ gibt es nicht.", "The alias “{name}” does not exist."))
}

/// Alias-Datei zum Öffnen im Editor; legt sie an, wenn sie fehlt
pub fn alias_file() -> Result<PathBuf, String> {
    let f = files()?;
    if !f.main.exists() {
        write(&f.main, HEADER)?;
    }
    Ok(f.main)
}

/// Taste ohne Strg, Alt oder Super würde beim Tippen fehlen. Erlaubt bleiben Funktionstasten und
/// Umschalt mit Tasten, die kein Zeichen schreiben.
fn usable(step: &str) -> bool {
    let (mods, key) = step.rsplit_once('+').unwrap_or(("", step));
    let f_key = key.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok());
    mods.split('+').any(|m| ["ctrl", "alt", "super"].contains(&m))
        || f_key
        || (mods == "shift" && ["prior", "next", "home", "end", "up", "down", "insert"].contains(&key))
}

fn key_hint(id: &str, keys: &[String], p: &Prefs) -> Option<String> {
    for (other, _, name) in ACTIONS {
        if *other != id && p.keys_of(other).iter().any(|k| keys.contains(k)) {
            let label = tr(name);
            return Some(tf!("Schon belegt: {label}", "Already assigned: {label}"));
        }
    }
    let control = keys.iter().find_map(|k| k.strip_prefix("ctrl+").filter(|c| c.len() == 1 && c.as_bytes()[0].is_ascii_lowercase()))?;
    if id == "copy" {
        let key = control.to_uppercase();
        return Some(tf!(
            "Strg+{key} kopiert nur mit markiertem Text. Ohne Markierung geht die Taste ans Programm (Strg+C bricht ab).",
            "Ctrl+{key} copies only when text is selected. Without a selection the key goes to the program (Ctrl+C interrupts it)."
        ));
    }
    Some(tr("Programme im Terminal bekommen diese Taste dann nicht mehr.").into())
}

/// Taste einer Aktion setzen: `default`, `off` oder eine Taste wie `ctrl+c`
pub fn set_key(id: &str, value: &str) -> Result<(), String> {
    if !ACTIONS.iter().any(|a| a.0 == id) {
        return Err(tf!("Unbekannte Aktion: {id}", "Unknown action: {id}"));
    }
    let mut p = prefs::load();
    match value {
        "default" => {
            p.keys.remove(id);
        }
        "off" => {
            p.keys.insert(id.into(), Vec::new());
        }
        _ => {
            let step = normalize_step(value).ok_or_else(|| tf!("Unbekannte Taste: {value}", "Unknown key: {value}"))?;
            if !usable(&step) {
                return Err(tr("Diese Taste brauchst du zum Tippen. Nimm Strg, Alt oder Super dazu.").into());
            }
            p.keys.insert(id.into(), vec![step]);
        }
    }
    prefs::save(&p).map_err(|e| e.to_string())
}

pub fn set(key: &str, value: &str) -> Result<(), String> {
    let mut p = prefs::load();
    match (key, value) {
        ("tabs", "open" | "folded") => p.tabs_open = value == "open",
        ("font", v) => match v.parse::<f32>() {
            Ok(f) if (prefs::FONT_MIN..=prefs::FONT_MAX).contains(&f) => p.font = f,
            _ => return Err(tf!("Ungültige Schriftgröße: {v}", "Invalid font size: {v}")),
        },
        _ => return Err(tf!("Unbekannte Einstellung: {key} {value}", "Unknown setting: {key} {value}")),
    }
    prefs::save(&p).map_err(|e| e.to_string())
}

pub fn state_json() -> String {
    // Fehler hier zeigt gleich darauf auch das Lesen der Aliase
    let _ = add_defaults();
    let p = prefs::load();
    let keys: Vec<Value> = ACTIONS
        .iter()
        .map(|(id, _, name)| {
            let k = p.keys_of(id);
            json!({"id": id, "name": tr(name), "keys": k, "changed": p.keys.contains_key(*id), "hint": key_hint(id, &k, &p)})
        })
        .collect();
    let mut out = json!({"ok": true, "tabs_open": p.tabs_open, "font": p.font, "keys": keys});
    match files().and_then(|f| Ok((list(&f)?, f))) {
        Ok((aliases, f)) => {
            // Voller Pfad, damit der kopierte Speicherort überall gilt, auch wo ~ nichts heißt
            out["alias_file"] = json!(f.main);
            out["aliases"] = json!(aliases);
        }
        Err(e) => out["alias_error"] = json!(e),
    }
    out.to_string()
}

/// Pfad mit ~ statt Persönlichem Ordner
fn short(p: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    match p.strip_prefix(&home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

/// Aliase beider Dateien; `file` nur, wenn der Alias nicht in der Alias-Datei steht
fn list(f: &Files) -> Result<Vec<Value>, String> {
    let mut out: Vec<Value> = Vec::new();
    for (p, other) in [(&f.main, None), (&f.config, Some(short(&f.config)))] {
        for a in read(p)?.lines().filter_map(|l| parse_line(l, f.shell)) {
            let v = json!({"name": a.name, "command": a.command, "file": other});
            // Mehrfach gesetzt: Der letzte gilt, die Hauptdatei wird nach der Alias-Datei gelesen
            match out.iter_mut().find(|x| x["name"] == v["name"]) {
                Some(x) => *x = v,
                None => out.push(v),
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alias(name: &str, command: &str) -> Alias {
        Alias { name: name.into(), command: command.into() }
    }

    fn temp(tag: &str, shell: Shell) -> Files {
        let d = std::env::temp_dir().join(format!("nocta-alias-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        Files { shell, main: d.join("conf.d/aliases.fish"), config: d.join("config.fish") }
    }

    #[test]
    fn reads_the_usual_ways_to_write_an_alias() {
        let f = |l| parse_line(l, Shell::Fish);
        assert_eq!(f("alias ll='ls -l'"), Some(alias("ll", "ls -l")));
        assert_eq!(f("  alias ll 'ls -l' # lang"), Some(alias("ll", "ls -l")));
        assert_eq!(f("alias g=git"), Some(alias("g", "git")));
        assert_eq!(f("alias x=\"echo \\\"hi\\\"\""), Some(alias("x", "echo \"hi\"")));
        assert_eq!(f("alias a='b'; alias c='d'"), None, "mehr als ein Alias: Finger weg");
        assert_eq!(f("aliased foo bar"), None);
        assert_eq!(f("alias kaputt='offen"), None);
        assert_eq!(parse_line("alias ll 'ls -l'", Shell::Bash), None);
    }

    #[test]
    fn quoting_survives_a_round_trip() {
        for shell in [Shell::Fish, Shell::Bash] {
            for cmd in ["echo 'hi du'", r"sed 's/\\/x/'", r"printf '\n'", "echo $HOME \"a b\"", r"a\'b"] {
                let a = alias("t", cmd);
                assert_eq!(parse_line(&format_line(&a, shell), shell), Some(a), "{shell:?} {cmd}");
            }
        }
    }

    #[test]
    fn add_change_and_remove_leave_the_rest_alone() {
        let f = temp("edit", Shell::Fish);
        write(&f.config, "set -x FOO 1\nif status is-interactive\n    alias gs 'git status'\nend").unwrap();
        set_alias_in(&f, &alias("ll", "ls -l"), "").unwrap();
        assert!(read(&f.main).unwrap().ends_with("alias ll='ls -l'\n"));
        // vorhandener Alias wird an seinem Platz geändert
        set_alias_in(&f, &alias("gst", "git status -sb"), "gs").unwrap();
        assert_eq!(read(&f.config).unwrap(), "set -x FOO 1\nif status is-interactive\n    alias gst='git status -sb'\nend");
        assert!(set_alias_in(&f, &alias("ll", "x"), "").is_err(), "doppelt");
        assert!(set_alias_in(&f, &alias("ll", "x"), "gst").is_err(), "umbenennen auf vorhandenen");
        assert!(set_alias_in(&f, &alias("a b", "x"), "").is_err());
        assert!(set_alias_in(&f, &alias("a", "x\nrm"), "").is_err());
        assert_eq!(list(&f).unwrap().len(), 2);
        remove_alias_in(&f, "gst").unwrap();
        assert_eq!(read(&f.config).unwrap(), "set -x FOO 1\nif status is-interactive\nend");
        assert!(remove_alias_in(&f, "gst").is_err());
    }

    #[test]
    fn defaults_never_replace_something_of_the_user() {
        let f = temp("defaults", Shell::Fish);
        add_defaults_in(&f).unwrap();
        let text = read(&f.main).unwrap();
        assert!(text.starts_with(&format!("{HEADER}alias ..='cd ..'\nalias ...='cd ../..'\nalias ....='cd ../../..'\n")));
        assert!(text.ends_with("alias ll='ls -lh'\nalias la='ls -lah'\n"));
        let up16 = defaults().into_iter().find(|a| a.name.len() == 17).unwrap();
        assert_eq!(up16.command.matches("..").count(), 16);
        assert_eq!(list(&f).unwrap().len(), UP_MAX + 2);

        let f = temp("defaults", Shell::Fish);
        write(&f.config, "alias ll 'eza -l'; alias x y\n# alias la='nichts'\n").unwrap();
        write(&f.main.with_file_name("eigenes.fish"), "function ... --description hoch\n  cd ../../..\nend\n").unwrap();
        write(&f.config.with_file_name("functions").join("...fish"), "function ..\nend\n").unwrap();
        add_defaults_in(&f).unwrap();
        let names: Vec<String> = read(&f.main).unwrap().lines().filter_map(|l| parse_line(l, Shell::Fish)).map(|a| a.name).collect();
        for own in ["..", "...", "ll"] {
            assert!(!names.iter().any(|n| n == own), "{own} gehört dem Benutzer");
        }
        assert!(names.contains(&"la".into()) && names.contains(&"....".into()));
        assert!(defines("ll() { ls; }", "ll") && !defines("alias lll='ls'", "ll"));
    }

    /// Was wir schreiben, versteht die echte Shell genauso
    #[test]
    fn real_shells_run_the_written_alias() {
        for (shell, program) in [(Shell::Fish, "fish"), (Shell::Bash, "bash")] {
            let line = format_line(&alias("nocta_t", r"printf '%s|' 'a b' c\\d"), shell);
            let script = match shell {
                Shell::Fish => format!("{line}\nnocta_t"),
                Shell::Bash => format!("shopt -s expand_aliases\n{line}\nnocta_t"),
            };
            let Ok(out) = std::process::Command::new(program).args(["-c", &script]).env("HOME", std::env::temp_dir()).output() else {
                eprintln!("ÜBERSPRUNGEN: {program} fehlt");
                continue;
            };
            assert_eq!(String::from_utf8_lossy(&out.stdout), r"a b|c\d|", "{program}");
        }
    }

    #[test]
    fn typing_keys_cannot_be_taken() {
        for ok in ["ctrl+c", "alt+shift+x", "f5", "shift+prior", "super+k"] {
            assert!(usable(ok), "{ok}");
        }
        for bad in ["c", "shift+c", "return", "shift+space", "up"] {
            assert!(!usable(bad), "{bad}");
        }
    }
}

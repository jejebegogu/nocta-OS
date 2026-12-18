//! Erzeugt die Aufruf-Signaturen für 32-Bit-Programme (D-030).
//!
//! Ein 32-Bit-Programm legt seine Argumente auf den Stapel; der Verteiler in `wow.rs` muss
//! wissen, wie viele 4-Byte-Plätze eine Funktion belegt und welche davon 64-Bit-Werte bzw.
//! Gleitkommazahlen sind. Diese Information steckt bereits in den Rust-Signaturen der
//! `extern "win64"`-Funktionen; dieses Skript liest sie aus den Quellen und verbindet sie
//! über die Exportlisten mit den Windows-Namen.
//!
//! Kodierung je Argument: `w` 4 Byte (vorzeichenerweitert), `q` 8 Byte Ganzzahl,
//! `d` double, `f` float. Rückgabe zusätzlich `v` (nichts).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

fn main() {
    let src = Path::new("src/win");
    println!("cargo:rerun-if-changed=src/win");
    let mut files = Vec::new();
    collect(src, &mut files);
    files.sort();

    // Rust-Funktionsname → Signaturen (aus allen Dateien)
    let mut fns: HashMap<String, Vec<(String, u8)>> = HashMap::new();
    // Windows-Name → Rust-Funktionsname
    let mut exports: Vec<(String, String)> = Vec::new();
    // Windows-Name → (Modulpfad der Implementierung, Implementierung, feste Argumente)
    let mut variadic: Vec<(String, String, String, usize)> = Vec::new();

    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        let module = module_path(f);
        parse_fns(&text, &mut fns);
        parse_exports(&text, &mut exports);
        for (name, imp, fixed) in parse_variadic(&text) {
            variadic.push((name, module.clone(), imp, fixed));
        }
    }

    let mut table: BTreeMap<String, Option<(String, u8)>> = BTreeMap::new();
    for (export, func) in &exports {
        let Some(sigs) = fns.get(func) else { continue };
        let first = sigs[0].clone();
        let sig = if sigs.iter().all(|s| *s == first) { Some(first) } else { None };
        match table.get(export) {
            Some(Some(old)) if Some(old) != sig.as_ref() => {
                table.insert(export.clone(), None);
            }
            Some(None) => {}
            _ => {
                table.insert(export.clone(), sig);
            }
        }
    }

    // Aliasse wie ("GetWindowLongW", "GetWindowLongA"): gleiche Implementierung
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        for (alias, orig) in parse_aliases(&text) {
            if let Some(sig) = table.get(&orig).cloned() {
                table.entry(alias).or_insert(sig);
            }
        }
    }

    let mut out = String::new();
    out.push_str("/// Windows-Name, Argumente, Rückgabe (erzeugt von build.rs)\n");
    out.push_str("pub static SIGS: &[(&str, &[u8], u8)] = &[\n");
    for (name, sig) in &table {
        if let Some((args, ret)) = sig {
            out.push_str(&format!("    ({name:?}, b{args:?}, b'{}'),\n", *ret as char));
        }
    }
    out.push_str("];\n\n/// Signaturen, die je nach Modul verschieden sind (nicht eindeutig)\n");
    out.push_str("pub static AMBIGUOUS: &[&str] = &[\n");
    for (name, sig) in &table {
        if sig.is_none() {
            out.push_str(&format!("    {name:?},\n"));
        }
    }
    out.push_str("];\n\n/// Variadische Funktionen: Windows-Name, va_list-Implementierung, feste Argumente\n");
    out.push_str("pub fn variadic() -> Vec<(&'static str, usize, usize)> {\n    vec![\n");
    for (name, module, imp, fixed) in &variadic {
        out.push_str(&format!("        ({name:?}, {module}::{imp} as *const () as usize, {fixed}),\n"));
    }
    out.push_str("    ]\n}\n");
    let dest = Path::new(&std::env::var("OUT_DIR").unwrap()).join("sigs32.rs");
    std::fs::write(dest, out).unwrap();
}

fn collect(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// src/win/user32/controls.rs → crate::win::user32::controls
fn module_path(f: &Path) -> String {
    let rel = f.strip_prefix("src").unwrap().with_extension("");
    let mut parts: Vec<String> = rel.iter().map(|c| c.to_string_lossy().into_owned()).collect();
    if parts.last().is_some_and(|l| l == "mod") {
        parts.pop();
    }
    format!("crate::{}", parts.join("::"))
}

fn kind(ty: &str) -> u8 {
    let t: String = ty.chars().filter(|c| !c.is_whitespace()).collect();
    match t.as_str() {
        "u64" | "i64" => b'q',
        "f64" => b'd',
        "f32" => b'f',
        _ => b'w',
    }
}

/// Alle `extern "win64" fn name(params) -> ret`
fn parse_fns(text: &str, fns: &mut HashMap<String, Vec<(String, u8)>>) {
    // Mathe-Makros der C-Laufzeit: `unary! { name => pfad, … }` (f64) und `unary_f!` (f32)
    for (open, kind) in [("\nunary! {", "d"), ("\nunary_f! {", "f")] {
        if let Some(i) = text.find(open) {
            let body = &text[i + open.len()..];
            let body = &body[..body.find('}').unwrap_or(0)];
            for pair in body.split(',') {
                if let Some((name, _)) = pair.split_once("=>") {
                    let name = name.trim().to_string();
                    fns.entry(name).or_default().push((kind.to_string(), kind.as_bytes()[0]));
                }
            }
        }
    }
    let key = "extern \"win64\" fn ";
    let mut pos = 0;
    while let Some(i) = text[pos..].find(key) {
        let start = pos + i + key.len();
        pos = start;
        let name: String = text[start..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if name.is_empty() {
            continue; // Funktionszeigertyp `extern "win64" fn(...)`
        }
        let rest = &text[start + name.len()..];
        let rest = rest.trim_start();
        // Generische Parameter überspringen wir nicht – es gibt keine in diesen Modulen
        if !rest.starts_with('(') {
            continue;
        }
        let Some(close) = matching(rest, 0) else { continue };
        let params = &rest[1..close];
        let mut sig = String::new();
        for p in split_top(params) {
            let p = p.trim();
            if p.is_empty() {
                continue;
            }
            let ty = p.split_once(':').map_or(p, |(_, t)| t);
            sig.push(kind(ty) as char);
        }
        let after = rest[close + 1..].trim_start();
        let ret = if let Some(r) = after.strip_prefix("->") {
            let r: String = r.chars().take_while(|c| *c != '{' && *c != ';' && *c != '\n').collect();
            kind(r.trim())
        } else {
            b'v'
        };
        fns.entry(name).or_default().push((sig, ret));
    }
}

/// Index der schließenden Klammer zur öffnenden bei `open`
fn matching(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s.char_indices().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Teilt an Kommas der obersten Ebene (nicht in (), <>, [])
fn split_top(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut last) = (0i32, 0);
    let b = s.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'<' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'>' if i > 0 && b[i - 1] != b'-' => depth -= 1,
            b',' if depth == 0 => {
                out.push(&s[last..i]);
                last = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[last..]);
    out
}

/// Paare `("Neu", "Alt")` aus Alias-Listen der Exporttabellen
fn parse_aliases(text: &str) -> Vec<(String, String)> {
    let ident = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(i) = text[pos..].find("(\"") {
        let start = pos + i + 2;
        pos = start;
        let Some(q) = text[start..].find('"') else { break };
        let a = &text[start..start + q];
        let rest = text[start + q + 1..].trim_start();
        let Some(rest) = rest.strip_prefix(',') else { continue };
        let Some(rest) = rest.trim_start().strip_prefix('"') else { continue };
        let Some(q2) = rest.find('"') else { continue };
        let b = &rest[..q2];
        if ident(a) && ident(b) && rest[q2 + 1..].trim_start().starts_with(')') {
            out.push((a.to_string(), b.to_string()));
        }
    }
    out
}

/// Exporte: `("Name", pfad::funktion as *const () as usize)` und Makrolisten `t![a, b, …]`
fn parse_exports(text: &str, out: &mut Vec<(String, String)>) {
    // Tupel
    let mut pos = 0;
    while let Some(i) = text[pos..].find("(\"") {
        let start = pos + i + 2;
        pos = start;
        let Some(q) = text[start..].find('"') else { break };
        let name = &text[start..start + q];
        let rest = text[start + q + 1..].trim_start();
        let Some(rest) = rest.strip_prefix(',') else { continue };
        let rest = rest.trim_start();
        let path: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':').collect();
        let after = rest[path.len()..].trim_start();
        if path.is_empty() || !after.starts_with("as *const ()") {
            continue;
        }
        let func = path.rsplit("::").next().unwrap().to_string();
        out.push((name.to_string(), func));
    }
    // Makrolisten t![…] / t!(…)
    for open in ["t![", "t!("] {
        let mut pos = 0;
        while let Some(i) = text[pos..].find(open) {
            let start = pos + i + open.len();
            pos = start;
            // Makro-Definition `macro_rules! t {` hat kein `t![`; trotzdem nur Bezeichnerlisten nehmen
            let close = text[start..].find([']', ')']).map(|c| start + c).unwrap_or(start);
            let body = &text[start..close];
            if body.contains('$') {
                continue;
            }
            for id in body.split(',') {
                let id = id.trim();
                if !id.is_empty() && id.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    out.push((id.to_string(), id.to_string()));
                }
            }
        }
    }
}

/// `variadic!(name, impl, "reg", fixed)`
fn parse_variadic(text: &str) -> Vec<(String, String, usize)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        let Some(i) = l.find("variadic!(") else { continue };
        let body = &l[i + "variadic!(".len()..];
        let parts: Vec<&str> = body.trim_end_matches(';').trim_end_matches(')').split(',').map(|p| p.trim()).collect();
        if parts.len() == 4 && !parts[0].starts_with('$') {
            if let Ok(n) = parts[3].parse() {
                out.push((parts[0].to_string(), parts[1].to_string(), n));
            }
        }
    }
    out
}

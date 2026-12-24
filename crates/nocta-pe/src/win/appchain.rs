//! Zertifikatsketten mit Microsofts kritischer Erweiterung „Anwendungsrichtlinien“ (D-120).
//!
//! Zertifikate aus dem Microsoft Store tragen die Erweiterung 1.3.6.1.4.1.311.21.10 als kritisch. webpki kennt
//! sie nicht und lehnt solche Zertifikate deshalb zu Recht ab. Dieses Modul wertet sie aus und prüft
//! dann die Kette selbst, bewusst streng: Jede andere unbekannte kritische Erweiterung, jede
//! Namensbeschränkung und jedes unbekannte Verfahren führt zur Ablehnung. Für alle übrigen Zertifikate
//! bleibt webpki zuständig (certchain.rs).
//!
//! Quellen: RFC 5280 (Abschnitte 4.2 und 6.1); Microsoft [MS-WCCE] 2.2.2.7.7.3
//! (szOID_APPLICATION_CERT_POLICIES, Aufbau wie certificatePolicies).

use super::authenticode::{algorithm, public_key, Hash};
use super::certfind::oid_bytes;
use super::certstore::{parse, tlv};
use ring::signature::UnparsedPublicKey;

pub(super) const APPLICATION_POLICIES: &[u8] = &[0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x15, 0x0A];
const BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1D, 19];
const KEY_USAGE: &[u8] = &[0x55, 0x1D, 15];
const EXTENDED_USAGE: &[u8] = &[0x55, 0x1D, 37];
const NAME_CONSTRAINTS: &[u8] = &[0x55, 0x1D, 30];
const ANY_USAGE: &[u8] = &[0x55, 0x1D, 37, 0];

#[derive(Debug, PartialEq, Clone, Copy)]
pub(super) enum Fault {
    Signature,
    Time,
    Usage,
    Extension,
    /// Kein Weg zu einer vertrauten Wurzel
    Chain,
}

struct Extension<'a> {
    oid: &'a [u8],
    critical: bool,
    value: &'a [u8],
}
/// `None`, wenn das Zertifikat nicht lesbar ist oder eine Erweiterung doppelt vorkommt
fn extensions(cert: &[u8]) -> Option<Vec<Extension<'_>>> {
    let mut rest = tlv(tlv(cert)?.1)?.1;
    let mut out: Vec<Extension> = Vec::new();
    while !rest.is_empty() {
        let (tag, inner, _, next) = tlv(rest)?;
        rest = next;
        if tag != 0xA3 {
            continue;
        }
        let mut list = tlv(inner)?.1;
        while !list.is_empty() {
            let (0x30, one, _, more) = tlv(list)? else { return None };
            let (6, oid, _, mut r) = tlv(one)? else { return None };
            let critical = r.first() == Some(&1);
            if critical {
                r = tlv(r)?.3;
            }
            let (4, value, ..) = tlv(r)? else { return None };
            if out.iter().any(|e| e.oid == oid) {
                return None;
            }
            out.push(Extension { oid, critical, value });
            list = more;
        }
    }
    Some(out)
}
/// Trägt das Zertifikat die Erweiterung, wegen der webpki aufgibt?
pub(super) fn applies(cert: &[u8]) -> bool {
    extensions(cert).is_some_and(|v| v.iter().any(|e| e.oid == APPLICATION_POLICIES && e.critical))
}

/// Alle verlangten Zwecke in einer Liste. `nested`: Einträge sind PolicyInformation statt der Kennung selbst.
fn allows(value: &[u8], nested: bool, wanted: &[Vec<u8>]) -> Option<bool> {
    let (0x30, mut list, ..) = tlv(value)? else { return None };
    let mut have: Vec<&[u8]> = Vec::new();
    while !list.is_empty() {
        let (_, mut body, all, next) = tlv(list)?;
        if !nested {
            body = all;
        }
        let (6, oid, ..) = tlv(body)? else { return None };
        have.push(oid);
        list = next;
    }
    Some(wanted.iter().all(|w| have.contains(&w.as_slice()) || !nested && have.contains(&ANY_USAGE)))
}

/// Unterschrift unter einem Zertifikat mit dem Schlüssel des Ausstellers prüfen
fn signed(cert: &[u8], issuer: &[u8]) -> Option<bool> {
    let (0x30, body, ..) = tlv(cert)? else { return None };
    let (.., tbs, r) = tlv(body)?;
    let (0x30, alg, _, r) = tlv(r)? else { return None };
    let (3, bits, ..) = tlv(r)? else { return None };
    let hash = match tlv(alg)?.1 {
        // sha256/384/512WithRSAEncryption und ecdsa-with-SHA256/384
        [0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0B] | [0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x02] => Hash::Sha256,
        [0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0C] | [0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x03] => Hash::Sha384,
        [0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0D] => Hash::Sha512,
        _ => return None,
    };
    let (key_alg, key) = public_key(issuer)?;
    let signature = bits.strip_prefix(&[0])?;
    Some(UnparsedPublicKey::new(algorithm(key_alg, hash)?, key).verify(tbs, signature).is_ok())
}

/// Erweiterungen eines Zertifikats an der Stelle `depth` (0: das geprüfte) auswerten
fn check_extensions(cert: &[u8], depth: usize, usage: &[Vec<u8>]) -> Result<(), Fault> {
    let list = extensions(cert).ok_or(Fault::Extension)?;
    let find = |oid: &[u8]| list.iter().find(|e| e.oid == oid);
    let known = |e: &Extension| [BASIC_CONSTRAINTS, KEY_USAGE, EXTENDED_USAGE, APPLICATION_POLICIES].contains(&e.oid);
    if list.iter().any(|e| e.critical && !known(e)) || find(NAME_CONSTRAINTS).is_some() {
        return Err(Fault::Extension);
    }
    // BasicConstraints { cA BOOLEAN DEFAULT FALSE, pathLen INTEGER OPTIONAL }
    let basic = find(BASIC_CONSTRAINTS).map(|e| tlv(e.value).filter(|t| t.0 == 0x30).ok_or(Fault::Extension)).transpose()?;
    let (is_ca, limit) = match basic.and_then(|t| tlv(t.1)) {
        Some((1, [0xFF], _, r)) => (true, tlv(r).filter(|t| t.0 == 2).map(|t| t.1)),
        _ => (false, None),
    };
    // KeyUsage: Bit 0 digitalSignature, Bit 5 keyCertSign; das erste Byte zählt ungenutzte Bits
    let bits = find(KEY_USAGE).map(|e| tlv(e.value).filter(|t| t.0 == 3 && t.1.len() >= 2).map(|t| t.1[1]).ok_or(Fault::Extension));
    let bits = bits.transpose()?;
    if depth == 0 {
        if is_ca || bits.is_some_and(|b| b & 0x80 == 0) {
            return Err(Fault::Usage);
        }
    } else {
        // Zwischen diesem und dem geprüften Zertifikat liegen `depth - 1` weitere
        let short = limit.is_some_and(|l| !matches!(l, [n] if *n < 0x80 && depth - 1 <= *n as usize));
        if !is_ca || short || bits.is_none_or(|b| b & 0x04 == 0) {
            return Err(Fault::Chain);
        }
    }
    for (oid, nested) in [(EXTENDED_USAGE, false), (APPLICATION_POLICIES, true)] {
        match find(oid).map(|e| allows(e.value, nested, usage)) {
            Some(None) => return Err(Fault::Extension),
            Some(Some(false)) => return Err(Fault::Usage),
            _ => {}
        }
    }
    Ok(())
}

/// Kette vom geprüften Zertifikat bis zu einer der Wurzeln prüfen. Alle Zwecke in `usage` müssen
/// überall erlaubt sein.
pub(super) fn check(chain: &[Vec<u8>], roots: &[Vec<u8>], now: u64, usage: &[String]) -> Result<(), Fault> {
    let wanted: Vec<Vec<u8>> = usage.iter().map(|u| oid_bytes(u)).collect::<Option<_>>().ok_or(Fault::Usage)?;
    if wanted.is_empty() || chain.len() < 2 || !chain.last().is_some_and(|r| roots.contains(r)) {
        return Err(Fault::Chain);
    }
    for (i, pair) in chain.windows(2).enumerate() {
        let (Some(cert), Some(issuer)) = (parse(&pair[0]), parse(&pair[1])) else { return Err(Fault::Chain) };
        if cert.issuer != issuer.subject {
            return Err(Fault::Chain);
        }
        if signed(&pair[0], &pair[1]) != Some(true) {
            return Err(Fault::Signature);
        }
        // Für die Wurzel genügt, dass sie als vertraut mitgeliefert ist
        check_extensions(&pair[0], i, &wanted)?;
        if !(cert.not_before..=cert.not_after).contains(&now) {
            return Err(Fault::Time);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn chains_with_application_policies() {
        let d = std::env::temp_dir().join(format!("nocta-kette-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let ssl = |args: &str| {
            let o = Command::new("openssl").args(args.split(' ')).current_dir(&d).output().expect("openssl");
            assert!(o.status.success(), "openssl {args}: {}", String::from_utf8_lossy(&o.stderr));
        };
        let ca = "basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\n";
        // SEQUENCE { SEQUENCE { codeSigning } }
        let policy = "1.3.6.1.4.1.311.21.10=critical,DER:300C300A06082B06010505070303\n";
        let leaf = format!(
            "basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=critical,codeSigning\n{policy}"
        );
        let other = policy.replace("0303\n", "0301\n");
        ssl("req -x509 -newkey rsa:2048 -nodes -keyout wurzel.key -out wurzel.pem -days 9000 -subj /CN=Wurzel");
        let issue = |name: &str, from: &str, days: u32, ext: &str| {
            std::fs::write(d.join("ext"), ext).unwrap();
            ssl(&format!("req -newkey rsa:2048 -nodes -keyout {name}.key -out {name}.csr -subj /CN={name}"));
            ssl(&format!(
                "x509 -req -sha256 -in {name}.csr -CA {from}.pem -CAkey {from}.key -CAcreateserial -out {name}.pem -days {days} -extfile ext"
            ));
            ssl(&format!("x509 -in {name}.pem -outform DER -out {name}.der"));
            std::fs::read(d.join(format!("{name}.der"))).unwrap()
        };
        ssl("x509 -in wurzel.pem -outform DER -out wurzel.der");
        let root = std::fs::read(d.join("wurzel.der")).unwrap();
        let mid = issue("mitte", "wurzel", 9000, ca);
        let good = issue("gut", "mitte", 10, &leaf);
        let day = 86400 * 10_000_000u64;
        // Etwas später, damit auch die gleich ausgestellten schon gelten
        let now = crate::win::fs::now_filetime() + day;
        let code = ["1.3.6.1.5.5.7.3.3".to_string()];
        let roots = [root.clone()];
        let run = |end: &[u8], mid: &[u8], at: u64| check(&[end.to_vec(), mid.to_vec(), root.clone()], &roots, at, &code);

        assert!(applies(&good) && !applies(&mid));
        assert_eq!(run(&good, &mid, now), Ok(()));
        assert_eq!(run(&good, &mid, now + 30 * day), Err(Fault::Time));
        assert_eq!(check(&[good.clone(), mid.clone(), root.clone()], &[], now, &code), Err(Fault::Chain), "Wurzel unbekannt");
        assert_eq!(check(&[good.clone(), mid.clone()], &roots, now, &code), Err(Fault::Chain), "Kette endet zu früh");
        assert_eq!(check(&[good.clone(), mid.clone(), root.clone()], &roots, now, &["1.3.6.1.5.5.7.3.1".into()]), Err(Fault::Usage));
        let mut forged = good.clone();
        *forged.last_mut().unwrap() ^= 1;
        assert_eq!(run(&forged, &mid, now), Err(Fault::Signature));

        let wrong = issue("zweck", "mitte", 10, &leaf.replace(policy, &other));
        assert_eq!(run(&wrong, &mid, now), Err(Fault::Usage), "Richtlinie erlaubt den Zweck nicht");
        let strange = issue("fremd", "mitte", 10, &format!("{leaf}1.2.3.4=critical,DER:0500\n"));
        assert_eq!(run(&strange, &mid, now), Err(Fault::Extension));
        // Ein gewöhnliches Zertifikat darf nichts ausstellen
        let end = issue("ende", "wurzel", 10, &leaf);
        let under = issue("darunter", "ende", 10, &leaf);
        assert_eq!(run(&under, &end, now), Err(Fault::Chain));
        // Zwei Ebenen, obwohl die obere nur eine erlaubt
        let short = issue("kurz", "wurzel", 10, &ca.replace("CA:TRUE", "CA:TRUE,pathlen:0"));
        let deep = issue("tief", "kurz", 10, ca);
        let last = issue("letztes", "tief", 10, &leaf);
        assert_eq!(check(&[last, deep, short, root.clone()], &roots, now, &code), Err(Fault::Chain));
        let _ = std::fs::remove_dir_all(&d);
    }
}

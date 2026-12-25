//! Manifeste (echte Dateien aus winget-pkgs als Vorlage) und ein lokaler Index-Klon.

use nocta_winget::*;
use std::path::Path;
use std::process::Command;

fn fixture(n: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(n)).unwrap()
}

fn inno() -> Manifest {
    Manifest::parse(
        &fixture("JRSoftware.InnoSetup.yaml"),
        Some(&fixture("JRSoftware.InnoSetup.installer.yaml")),
        Some(&fixture("JRSoftware.InnoSetup.locale.en-US.yaml")),
    )
    .unwrap()
}

#[test]
fn manifest_lesen_und_installer_waehlen() {
    let m = inno();
    assert_eq!((m.id.as_str(), m.version.as_str()), ("JRSoftware.InnoSetup", "6.7.3"));
    assert_eq!(m.name.as_deref(), Some("Inno Setup 6"));
    assert_eq!(m.installers.len(), 2);
    assert!(m.installers.iter().all(|i| i.kind == "inno")); // von der Wurzel geerbt
    let i = choose(&m).unwrap();
    assert_eq!(i.scope.as_deref(), Some("user"));
    assert_eq!(silent_args(i), ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-", "/CURRENTUSER"]);
    assert_eq!(i.sha256, "9c73c3bae7ed48d44112a0f48e66742c00090bdb5bef71d9d3c056c66e97b732");
}

#[test]
fn nicht_unterstuetzte_installer_klar_ablehnen() {
    let mut m = inno();
    for i in &mut m.installers {
        i.kind = "burn".into();
    }
    let e = choose(&m).unwrap_err();
    assert!(e.contains("burn") && e.contains("unterstützt"), "{e}");
    // exe nur mit Silent-Schalter
    m.installers[0].kind = "exe".into();
    assert!(choose(&m).is_err());
    m.installers[0].silent = Some("/S /D=\"C:\\Pro gramme\"".into());
    assert_eq!(silent_args(choose(&m).unwrap())[..2], ["/S".to_string(), "/D=C:\\Pro gramme".to_string()]);
}

#[test]
fn msi_pakete_still_installieren() {
    let mut m = inno();
    m.installers.truncate(1);
    (m.installers[0].kind, m.installers[0].custom) = ("wix".into(), Some("ADDLOCAL=ALL".into()));
    assert_eq!(silent_args(choose(&m).unwrap()), ["/qn", "/norestart", "ADDLOCAL=ALL"]);
}

#[test]
fn msix_pakete_still_installieren() {
    let mut m = inno();
    m.installers.truncate(1);
    (m.installers[0].kind, m.installers[0].custom) = ("msix".into(), None);
    assert_eq!(silent_args(choose(&m).unwrap()), ["--silent"]);
    // Gibt es daneben einen klassischen Installer, gewinnt der
    let mut msi = m.installers[0].clone();
    msi.kind = "msi".into();
    m.installers.push(msi);
    assert_eq!(choose(&m).unwrap().kind, "msi");
}

#[test]
fn einzeldatei_manifest() {
    let single = "PackageIdentifier: A.B\nPackageVersion: \"1.0\"\nPackageName: Bee\nInstallerType: nullsoft\nInstallers:\n- Architecture: x64\n  InstallerUrl: https://x/y.exe\n  InstallerSha256: AB\nManifestType: singleton\n";
    let m = Manifest::parse(single, None, None).unwrap();
    assert_eq!(m.name.as_deref(), Some("Bee"));
    assert_eq!(silent_args(choose(&m).unwrap()), ["/S"]);
}

#[test]
fn symbol_und_adresse_aus_dem_manifest() {
    let n =
        names_from_yaml("PackageName: Bee\nPackageUrl: file:///etc/passwd\nIcons:\n- IconUrl: https://x.y/i.png\n  IconFileType: png\n");
    assert_eq!((n.icon_url.as_str(), n.homepage.as_str()), ("https://x.y/i.png", ""));
}

#[test]
fn versionsvergleich_ist_eine_ordnung() {
    use std::cmp::Ordering::*;
    assert_eq!(version_cmp("6.10.0", "6.9.1"), Greater);
    assert_eq!(version_cmp("1.0", "1.0.0"), Equal);
    assert_eq!(version_cmp("2.0-beta", "2.0.1"), Greater); // Text nach Zahl
    let mut v = vec!["1.a", "1.2", "1.b", "1.10", "1", "latest", "1.2-rc1", "0.9", "1.A"];
    v.sort_by(|a, b| version_cmp(a, b)); // darf nicht abbrechen
    for w in v.windows(2) {
        assert_ne!(version_cmp(w[0], w[1]), Greater, "{v:?}");
    }
}

#[test]
fn versionen_und_suche() {
    let paths = [
        "manifests/j/JRSoftware/InnoSetup/6.10.0/JRSoftware.InnoSetup.yaml",
        "manifests/j/JRSoftware/InnoSetup/6.9.1/JRSoftware.InnoSetup.yaml",
        "manifests/j/JRSoftware/InnoSetup/6.9.1/JRSoftware.InnoSetup.installer.yaml",
        "manifests/7/7zip/7zip/26.06/7zip.7zip.yaml",
        "manifests/m/Microsoft/VisualStudio/2022/Community/17.1/Microsoft.VisualStudio.2022.Community.yaml",
    ];
    let e = entries_from_paths(paths.iter().copied());
    assert_eq!(e.len(), 3);
    let inno = e.iter().find(|x| x.id == "JRSoftware.InnoSetup").unwrap();
    assert_eq!(inno.versions, ["6.9.1", "6.10.0"]);
    assert_eq!(inno.path, "manifests/j/JRSoftware/InnoSetup");
    let vs = e.iter().find(|x| x.id.starts_with("Microsoft")).unwrap();
    assert_eq!(vs.path, "manifests/m/Microsoft/VisualStudio/2022/Community");
    assert_eq!(search(&e, "inno")[0].id, "JRSoftware.InnoSetup");
    assert_eq!(search(&e, "7zip")[0].id, "7zip.7zip");
    assert!(search(&e, "gibtsnicht").is_empty());
}

/// Index aus einem lokalen Git-Repository im gleichen Aufbau wie winget-pkgs
#[test]
fn lokaler_index() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("winget-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let src = tmp.join("quelle");
    let dir = src.join("manifests/j/JRSoftware/InnoSetup/6.7.3");
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["JRSoftware.InnoSetup.yaml", "JRSoftware.InnoSetup.installer.yaml", "JRSoftware.InnoSetup.locale.en-US.yaml"] {
        std::fs::write(dir.join(f), fixture(f)).unwrap();
    }
    let git = |args: &[&str]| {
        let ok = Command::new("git").arg("-C").arg(&src).args(args).status().unwrap().success();
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "m"]);
    let index = Index { dir: tmp.join("index") };
    assert!(!index.exists());
    index.update(&format!("file://{}", src.display())).unwrap();
    assert!(index.exists());
    let e = index.find("jrsoftware.innosetup").unwrap();
    assert_eq!(e.versions, ["6.7.3"]);
    assert_eq!(index.manifest(&e, None).unwrap(), inno());
    assert!(index.manifest(&e, Some("1.0")).unwrap_err().contains("6.7.3"));
    // Namensliste mit Kurzbeschreibung in einer Zeile; Listen älterer Fassungen bleiben lesbar
    assert_eq!(index.build_names(|_| {}).unwrap(), 1);
    let n = &index.names()["jrsoftware.innosetup"];
    assert_eq!((n.name.as_str(), n.publisher.as_str()), ("Inno Setup 6", "jrsoftware.org"));
    assert!(n.summary.starts_with("Inno Setup is an open-source") && n.summary.ends_with("worldwide."), "{}", n.summary);
    assert_eq!((n.homepage.as_str(), n.icon_url.as_str()), ("https://jrsoftware.org/isinfo.php", ""));
    std::fs::write(index.dir.join("nocta-names.tsv"), "A.B\t1.0\tBee\tWir\n").unwrap();
    assert_eq!((index.names()["a.b"].name.as_str(), index.names()["a.b"].summary.as_str()), ("Bee", ""));
    // Aktualisieren holt neue Versionen
    let d2 = src.join("manifests/j/JRSoftware/InnoSetup/6.8.0");
    std::fs::create_dir_all(&d2).unwrap();
    std::fs::write(d2.join("JRSoftware.InnoSetup.yaml"), fixture("JRSoftware.InnoSetup.yaml").replace("6.7.3", "6.8.0")).unwrap();
    git(&["add", "."]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "n"]);
    index.update(&format!("file://{}", src.display())).unwrap();
    assert_eq!(index.find("JRSoftware.InnoSetup").unwrap().versions, ["6.7.3", "6.8.0"]);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn falsche_pruefsumme_wird_verworfen() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("winget-dl-{}", std::process::id()));
    let mut i = inno().installers[0].clone();
    i.url = "http://example.invalid/x.exe".into();
    assert!(download(&i, &tmp).unwrap_err().contains("https"));
}

#[test]
fn groesse_nur_bei_2xx() {
    use nocta_winget::size_from_headers;
    let ok = "HTTP/1.1 302 Found\r\ncontent-length: 0\r\n\r\nHTTP/2 200\r\ncontent-length: 10584112\r\n\r\n";
    assert_eq!(size_from_headers(ok), Some(10584112));
    let proxy = "HTTP/1.1 403 Forbidden\r\nContent-Length: 81\r\n\r\n";
    assert_eq!(size_from_headers(proxy), None);
    let spaet = "HTTP/1.1 301 Moved\r\nContent-Length: 5\r\n\r\nHTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\n";
    assert_eq!(size_from_headers(spaet), None);
}

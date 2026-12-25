//! Vorrang für den Hauptthread: Lasten Spiele oder Übersetzer alle Kerne aus, soll Nocta trotzdem
//! sofort drankommen. Sonst wartet jede Mausbewegung hinter ihnen in der Schlange.

/// Echtzeit auf der niedrigsten Stufe. Die Erlaubnis kommt aus
/// `/etc/security/limits.d/60-nocta.conf`; ohne sie läuft Nocta normal weiter.
///
/// Nur mit echter Grafikkarte aufrufen: Zeichnet der Prozessor selbst, verdrängte Nocta die Apps.
pub fn raise() {
    // SAFETY: sched_param ist eine reine Datenstruktur, für die Null in allen Feldern gültig ist.
    let mut param: libc::sched_param = unsafe { std::mem::zeroed() };
    param.sched_priority = 1;
    // Gestartete Programme und Threads (Treiber, Xwayland, Apps) erben den Vorrang nicht.
    let policy = libc::SCHED_RR | libc::SCHED_RESET_ON_FORK;
    // SAFETY: `param` lebt über den Aufruf hinaus; 0 bezeichnet den aufrufenden Thread.
    if unsafe { libc::sched_setscheduler(0, policy, &param) } == 0 {
        tracing::info!("Hauptthread läuft mit Vorrang");
    } else {
        tracing::info!("Hauptthread läuft ohne Vorrang: {}", std::io::Error::last_os_error());
    }
}

#[cfg(test)]
mod tests {
    /// Mit oder ohne Erlaubnis: Kindprozesse laufen danach mit normalem Vorrang.
    #[test]
    fn children_do_not_inherit_priority() {
        let stat = std::thread::spawn(|| {
            super::raise();
            let out = std::process::Command::new("cat").arg("/proc/self/stat").output().expect("cat");
            String::from_utf8(out.stdout).expect("Text")
        })
        .join()
        .expect("Thread");
        let f: Vec<&str> = stat.rsplit(") ").next().expect("Felder").split_whitespace().collect();
        // Felder nach dem Namen: nice ist das 19., policy das 41. Feld der ganzen Zeile
        assert_eq!((f[16], f[38]), ("0", "0"), "{stat}");
    }
}

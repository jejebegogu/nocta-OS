// Auswahl per Klick und Taste, gemeinsam für Dateien und Dateiauswahl (D-168)
.pragma library

// Umschalt: alles von der Kachel `anchor` (Pfad) bis `index`, zusätzlich zu `base`
function range(files, anchor, index, base) {
    let from = index
    for (let i = 0; i < files.count; i++) if (files.get(i, "filePath") === anchor) { from = i; break }
    const s = Object.assign({}, base)
    for (let i = Math.min(from, index); i <= Math.max(from, index); i++) s[files.get(i, "filePath")] = true
    return s
}

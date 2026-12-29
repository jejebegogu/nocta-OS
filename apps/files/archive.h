// Archive packen und entpacken (D-225), über libarchive. Läuft als Auftrag in der Warteschlange von
// copy.h, mit demselben Fortschritt und Abbrechen. Erst wenn alles geklappt hat, erscheint das Ergebnis
// unter seinem Namen; vorher liegt es versteckt daneben.
#pragma once
#include "copy.h"

// Lässt sich hier entpacken? Bürodokumente, .jar und Ähnliches sind auch ZIPs, zählen aber nicht.
bool isArchive(const QString &path);

// Steckt im Archiv genau ein Ding, landet es direkt im Ordner, sonst alles in einem neuen Ordner
// mit dem Namen des Archivs
struct ExtractJob : CopyJob {
    void run() override;
    QString verb() const override;
    QString summary() const override;

private:
    bool unpack(const QString &archive);
    bool unpackInto(const QString &archive, const QString &temp);
};

// Alles in eine ZIP: ein Ding heißt wie es selbst, mehrere „Archiv.zip“
struct PackJob : CopyJob {
    void run() override;
    QString verb() const override;
    QString summary() const override;

private:
    bool add(struct archive *zip, const QString &path, const QString &name);
};

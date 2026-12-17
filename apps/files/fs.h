// Dateioperationen für nocta-files. Alles echt auf dem Dateisystem; Löschen geht in den
// Papierkorb (freedesktop-Spezifikation über QFile::moveToTrash), nie endgültig.
#pragma once
#include <QObject>
#include <QStringList>
#include <QVariantList>

class Fs : public QObject {
    Q_OBJECT
public:
    using QObject::QObject;
    Q_INVOKABLE QString home() const;
    // Orte für die Seitenleiste: {name, path, glyph}; nur existierende Ordner
    Q_INVOKABLE QVariantList places() const;
    // Art für das Icon: folder, image, audio, video, text, code, pdf, archive, exec, other
    Q_INVOKABLE QString kind(const QString &path) const;
    Q_INVOKABLE QString size(const QString &path) const;      // "1,2 MB", Ordner: "N Objekte"
    Q_INVOKABLE QString freeSpace(const QString &path) const;  // "47,1 GB frei"
    Q_INVOKABLE QString parentOf(const QString &path) const;
    Q_INVOKABLE QString nameOf(const QString &path) const;
    // Neuer Ordner „Neuer Ordner“, „Neuer Ordner 2“ …; liefert den Pfad oder ""
    Q_INVOKABLE QString makeFolder(const QString &dir) const;
    // Umbenennen im selben Ordner; liefert den neuen Pfad oder "" (Name belegt/ungültig)
    Q_INVOKABLE QString rename(const QString &path, const QString &newName) const;
    Q_INVOKABLE bool trash(const QStringList &paths) const;
    // Kopieren/Verschieben nach dir; bei Namensgleichheit „Name (Kopie)“. Liefert Anzahl erfolgreicher
    Q_INVOKABLE int paste(const QStringList &paths, const QString &dir, bool move) const;
    Q_INVOKABLE bool open(const QString &path) const;
    Q_INVOKABLE QString humanBytes(qint64 b) const;

private:
    static bool copyRecursive(const QString &from, const QString &to);
    static QString freeName(const QString &dir, const QString &name, const QString &suffix);
};

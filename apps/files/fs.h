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
    // Angeheftete Ordner der Seitenleiste (D-164): {name, path, glyph}, nur gerade vorhandene. Sie stehen in
    // der Lesezeichen-Datei von GTK, damit auch die Dateidialoge der GTK-Programme sie zeigen.
    Q_INVOKABLE QVariantList pins() const;
    // Was davon sich anheften lässt: Ordner, die nicht schon in der Seitenleiste stehen
    Q_INVOKABLE QStringList pinnable(const QStringList &paths) const;
    // Anheften oder umsortieren: vor den angehefteten Ordner before, sonst ans Ende
    Q_INVOKABLE bool pin(const QStringList &paths, const QString &before = QString()) const;
    Q_INVOKABLE bool unpin(const QStringList &paths) const;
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
    // Bild als Hintergrund setzen (nocta-ctl liest es im Hintergrund ein); Ergebnis über notice()
    Q_INVOKABLE void setWallpaper(const QString &path);
    Q_INVOKABLE bool open(const QString &path) const;
    Q_INVOKABLE QString humanBytes(qint64 b) const;
    // Laufwerke (USB-Sticks, Windows-Partition …) aus `lsblk -J`: {name, path, glyph, device,
    // mounted, removable}; nicht eingehängte haben path "". Einhängen/Auswerfen über udisks2
    // (udisksctl; Passwortabfrage bei internen Platten über den polkit-Agenten).
    Q_INVOKABLE QVariantList drives() const;
    static QVariantList parseDrives(const QByteArray &lsblkJson);
    // Liefert den Einhängepunkt oder "" (Fehlertext in lastError)
    Q_INVOKABLE QString mount(const QString &device);
    Q_INVOKABLE bool eject(const QString &device, bool powerOff);
    Q_INVOKABLE QString lastError() const { return m_error; }
signals:
    void notice(const QString &text);

private:
    QString m_error;
    static void pinsFollow(const QString &from, const QString &to);
    static bool copyRecursive(const QString &from, const QString &to);
    static QString freeName(const QString &dir, const QString &name, const QString &suffix);
};

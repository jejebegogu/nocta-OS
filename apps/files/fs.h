// Dateioperationen für nocta-files. Alles echt auf dem Dateisystem; Löschen geht in den
// Papierkorb (freedesktop-Spezifikation über QFile::moveToTrash), nie endgültig.
#pragma once
#include <QDateTime>
#include <QObject>
#include <QStringList>
#include <QVariantList>
#include <functional>

class Fs : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList drives READ drives NOTIFY drivesChanged)
    Q_PROPERTY(QStringList busyDrives READ busyDrives NOTIFY busyChanged)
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
    // Adresse des Vorschaubilds, "" für Arten ohne (thumbs.h)
    Q_INVOKABLE QString thumb(const QString &path, const QString &kind, const QDateTime &changed) const;
    Q_INVOKABLE bool archives(const QStringList &paths) const; // alles davon lässt sich entpacken
    Q_INVOKABLE static QString kindName(const QString &path);  // „PNG-Bild“, wie in den Eigenschaften
    Q_INVOKABLE QString size(const QString &path) const;      // "1,2 MB", Ordner: "N Objekte"
    Q_INVOKABLE QString freeSpace(const QString &path) const;  // "47,1 GB frei"
    Q_INVOKABLE QString parentOf(const QString &path) const;
    Q_INVOKABLE static QString nameOf(const QString &path);
    // Neuer Ordner „Neuer Ordner“, „Neuer Ordner 2“ …; liefert den Pfad oder ""
    Q_INVOKABLE QString makeFolder(const QString &dir) const;
    // Mit eigenem Namen (Speichern-Fenster): "" bei belegtem oder ungültigem Namen
    Q_INVOKABLE QString makeFolder(const QString &dir, const QString &name) const;
    Q_INVOKABLE QString freeFolderName(const QString &dir) const; // Vorschlag „Neuer Ordner 2“
    Q_INVOKABLE bool exists(const QString &dir, const QString &name) const;
    // Umbenennen im selben Ordner; liefert den neuen Pfad oder "" (Name belegt/ungültig)
    Q_INVOKABLE QString rename(const QString &path, const QString &newName) const;
    Q_INVOKABLE bool trash(const QStringList &paths) const;
    // Bild als Hintergrund setzen (nocta-ctl liest es im Hintergrund ein); Ergebnis über notice()
    Q_INVOKABLE void setWallpaper(const QString &path);
    Q_INVOKABLE bool open(const QString &path) const;
    Q_INVOKABLE void noteOpened(const QString &path) const; // „Geöffnet“ merken
    Q_INVOKABLE static QString humanBytes(qint64 b);
    // Laufwerke (USB-Sticks, Windows-Partition …) aus `lsblk -J`: {name, path, glyph, device,
    // mounted, removable}; nicht eingehängte haben path "". Einhängen/Auswerfen über udisks2
    // (udisksctl; Passwortabfrage bei internen Platten über den polkit-Agenten).
    // Alles im Hintergrund: Die Passwortfrage kann beliebig lange offen sein.
    QVariantList drives();
    Q_INVOKABLE void refreshDrives();
    QStringList busyDrives() const { return m_busy; }
    static QVariantList parseDrives(const QByteArray &lsblkJson);
    static QString driveError(const QString &raw, const QString &fallback);
    // Antwort: mounted() bzw. ejected(); bis dahin steht das Laufwerk in busyDrives
    Q_INVOKABLE void mount(const QString &device);
    Q_INVOKABLE void eject(const QString &device, bool powerOff);
    static void pinsFollow(const QString &from, const QString &to);
    static QString freeName(const QString &dir, const QString &name, const QString &suffix);
signals:
    void notice(const QString &text);
    void drivesChanged();
    void busyChanged();
    void mounted(const QString &device, const QString &path, const QString &error); // error leer = geklappt
    void ejected(const QString &device, const QString &error);

private:
    void runTool(const QString &program, const QStringList &args, std::function<void(int, QByteArray, QString)> then);
    void setBusy(const QString &device, bool on);
    QVariantList m_drives;
    QStringList m_busy;
    bool m_drivesRead = false, m_reading = false, m_readAgain = false;
};

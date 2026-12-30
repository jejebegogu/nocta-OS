// Dateien der Charakterbögen: Kampagnen und Bilder unter ~/.local/share/nocta/sheets, dazu Export, Import und Auswahl.
//   <Kennung>.json      eine Kampagne, wie im Feld „campaign“ einer .dnd
//   bilder/<Kennung>.*  Bilder, Byte für Byte wie in der .dnd
//   alt/                Stände von früher: vor jedem Ersetzen oder Löschen und einmal am Tag
#pragma once
#include <QHash>
#include <QImage>
#include <QObject>
#include <QSize>
#include <QStringList>
#include <QUrl>
#include <QVariant>

class Store : public QObject {
    Q_OBJECT
public:
    explicit Store(QObject *parent = nullptr);

    Q_INVOKABLE QStringList load();
    Q_INVOKABLE QString save(const QString &id, const QString &json); // leer oder der Fehler
    Q_INVOKABLE void remove(const QString &id);
    Q_INVOKABLE void keepOld(const QString &id);

    Q_INVOKABLE QString addImage(const QUrl &file, int max = 1600); // neue Kennung oder leer
    Q_INVOKABLE QString pasteImage(int max = 1600);
    Q_INVOKABLE bool clipboardHasImage() const;
    Q_INVOKABLE void putImage(const QString &id, const QString &dataUrl);
    Q_INVOKABLE QString imageUrl(const QString &id) const; // file:… oder leer
    Q_INVOKABLE QString imageData(const QString &id) const; // data:…
    Q_INVOKABLE QImage soft(const QString &id) const; // klein und weich, für das Glas über dem eigenen Hintergrund
    Q_INVOKABLE QSize imageSize(const QString &id) const;

    Q_INVOKABLE QString read(const QString &path) const;
    // Speicherfenster von Nocta mit Ort und Namen; Antwort kommt als placed(pfad), leer heißt abgebrochen
    Q_INVOKABLE void place(const QString &name, const QString &ext);
    Q_INVOKABLE QVariantMap write(const QString &path, const QString &text); // {file, path} oder {error}
    Q_INVOKABLE QVariantMap pdf(const QVariantMap &doc, const QString &path);
    Q_INVOKABLE void showFolder(const QString &path);
    Q_INVOKABLE QString target(const QString &name, const QString &ext) const; // freier Name im Download-Ordner
    Q_INVOKABLE void openUrl(const QString &url);
    Q_INVOKABLE void copy(const QString &text);
    Q_INVOKABLE bool clipboardHasText() const;
    // .dnd-Dateien im Download-Ordner, neueste zuerst: {name, path, when}
    Q_INVOKABLE QVariantList found() const;
    // Dateiauswahl von Nocta; Antwort kommt als picked(tag, pfad)
    Q_INVOKABLE void pick(const QString &tag, const QString &title, const QStringList &globs);

signals:
    void picked(const QString &tag, const QString &path);
    void pickFailed(const QString &why);
    void placed(const QString &path);

private:
    QString store(const QImage &img, int max);
    bool m_placing = false;
    QString m_dir, m_images;
    mutable QHash<QString, QString> m_known; // Kennung → Datei
};

// Sieht Klicks, Scrollen und Tasten im Fenster, bevor ein Element sie bekommt
class Watch : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool touch MEMBER m_touch NOTIFY touchChanged) // zuletzt mit dem Finger bedient
    Q_PROPERTY(bool keys MEMBER m_keys NOTIFY keysChanged)    // Strg+Z, Strg+Y, Strg+S, Strg+F und F3 abfangen
public:
    explicit Watch(QObject *parent = nullptr);
    bool eventFilter(QObject *o, QEvent *e) override;
    void setTouch(bool on) { if (on != m_touch) { m_touch = on; emit touchChanged(); } }
signals:
    void press(double x, double y);
    void wheel(double x, double y);
    void undo(bool redo);
    void saveNow();
    void find(int step); // 0: Suche öffnen, 1 und -1: weiter und zurück
    void touchChanged();
    void keysChanged();

private:
    bool m_touch = false, m_keys = false;
};

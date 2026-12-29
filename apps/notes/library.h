// Ablage: Ordner und Notizbücher unter Dokumente/Notizen, dazu Einstellungen, Dateiauswahl, Export
#pragma once
#include <QObject>
#include <atomic>
#include <functional>
#include <QVariantList>

class Library : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString root READ root CONSTANT)
    Q_PROPERTY(double exportProgress READ exportProgress NOTIFY exportChanged) // <0 = keiner
public:
    explicit Library(QObject *parent = nullptr);
    QString root() const { return m_root; }
    double exportProgress() const { return m_progress; }

    Q_INVOKABLE QVariantList list(const QString &dir) const;       // Ordner zuerst, Notizbücher nach Datum
    Q_INVOKABLE QVariantList search(const QString &text) const;    // Namen, alle Ordner
    Q_INVOKABLE QVariantList folders() const;                      // alle Ordner für „Verschieben“
    Q_INVOKABLE QString createFolder(const QString &dir, const QString &name); // Fehlertext oder leer
    Q_INVOKABLE QVariantMap createNotebook(const QString &dir, const QString &name, const QVariantMap &style, const QString &cover);
    Q_INVOKABLE QString rename(const QString &path, const QString &name);
    Q_INVOKABLE QString move(const QString &path, const QString &toDir);
    Q_INVOKABLE QString duplicate(const QString &path);
    Q_INVOKABLE QString trash(const QString &path);
    Q_INVOKABLE QString title(const QString &path) const;
    Q_INVOKABLE QString parentDir(const QString &path) const;
    Q_INVOKABLE void savePreview(const QString &path);             // kleines Bild der ersten Seite
    Q_INVOKABLE QVariantMap fileInfo(const QString &path) const;   // {pdf, pages, name}

    Q_INVOKABLE QVariant loadSettings() const;
    Q_INVOKABLE void saveSettings(const QVariant &v);

    // Dateiauswahl von Nocta; Antwort kommt als picked(tag, pfade)
    Q_INVOKABLE void pick(const QString &tag, const QString &mode, const QString &title, const QStringList &globs, const QString &name = {});
    // format: pdf oder png; from/to ab 0
    Q_INVOKABLE void exportNotebook(const QString &path, const QString &format, const QString &target, int from, int to);
    Q_INVOKABLE void cancelExport() { m_cancel = true; }
    static bool writeExport(const QString &path, const QString &format, const QString &target, int from, int to,
                            const std::function<bool(double)> &progress, QString *error);

signals:
    void picked(const QString &tag, const QStringList &paths);
    void changed();
    void exportChanged();
    void failed(const QString &error);
    void exportDone(const QString &error, const QString &target);

private:
    QVariantMap entry(const QString &path) const;
    QString m_root;
    double m_progress = -1;
    std::atomic<bool> m_cancel{false};
};

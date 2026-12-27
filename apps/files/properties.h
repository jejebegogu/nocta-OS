// „Eigenschaften“ (D-192): alles, was sich über Dateien und Ordner sagen lässt. Ordnergrößen zählt ein
// eigener Thread, damit große Ordner und langsame Laufwerke das Fenster nicht anhalten.
#pragma once
#include <QObject>
#include <QStringList>
#include <QThreadPool>
#include <QVariantMap>
#include <atomic>
#include <functional>
#include <memory>

class Properties : public QObject {
    Q_OBJECT
public:
    explicit Properties(QObject *parent = nullptr);
    ~Properties() override;
    struct Total {
        qint64 bytes = 0, files = 0, folders = 0, unreadable = 0;
    };
    // {name, kind, ext, count, rows: [{label, value}], counting}; counting: total() folgt
    Q_INVOKABLE QVariantMap describe(const QStringList &paths);
    Q_INVOKABLE void stop(); // Zählen abbrechen (Fenster zu)
    // Inhalt ohne die Ordner in paths selbst; folgt keinen Verknüpfungen und bleibt je Pfad auf seinem Laufwerk
    static Total measure(const QStringList &paths, const std::atomic<bool> &cancel, const std::function<void(const Total &)> &progress = {});
    static QString exactBytes(qint64 b); // „98 KB (100.352 Byte)“
signals:
    void total(const QString &size, const QString &content, bool finished);

private:
    void report(const Total &t, bool finished);
    std::shared_ptr<std::atomic<bool>> m_cancel;
    QThreadPool m_pool;
};

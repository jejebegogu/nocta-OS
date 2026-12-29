// Liest mit, was die Bau-VM auf ihre serielle Konsole schreibt (konsole.log, D-162/D-218): Meldungen des Laufs,
// laufende Ausgabe und das Bild des Test-Nocta. Nur lesend, in die VM führt von hier kein Weg.
#pragma once
#include <QAbstractListModel>
#include <QElapsedTimer>
#include <QImage>
#include <QStringList>
#include <QVariantMap>

class Console : public QAbstractListModel {
    Q_OBJECT
    // Letzte Meldung von melden.sh: titel, sha, art, schritt, start, zeit, lauf, ende
    Q_PROPERTY(QVariantMap job READ job NOTIFY jobChanged)
    // Zählt mit jedem Bild hoch, 0 = keins
    Q_PROPERTY(int frame READ frame NOTIFY frameChanged)
public:
    static constexpr int MaxLines = 2000;
    static constexpr qint64 Tail = 2 << 20;     // so weit zurück fängt das Fenster an
    static constexpr qint64 FrameAge = 60000;   // ein stehendes Bild kommt nicht nochmal, nach einer Minute gilt es als alt

    explicit Console(const QString &path, QObject *parent = nullptr) : QAbstractListModel(parent), m_path(path) {}
    // Neues lesen; mehrmals je Sekunde aufrufen
    Q_INVOKABLE void poll();
    int rowCount(const QModelIndex &p = {}) const override { return p.isValid() ? 0 : int(m_lines.size()); }
    QVariant data(const QModelIndex &i, int role) const override;
    QHash<int, QByteArray> roleNames() const override { return {{Qt::DisplayRole, "line"}}; }
    QVariantMap job() const { return m_job; }
    int frame() const { return m_image.isNull() ? 0 : m_frame; }
    QImage image() const { return m_image; }
signals:
    void jobChanged();
    void frameChanged();

private:
    void take(const QByteArray &line);
    void append(const QStringList &lines);
    void clearImage();
    QString m_path;
    qint64 m_pos = -1;
    QByteArray m_rest;
    QStringList m_lines;
    QVariantMap m_job;
    QImage m_image;
    int m_frame = 0;
    QElapsedTimer m_age;
};

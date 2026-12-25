// Symbole zu Startseiten (Windows-Treffer im App-Center): fragt `nocta-ctl icons site URL…` im
// Hintergrund und merkt sich die Antworten. icons: {URL: Pfad}; fehlt eine URL, gibt es (noch)
// kein Symbol und QML zeigt den Anfangsbuchstaben.
#pragma once
#include <QJsonDocument>
#include <QJsonObject>
#include <QObject>
#include <QProcess>
#include <QSet>
#include <QVariantMap>

class SiteIcons : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantMap icons READ icons NOTIFY changed)
public:
    using QObject::QObject;
    QVariantMap icons() const { return m_icons; }

    // Startseiten (mode "site") bzw. Bildadressen ("url") nachladen, die noch nicht angefragt wurden
    Q_INVOKABLE void want(const QStringList &urls, const QString &mode = "site") {
        QStringList fresh;
        for (const QString &u : urls)
            if (!u.isEmpty() && !m_asked.contains(u) && (u.startsWith("https://") || u.startsWith("http://"))) { m_asked.insert(u); fresh << u; }
        if (fresh.isEmpty()) return;
        auto *p = new QProcess(this);
        connect(p, &QProcess::finished, this, [this, p] {
            const QJsonObject o = QJsonDocument::fromJson(p->readAllStandardOutput()).object();
            bool any = false;
            for (auto it = o.begin(); it != o.end(); ++it)
                if (it.value().isString()) { m_icons.insert(it.key(), it.value().toString()); any = true; }
            if (any) emit changed();
            p->deleteLater();
        });
        p->start(qEnvironmentVariable("NOCTA_CTL", "nocta-ctl"), QStringList{"icons", mode} + fresh);
    }

signals:
    void changed();

private:
    QVariantMap m_icons;
    QSet<QString> m_asked;
};

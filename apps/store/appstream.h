// AppStream-Daten der Debian-Paketquellen (DEP-11, von apt mit dem Paket „appstream“ geladen):
// richtiger App-Name, Kurzbeschreibung (deutsch, sonst englisch) und Symbol je Paketname. Damit
// zeigt das App-Center „OBS Studio“ mit Logo statt „obs-studio“ mit Anfangsbuchstaben.
//
// Gelesen werden /var/lib/swcatalog/yaml/*.yml.gz (AppStream ≥ 1.0, Debian trixie) und
// /var/lib/app-info/yaml (ältere). Symbole liegen unter …/icons/<Origin>/<Größe>/<Datei>; apt lädt
// sie wegen /etc/apt/apt.conf.d/51nocta-appstream-icons mit. Das Einlesen läuft im Hintergrund,
// danach steigt `revision`, und QML fragt `info(paket)` neu ab.
#pragma once
#include "i18n.h"
#include <QDir>
#include <QFile>
#include <QHash>
#include <QMetaObject>
#include <QObject>
#include <QProcess>
#include <QVariantMap>
#include <mutex>
#include <thread>

class AppStream : public QObject {
    Q_OBJECT
    Q_PROPERTY(int revision READ revision NOTIFY changed)
public:
    struct Info {
        QString name, summary, icon;
        bool app = false; // Type: desktop-application
    };

    explicit AppStream(QObject *parent = nullptr, QStringList roots = defaultRoots()) : QObject(parent), m_roots(roots) {
        std::thread([this] {
            auto map = load(m_roots);
            QMetaObject::invokeMethod(this, [this, map = std::move(map)]() mutable {
                m_map = std::move(map);
                m_rev++;
                emit changed();
            }, Qt::QueuedConnection);
        }).detach();
    }

    int revision() const { return m_rev; }

    // {name, summary, icon} oder leer, wenn das Paket keine AppStream-Daten hat
    Q_INVOKABLE QVariantMap info(const QString &pkg) const {
        const auto it = m_map.constFind(pkg);
        if (it == m_map.constEnd()) return {};
        return {{"name", it->name}, {"summary", it->summary}, {"icon", it->icon}};
    }

    static QStringList defaultRoots() { return {"/var/lib/swcatalog", "/var/lib/app-info"}; }

    // Eine DEP-11-Datei (entpackt) einlesen; öffentlich für den Test
    static void parse(const QByteArray &text, const QStringList &iconRoots, QHash<QString, Info> &out) {
        QString origin;
        QString pkg, type, nameC, nameDe, sumC, sumDe, stock;
        QList<QPair<int, QString>> cached; // Breite, Datei
        QString block, sub;               // aktueller Schlüssel der obersten / zweiten Ebene
        bool header = false;
        const auto flush = [&] {
            if (!pkg.isEmpty() && !header) {
                Info i;
                i.app = type == "desktop-application";
                i.name = nameDe.isEmpty() ? nameC : nameDe;
                i.summary = sumDe.isEmpty() ? sumC : sumDe;
                // größtes zwischengespeichertes Symbol, das es auf der Platte gibt
                std::sort(cached.begin(), cached.end(), [](auto &a, auto &b) { return a.first > b.first; });
                for (const auto &[w, file] : cached) {
                    for (const QString &root : iconRoots) {
                        const QString p = root + "/icons/" + origin + "/" + QString::number(w) + "x" + QString::number(w) + "/" + file;
                        if (QFile::exists(p)) { i.icon = p; break; }
                    }
                    if (!i.icon.isEmpty()) break;
                }
                if (i.icon.isEmpty()) i.icon = stock; // Name im Symbolthema
                auto old = out.constFind(pkg);
                // Pro Paket die eigentliche App bevorzugen (nicht Schriften, Addons, …)
                if (!i.name.isEmpty() && (old == out.constEnd() || (i.app && !old->app))) out.insert(pkg, i);
            }
            pkg.clear(); type.clear(); nameC.clear(); nameDe.clear(); sumC.clear(); sumDe.clear(); stock.clear();
            cached.clear(); block.clear(); sub.clear();
        };
        int pendingWidth = -1;
        QString pendingFile;
        for (const QByteArray &raw : text.split('\n')) {
            if (raw.startsWith("---")) { flush(); header = false; continue; }
            if (raw.isEmpty()) continue;
            const QString line = QString::fromUtf8(raw);
            const bool top = !line.startsWith(' ') && !line.startsWith('-');
            if (top) {
                const int c = line.indexOf(':');
                block = line.left(c);
                sub.clear();
                const QString val = line.mid(c + 1).trimmed();
                if (block == "File") header = true; // Kopf-Dokument (File: DEP-11, Origin: …)
                else if (header && block == "Origin") origin = val;
                else if (block == "Package") pkg = val;
                else if (block == "Type") type = val;
                continue;
            }
            if (block == "Name" || block == "Summary") {
                const QString t = line.trimmed();
                QString *c = nullptr, *d = nullptr;
                if (block == "Name") { c = &nameC; d = &nameDe; } else { c = &sumC; d = &sumDe; }
                const auto val = [&](int n) {
                    QString v = t.mid(n).trimmed();
                    if (v.size() >= 2 && (v.startsWith('\'') || v.startsWith('"'))) v = v.mid(1, v.size() - 2).replace("''", "'");
                    return v;
                };
                if (t.startsWith("C: ")) *c = val(3);
                else if (!nocta::german()) continue;
                else if (t.startsWith("de: ")) *d = val(4);
                else if (t.startsWith("de_DE: ") && d->isEmpty()) *d = val(7);
            } else if (block == "Icon") {
                const QString t = line.trimmed();
                if (!line.startsWith("    ") && !line.startsWith("  - ")) {
                    // zweite Ebene: cached:, stock:, remote:
                    sub = t.section(':', 0, 0);
                    if (sub == "stock") stock = t.section(':', 1).trimmed();
                    continue;
                }
                if (sub != "cached") continue;
                QString kv = t.startsWith("- ") ? t.mid(2) : t;
                if (t.startsWith("- ")) { pendingWidth = -1; pendingFile.clear(); }
                if (kv.startsWith("name:")) pendingFile = kv.mid(5).trimmed();
                else if (kv.startsWith("width:")) pendingWidth = kv.mid(6).trimmed().toInt();
                else if (kv.startsWith("scale:") && kv.mid(6).trimmed() != "1") pendingWidth = -2; // @2-Varianten auslassen
                if (pendingWidth > 0 && !pendingFile.isEmpty()) { cached.append({pendingWidth, pendingFile}); pendingWidth = -1; }
            }
        }
        flush();
    }

signals:
    void changed();

private:
    static QHash<QString, Info> load(const QStringList &roots) {
        QHash<QString, Info> out;
        for (const QString &root : roots) {
            const QDir dir(root + "/yaml");
            for (const QString &f : dir.entryList({"*.yml.gz", "*.yml"}, QDir::Files)) {
                QByteArray text;
                if (f.endsWith(".gz")) {
                    QProcess gz;
                    gz.start("gzip", {"-dc", dir.filePath(f)});
                    if (!gz.waitForFinished(20000)) continue;
                    text = gz.readAllStandardOutput();
                } else {
                    QFile file(dir.filePath(f));
                    if (!file.open(QIODevice::ReadOnly)) continue;
                    text = file.readAll();
                }
                parse(text, roots, out);
            }
        }
        return out;
    }

    QStringList m_roots;
    QHash<QString, Info> m_map;
    int m_rev = 0;
};

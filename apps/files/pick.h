// Dateiauswahl für andere Apps (nocta-files --pick JSON), aufgerufen vom Portal-Dienst
// nocta-portal (org.freedesktop.impl.portal.FileChooser, D-135). Die Anfrage kommt als JSON:
//   {"mode":"open|save|folder","title":…,"accept":…,"multiple":bool,"folder":PFAD,"name":…,
//    "filters":[{"name":…,"globs":[…],"mimes":[…]}],"filter":INDEX}
// Ergebnis auf stdout: {"paths":[…],"filter":INDEX}, Exit 0. Abbrechen: Exit 1 ohne Ausgabe.
#pragma once
#include "i18n.h"
#include <QCoreApplication>
#include <QDir>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMimeDatabase>
#include <QObject>
#include <QVariantList>
#include <cstdio>

class Pick : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString mode MEMBER m_mode CONSTANT)
    Q_PROPERTY(QString title MEMBER m_title CONSTANT)
    Q_PROPERTY(QString acceptLabel MEMBER m_accept CONSTANT)
    Q_PROPERTY(bool multiple MEMBER m_multiple CONSTANT)
    Q_PROPERTY(QString startDir MEMBER m_folder CONSTANT)
    Q_PROPERTY(QString currentName MEMBER m_name CONSTANT)
    Q_PROPERTY(QVariantList filters MEMBER m_filters CONSTANT)
    Q_PROPERTY(int filterIndex MEMBER m_filter CONSTANT)
public:
    explicit Pick(const QByteArray &json, QObject *parent = nullptr) : QObject(parent) {
        const QJsonObject o = QJsonDocument::fromJson(json).object();
        m_mode = o.value("mode").toString("open");
        if (m_mode != "save" && m_mode != "folder") m_mode = "open";
        m_multiple = m_mode == "open" && o.value("multiple").toBool();
        m_title = o.value("title").toString();
        if (m_title.isEmpty() || isGenericTitle(m_title))
            m_title = m_mode == "save" ? nocta::tr("Speichern unter") : m_mode == "folder" ? nocta::tr("Ordner wählen") : (m_multiple ? nocta::tr("Dateien öffnen") : nocta::tr("Datei öffnen"));
        m_accept = o.value("accept").toString();
        // Englische Standardtexte der Apps durch deutsche ersetzen, eigene Beschriftungen bleiben
        if (m_accept.isEmpty() || isGenericAccept(m_accept))
            m_accept = m_mode == "save" ? nocta::tr("Speichern") : m_mode == "folder" ? nocta::tr("Ordner wählen") : nocta::tr("Öffnen");
        m_accept.remove('_'); // GTK-Mnemonics („_Open“)
        m_folder = o.value("folder").toString();
        if (!QFileInfo(m_folder).isDir()) m_folder = QDir::homePath();
        m_name = o.value("name").toString();
        m_filters = filtersFrom(o.value("filters").toArray());
        m_filter = qBound(0, o.value("filter").toInt(0), qMax(0, int(m_filters.size()) - 1));
    }

    // Filter mit Mime-Typen in Dateimuster für FolderListModel übersetzen
    static QVariantList filtersFrom(const QJsonArray &in) {
        QVariantList out;
        QMimeDatabase db;
        for (const auto &v : in) {
            const QJsonObject f = v.toObject();
            QStringList globs;
            for (const auto &g : f.value("globs").toArray()) globs << g.toString();
            for (const auto &m : f.value("mimes").toArray()) {
                const QString t = m.toString();
                if (t.endsWith("/*")) { // z. B. image/*: alle bekannten Muster dieser Gruppe
                    const QString group = t.left(t.size() - 1);
                    for (const QMimeType &mt : db.allMimeTypes())
                        if (mt.name().startsWith(group)) globs << mt.globPatterns();
                } else {
                    globs << db.mimeTypeForName(t).globPatterns();
                }
            }
            globs.removeDuplicates();
            if (globs.isEmpty()) continue;
            out << QVariantMap{{"name", f.value("name").toString()}, {"globs", globs}};
        }
        return out;
    }

    static bool isGenericTitle(const QString &t) {
        static const QStringList g{"Open File", "Open Files", "Open", "Save File", "Save", "Save As", "All Files", "Select Folder", "Open Folder", "Choose Folder"};
        return g.contains(t.trimmed(), Qt::CaseInsensitive);
    }
    static bool isGenericAccept(const QString &t) {
        static const QStringList g{"_Open", "Open", "_Save", "Save", "_Select", "Select", "Choose", "OK"};
        return g.contains(t.trimmed(), Qt::CaseInsensitive);
    }

    Q_INVOKABLE bool exists(const QString &path) const { return QFileInfo::exists(path); }
    Q_INVOKABLE bool isDir(const QString &path) const { return QFileInfo(path).isDir(); }

    Q_INVOKABLE void accept(const QStringList &paths, int filter) {
        QJsonObject o{{"paths", QJsonArray::fromStringList(paths)}, {"filter", filter}};
        const QByteArray out = QJsonDocument(o).toJson(QJsonDocument::Compact) + "\n";
        fwrite(out.constData(), 1, size_t(out.size()), stdout);
        fflush(stdout);
        QCoreApplication::exit(0);
    }
    Q_INVOKABLE void cancel() { QCoreApplication::exit(1); }

private:
    QString m_mode, m_title, m_accept, m_folder, m_name;
    bool m_multiple = false;
    QVariantList m_filters;
    int m_filter = 0;
};

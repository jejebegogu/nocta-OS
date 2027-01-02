// Übersetzung der Qt-Apps (D-160). Quelltext ist Deutsch, i18n/*.json enthält das Englische:
// {"deutscher Text": "English text"}. QML nimmt qsTr("…"), C++ nimmt nocta::tr("…").
// Was fehlt, bleibt deutsch; der Test von nocta-i18n meldet fehlende Einträge.
// Sprachregel wie in crates/nocta-i18n: Deutsch bei „de…“, sonst Englisch.
#pragma once
#include <QCoreApplication>
#include <QFile>
#include <QHash>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocale>
#include <QTranslator>

namespace nocta {

// Locale-Name („en_US.UTF-8“) aus der Umgebung, sonst aus /etc/default/locale. „C“ zählt nicht.
inline QString localeName() {
    const auto real = [](const QString &v) { return !v.isEmpty() && v != "C" && v != "POSIX" && !v.startsWith("C."); };
    for (const char *k : {"NOCTA_LANG", "LC_ALL", "LC_MESSAGES", "LANG"}) {
        const QString v = qEnvironmentVariable(k);
        if (real(v)) return v;
    }
#ifdef Q_OS_ANDROID
    return QLocale::system().name();
#endif
    QFile f("/etc/default/locale");
    if (f.open(QIODevice::ReadOnly))
        for (const QByteArray &line : f.readAll().split('\n'))
            if (line.startsWith("LANG=")) {
                const QString v = QString::fromUtf8(line.mid(5)).remove('"').trimmed();
                if (real(v)) return v;
            }
    return QStringLiteral("de_DE.UTF-8");
}

inline bool german() { return localeName().startsWith("de"); }

inline QHash<QString, QString> loadCatalog() {
    QHash<QString, QString> out;
    if (german()) return out;
    for (const char *name : {"apps", "shell", "system", "notes"}) {
        QFile f(QStringLiteral(":/i18n/%1.json").arg(QLatin1String(name)));
        if (!f.open(QIODevice::ReadOnly)) continue;
        const QJsonObject o = QJsonDocument::fromJson(f.readAll()).object();
        for (auto it = o.begin(); it != o.end(); ++it) out.insert(it.key(), it.value().toString());
    }
    return out;
}

inline QHash<QString, QString> &catalog() {
    static QHash<QString, QString> c = loadCatalog();
    return c;
}

inline QString tr(const char *text) {
    const QString de = QString::fromUtf8(text);
    return catalog().value(de, de);
}

class Translator : public QTranslator {
public:
    using QTranslator::QTranslator;
    bool isEmpty() const override { return catalog().isEmpty(); }
    QString translate(const char *, const char *text, const char *, int) const override {
        const auto it = catalog().constFind(QString::fromUtf8(text));
        return it == catalog().constEnd() ? QString() : *it;
    }
};

// Gleich nach QGuiApplication aufrufen: Texte, Zahlen und Datum in der Systemsprache
inline void installLanguage(QCoreApplication &app) {
    QLocale::setDefault(QLocale(localeName().section('.', 0, 0)));
    // Vor dem Anmelden laden: Fehlt /etc/default/locale, übersetzt Qt schon beim Laden die Fehlermeldung und fragt sonst
    // den halb fertigen Katalog (Absturz beim Start)
    catalog();
    app.installTranslator(new Translator(&app));
}

// Sprache im laufenden Programm wechseln, auch für alles, was es startet. Danach
// QQmlEngine::retranslate() aufrufen.
inline void setLanguage(const QString &locale) {
    for (const char *k : {"NOCTA_LANG", "LC_ALL", "LANG"}) qputenv(k, locale.toUtf8());
    catalog() = loadCatalog();
    QLocale::setDefault(QLocale(localeName().section('.', 0, 0)));
}

} // namespace nocta

// „Öffnen mit“ und „Ausführen“ (D-166): Programme aus den Desktop-Dateien, Zuordnung nach MIME-Typ
// wie xdg-mime (mimeapps.list), Start mit den Feldcodes aus Exec.
#pragma once
#include <QMimeType>
#include <QObject>
#include <QStringList>
#include <QVariantMap>

class OpenWith : public QObject {
    Q_OBJECT
public:
    using QObject::QObject;
    struct Entry {
        QString id, name, icon, exec, workdir, tryExec; // id mit „.desktop“
        QStringList mimes;
        bool noDisplay = false, terminal = false, windows = false; // windows: Verknüpfung aus nocta-run
        // Nimmt das Programm Dateien an (Feldcode in Exec)?
        bool takesFiles() const;
    };
    // {apps: [{id, name, icon, recommended, isDefault}], type: "Shell-Skript", always: bool}
    // Empfohlene zuerst, die Standard-App ganz vorn. always: „Immer damit öffnen“ ist sinnvoll.
    Q_INVOKABLE QVariantMap choices(const QStringList &paths) const;
    Q_INVOKABLE bool launch(const QString &id, const QStringList &paths) const;
    // Standard-App für die Art dieser Dateien, in ~/.config/mimeapps.list
    Q_INVOKABLE bool setDefault(const QString &id, const QStringList &paths) const;
    // Was „Ausführen“ täte: "script", "java", "program", "batch" oder "" (nicht ausführbar)
    Q_INVOKABLE QString runKind(const QString &path) const;
    Q_INVOKABLE bool run(const QString &path) const;

    // Mit der Standard-App öffnen; führt nie etwas aus. false, wenn es keine gibt
    static bool openDefault(const QString &path);
    static QString defaultApp(const QString &path);
    static QList<Entry> entries();
    static Entry parse(const QString &id, const QString &content, const QString &lang); // name "" = ungültig
    // Befehlszeilen zu einem Eintrag: eine für alle Dateien (%F, %U) oder eine je Datei (%f, %u)
    static QList<QStringList> commands(const Entry &e, const QStringList &paths);
    static QString withDefault(const QString &mimeapps, const QStringList &mimes, const QString &app);
};

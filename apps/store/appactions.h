// Aktionen für installierte Apps im App-Center: Desktop-Eintrag finden, starten,
// Desktop-Verknüpfung anlegen, ans Dock anheften (nocta-ctl dock) und eine Mitteilung schicken.
#pragma once
#include "i18n.h"
#include <QDBusConnection>
#include <QDBusMessage>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QJsonDocument>
#include <QJsonObject>
#include <QObject>
#include <QProcess>
#include <QRegularExpression>
#include <QStandardPaths>

class AppActions : public QObject {
    Q_OBJECT
public:
    explicit AppActions(QObject *parent = nullptr) : QObject(parent) {}

    // Desktop-Eintrag eines Debian-Pakets (dpkg-Dateiliste), leer ohne sichtbaren Eintrag
    Q_INVOKABLE QString desktopForPackage(const QString &pkg) const {
        QProcess p;
        p.start("dpkg-query", {"-L", pkg});
        if (!p.waitForFinished(3000)) return {};
        const QStringList lines = QString::fromUtf8(p.readAllStandardOutput()).split('\n');
        for (const QString &l : lines) {
            if (l.startsWith("/usr/share/applications/") && l.endsWith(".desktop") && visible(l)) return l;
        }
        return {};
    }

    // Desktop-Eintrag einer Flatpak-App (Konto oder System)
    Q_INVOKABLE QString desktopForFlatpak(const QString &id) const {
        const QString file = "/exports/share/applications/" + id + ".desktop";
        const QString user = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/flatpak" + file;
        if (QFile::exists(user)) return user;
        if (QFile::exists("/var/lib/flatpak" + file)) return "/var/lib/flatpak" + file;
        return {};
    }

    // Desktop-Eintrag, dessen Exec-Programm `cmd` ist (für Apps aus Herstellerquellen)
    Q_INVOKABLE QString desktopForCommand(const QString &cmd) const {
        if (cmd.isEmpty()) return {};
        for (const QString &d : QStandardPaths::standardLocations(QStandardPaths::ApplicationsLocation)) {
            for (const QString &f : QDir(d).entryList({"*.desktop"}, QDir::Files)) {
                const QString path = d + "/" + f;
                if (field(path, "Exec").section(' ', 0, 0).section('/', -1) == cmd && visible(path)) return path;
            }
        }
        return {};
    }

    Q_INVOKABLE QString iconOf(const QString &desktop) const { return field(desktop, "Icon"); }
    Q_INVOKABLE QString nameOf(const QString &desktop) const {
        const QString lang = nocta::localeName().section('_', 0, 0);
        const QString loc = field(desktop, "Name[" + lang + "]");
        return loc.isEmpty() ? field(desktop, "Name") : loc;
    }

    // App aus ihrem Desktop-Eintrag starten (Feldcodes wie %U entfernt)
    Q_INVOKABLE bool launch(const QString &desktop) const {
        QString exec = field(desktop, "Exec");
        if (exec.isEmpty()) return false;
        exec.remove(QRegularExpression("%[fFuUdDnNickvm]"));
        return QProcess::startDetached("sh", {"-c", exec.trimmed()});
    }

    // Verknüpfung auf dem Schreibtisch (~/Schreibtisch bzw. XDG_DESKTOP_DIR); Pfad oder leer
    Q_INVOKABLE QString createShortcut(const QString &desktop) const {
        if (!QFile::exists(desktop)) return {};
        const QString dir = QStandardPaths::writableLocation(QStandardPaths::DesktopLocation);
        if (dir.isEmpty() || !QDir().mkpath(dir)) return {};
        const QString dest = dir + "/" + QFileInfo(desktop).fileName();
        QFile::remove(dest);
        if (!QFile::copy(desktop, dest)) return {};
        // ausführbar = vertrauenswürdig für Dateimanager, die das prüfen
        QFile::setPermissions(dest, QFile::permissions(dest) | QFileDevice::ExeOwner | QFileDevice::WriteOwner);
        return dest;
    }
    Q_INVOKABLE bool hasShortcut(const QString &desktop) const {
        const QString dir = QStandardPaths::writableLocation(QStandardPaths::DesktopLocation);
        return !desktop.isEmpty() && QFile::exists(dir + "/" + QFileInfo(desktop).fileName());
    }

    // Im Dock anheften (Desktop-ID = Dateiname ohne .desktop)
    Q_INVOKABLE bool pin(const QString &desktop) const { return dock({"pin", desktopId(desktop)}).value("ok").toBool(); }
    Q_INVOKABLE bool isPinned(const QString &desktop) const {
        if (desktop.isEmpty()) return false;
        return dock({"list"}).value("pinned").toVariant().toStringList().contains(desktopId(desktop));
    }

    // Mitteilung über org.freedesktop.Notifications (nocta-notifyd), still: den Klang spielt main.cpp
    Q_INVOKABLE void notify(const QString &summary, const QString &body, const QString &icon) const {
        QDBusMessage m = QDBusMessage::createMethodCall("org.freedesktop.Notifications", "/org/freedesktop/Notifications",
                                                        "org.freedesktop.Notifications", "Notify");
        m << QString(nocta::tr("App-Center")) << uint(0) << icon << summary << body << QStringList() << QVariantMap{{"suppress-sound", true}} << int(-1);
        QDBusConnection::sessionBus().call(m, QDBus::NoBlock);
    }

private:
    static QString desktopId(const QString &desktop) { return QFileInfo(desktop).completeBaseName(); }

    static QString field(const QString &desktop, const QString &key) {
        QFile f(desktop);
        if (!f.open(QIODevice::ReadOnly | QIODevice::Text)) return {};
        bool main = false;
        while (!f.atEnd()) {
            const QString line = QString::fromUtf8(f.readLine()).trimmed();
            if (line.startsWith('[')) { main = line == "[Desktop Entry]"; continue; }
            if (main && line.startsWith(key + "=")) return line.mid(key.size() + 1);
        }
        return {};
    }
    static bool visible(const QString &desktop) {
        return field(desktop, "NoDisplay") != "true" && field(desktop, "Hidden") != "true" && field(desktop, "Type") == "Application";
    }
    static QJsonObject dock(const QStringList &args) {
        const QString ctl = qEnvironmentVariable("NOCTA_CTL", "nocta-ctl");
        QProcess p;
        p.start(ctl, QStringList{"dock"} + args);
        if (!p.waitForFinished(3000)) return {};
        return QJsonDocument::fromJson(p.readAllStandardOutput()).object();
    }
};

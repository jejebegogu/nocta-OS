#include "openwith.h"
#include "opened.h"
#include "i18n.h"
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QMimeDatabase>
#include <QProcess>
#include <QSaveFile>
#include <QSet>
#include <QStandardPaths>
#include <QUrl>
#include <algorithm>

namespace {
const char *DEFAULTS = "[Default Applications]";
const char *ADDED = "[Added Associations]";
const char *UNKNOWN = "application/octet-stream";

QString readText(const QString &path) {
    QFile f(path);
    return f.open(QIODevice::ReadOnly) ? QString::fromUtf8(f.readAll()) : QString();
}

QString userList() { return QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation) + "/mimeapps.list"; }

// Alle mimeapps.list, die des Benutzers zuerst: Abschnitt → MIME-Typ → Apps
using Section = QHash<QString, QStringList>;
Section associations(const char *section) {
    Section out;
    for (const QString &dir : QStandardPaths::standardLocations(QStandardPaths::GenericConfigLocation)) {
        bool in = false;
        for (const QString &raw : readText(dir + "/mimeapps.list").split('\n')) {
            const QString line = raw.trimmed();
            if (line.startsWith('[')) { in = line == QLatin1String(section); continue; }
            const int eq = line.indexOf('=');
            if (in && eq > 0 && !line.startsWith('#'))
                for (const QString &app : line.mid(eq + 1).split(';', Qt::SkipEmptyParts)) out[line.left(eq).trimmed()] << app.trimmed();
        }
    }
    return out;
}

// Der Typ mit seinen anderen Namen, dann die allgemeineren Typen (Shell-Skript → Text)
QList<QStringList> levels(const QMimeType &t) {
    QList<QStringList> out{QStringList(t.name()) + t.aliases()};
    for (const QString &p : t.allAncestors()) {
        if (p == UNKNOWN) continue;
        out << QStringList(p) + QMimeDatabase().mimeTypeForName(p).aliases();
    }
    return out;
}

bool overlaps(const QStringList &a, const QStringList &b) {
    return std::any_of(a.begin(), a.end(), [&](const QString &x) { return b.contains(x); });
}

// Passende Apps, die beste zuerst: je Stufe die eingestellte, dann alle, die den Typ nennen. Ganz hinten
// stehen Einträge ohne eigenes Symbol im Starter: Python und Java melden sich so an und würden die Datei
// ausführen. standard: die App für den Doppelklick; so ein Eintrag wird das nur, wenn er eingestellt ist.
QStringList matching(const QMimeType &t, const QList<OpenWith::Entry> &all, QString *standard = nullptr) {
    static const auto known = [](const QList<OpenWith::Entry> &l, const QString &id) {
        return std::any_of(l.begin(), l.end(), [&](const OpenWith::Entry &e) { return e.id == id; });
    };
    if (t.name() == UNKNOWN) return {};
    const Section def = associations(DEFAULTS), added = associations(ADDED);
    QStringList out, hidden;
    const auto add = [&](const QString &id) { if (!out.contains(id) && known(all, id)) out << id; };
    for (const QStringList &names : levels(t)) {
        for (const QString &n : names) for (const QString &id : def.value(n)) add(id);
        for (const QString &n : names) for (const QString &id : added.value(n)) add(id);
        for (const OpenWith::Entry &e : all) if (overlaps(e.mimes, names)) {
            if (e.noDisplay) hidden << e.id;
            else add(e.id);
        }
    }
    if (standard) *standard = out.value(0);
    for (const QString &id : hidden) add(id);
    return out;
}

// Werte in Desktop-Dateien: \s \n \t \r und "\\"
QString unescape(const QString &v) {
    QString out;
    for (int i = 0; i < v.size(); ++i) {
        if (v[i] != '\\' || i + 1 == v.size()) { out += v[i]; continue; }
        const QChar c = v[++i];
        if (c == 's') out += ' ';
        else if (c == 'n') out += '\n';
        else if (c == 't') out += '\t';
        else if (c == 'r') out += '\r';
        else if (c == '\\') out += '\\';
        else { out += '\\'; out += c; }
    }
    return out;
}

// Exec in Argumente zerlegen; in Anführungszeichen maskiert der Rückstrich das nächste Zeichen
QStringList splitExec(const QString &exec) {
    QStringList out;
    QString cur;
    bool quoted = false, any = false;
    for (int i = 0; i < exec.size(); ++i) {
        const QChar c = exec[i];
        if (quoted && c == '\\' && i + 1 < exec.size()) cur += exec[++i];
        else if (c == '"') { quoted = !quoted; any = true; }
        else if (c.isSpace() && !quoted) {
            if (any || !cur.isEmpty()) out << cur;
            cur.clear(); any = false;
        } else cur += c;
    }
    if (any || !cur.isEmpty()) out << cur;
    return out;
}

bool isElf(const QString &path) {
    QFile f(path);
    return f.open(QIODevice::ReadOnly) && f.read(4) == QByteArray("\x7f" "ELF", 4);
}

bool start(QStringList argv, const QString &dir) {
    const QString prog = argv.takeFirst();
    return QProcess::startDetached(prog, argv, dir);
}
} // namespace

bool OpenWith::Entry::takesFiles() const {
    if (windows) return true;
    for (const char *c : {"%f", "%F", "%u", "%U"}) if (exec.contains(QLatin1String(c))) return true;
    return false;
}

OpenWith::Entry OpenWith::parse(const QString &id, const QString &content, const QString &lang) {
    QHash<QString, QString> k;
    bool in = false;
    for (const QString &raw : content.split('\n')) {
        const QString line = raw.trimmed();
        if (line.startsWith('[')) { in = line == "[Desktop Entry]"; continue; }
        const int eq = line.indexOf('=');
        if (!in || eq <= 0 || line.startsWith('#')) continue;
        const QString key = line.left(eq).trimmed();
        if (!k.contains(key)) k[key] = line.mid(eq + 1).trimmed();
    }
    Entry e;
    if (k["Type"] != "Application" || k["Hidden"] == "true" || k["Exec"].isEmpty()) return e;
    e.id = id;
    e.name = unescape(k.value("Name[" + lang + "]", k["Name"]));
    e.icon = k["Icon"];
    e.exec = unescape(k["Exec"]);
    e.workdir = unescape(k["Path"]);
    e.tryExec = k["TryExec"];
    e.mimes = k["MimeType"].split(';', Qt::SkipEmptyParts);
    e.noDisplay = k["NoDisplay"] == "true";
    e.terminal = k["Terminal"] == "true";
    e.windows = k.contains("X-Nocta-Lnk") && splitExec(e.exec).contains("nocta-run");
    return e;
}

QList<OpenWith::Entry> OpenWith::entries() {
    QList<Entry> out;
    QSet<QString> seen;
    for (const QString &dir : QStandardPaths::standardLocations(QStandardPaths::ApplicationsLocation)) {
        for (const QString &f : QDir(dir).entryList({"*.desktop"}, QDir::Files, QDir::Name)) {
            if (seen.contains(f)) continue;
            seen << f; // auch eine versteckte Benutzerkopie verdeckt den Systemeintrag
            const Entry e = parse(f, readText(dir + "/" + f), nocta::german() ? "de" : "en");
            if (e.name.isEmpty()) continue;
            if (!e.tryExec.isEmpty() && QStandardPaths::findExecutable(e.tryExec).isEmpty()) continue;
            out << e;
        }
    }
    std::sort(out.begin(), out.end(), [](const Entry &a, const Entry &b) { return a.name.compare(b.name, Qt::CaseInsensitive) < 0; });
    return out;
}

QString OpenWith::defaultApp(const QString &path) {
    QString id;
    matching(QMimeDatabase().mimeTypeForFile(path), entries(), &id);
    return id;
}

QVariantMap OpenWith::choices(const QStringList &paths) const {
    const QList<Entry> all = entries();
    QStringList rec, types;
    for (int i = 0; i < paths.size(); ++i) {
        const QMimeType t = QMimeDatabase().mimeTypeForFile(paths[i]);
        if (types.contains(t.name())) continue;
        const QStringList m = matching(t, all);
        // Bei mehreren Dateien nur, was mit allen umgehen kann
        if (types.isEmpty()) rec = m;
        else rec.removeIf([&](const QString &id) { return !m.contains(id); });
        types << t.name();
    }
    QString def = types.isEmpty() ? QString() : defaultApp(paths[0]);
    for (const QString &p : paths) if (types.size() > 1 && defaultApp(p) != def) { def.clear(); break; }
    const auto row = [&](const Entry &e, bool recommended) {
        return QVariantMap{{"id", e.id}, {"name", e.name}, {"icon", e.icon}, {"recommended", recommended}, {"isDefault", e.id == def}};
    };
    QVariantList apps;
    for (const QString &id : rec)
        for (const Entry &e : all) if (e.id == id) apps << row(e, true);
    for (const Entry &e : all)
        if (!rec.contains(e.id) && !e.noDisplay && e.takesFiles() && e.id != "nocta-files.desktop") apps << row(e, false);
    // Ordner öffnet dieser Dateimanager selbst; „unbekannt“ wäre eine Zuordnung für alles Mögliche
    const bool always = !types.isEmpty() && !types.contains("inode/directory") && !types.contains(UNKNOWN);
    return {{"apps", apps}, {"always", always}, {"type", types.size() == 1 ? QMimeDatabase().mimeTypeForName(types[0]).comment() : QString()}};
}

QList<QStringList> OpenWith::commands(const Entry &e, const QStringList &paths) {
    const QStringList parts = splitExec(e.exec);
    const auto url = [](const QString &p) { return QString::fromLatin1(QUrl::fromLocalFile(p).toEncoded()); };
    const bool list = !e.windows && (e.exec.contains("%F") || e.exec.contains("%U"));
    const auto build = [&](const QStringList &files) {
        QStringList out;
        for (const QString &a : parts) {
            if (a == "%F") { out << files; continue; }
            if (a == "%U") { for (const QString &f : files) out << url(f); continue; }
            if (a == "%i") { if (!e.icon.isEmpty()) out << "--icon" << e.icon; continue; }
            QString s;
            for (int i = 0; i < a.size(); ++i) {
                if (a[i] != '%' || i + 1 == a.size()) { s += a[i]; continue; }
                const QChar c = a[++i];
                if (c == '%') s += '%';
                else if (c == 'f' || c == 'F') s += files.value(0);
                else if (c == 'u' || c == 'U') s += files.isEmpty() ? QString() : url(files[0]);
                else if (c == 'c') s += e.name;
            }
            if (!s.isEmpty() || a.isEmpty()) out << s;
        }
        // Windows-Programme bekommen die Datei angehängt, als Pfad auf Laufwerk Z: (= /)
        if (e.windows) for (const QString &f : files) out << "Z:" + QString(f).replace('/', '\\');
        if (e.terminal) out = QStringList{"nocta-terminal", "--title", e.name, "-e"} + out;
        return out;
    };
    QList<QStringList> out;
    if (list) out << build(paths);
    else for (const QString &p : paths) out << build({p});
    return out;
}

bool OpenWith::launch(const QString &id, const QStringList &paths) const {
    for (const Entry &e : entries()) {
        if (e.id != id) continue;
        bool ok = !paths.isEmpty();
        for (const QStringList &c : commands(e, paths)) ok = start(c, e.workdir) && ok;
        if (ok) for (const QString &p : paths) Opened::note(p);
        return ok;
    }
    return false;
}

bool OpenWith::openDefault(const QString &path) {
    const QString id = defaultApp(path);
    return !id.isEmpty() && OpenWith().launch(id, {path});
}

// `typ=app` in [Default Applications] setzen und in [Added Associations] vorn eintragen, alles andere bleibt
QString OpenWith::withDefault(const QString &mimeapps, const QStringList &mimes, const QString &app) {
    QStringList lines = mimeapps.split('\n');
    while (!lines.isEmpty() && lines.last().trimmed().isEmpty()) lines.removeLast();
    for (const char *section : {DEFAULTS, ADDED}) {
        int at = -1;
        for (int i = 0; i < lines.size() && at < 0; ++i) if (lines[i].trimmed() == QLatin1String(section)) at = i;
        if (at < 0) {
            if (!lines.isEmpty()) lines << "";
            at = lines.size();
            lines << section;
        }
        QStringList fresh;
        for (const QString &m : mimes) {
            QStringList apps{app};
            for (int i = at + 1; i < lines.size() && !lines[i].trimmed().startsWith('[');) {
                const int eq = lines[i].indexOf('=');
                if (eq <= 0 || lines[i].left(eq).trimmed() != m) { ++i; continue; }
                if (section == ADDED) for (const QString &a : lines[i].mid(eq + 1).split(';', Qt::SkipEmptyParts)) if (!apps.contains(a.trimmed())) apps << a.trimmed();
                lines.removeAt(i);
            }
            fresh << m + "=" + (section == ADDED ? apps.join(';') + ";" : app);
        }
        for (int i = 0; i < fresh.size(); ++i) lines.insert(at + 1 + i, fresh[i]);
    }
    return lines.join('\n') + "\n";
}

bool OpenWith::setDefault(const QString &id, const QStringList &paths) const {
    QStringList mimes;
    for (const QString &p : paths) {
        const QMimeType t = QMimeDatabase().mimeTypeForFile(p);
        if (t.name() == UNKNOWN) continue;
        // Auch die anderen Namen: Programme und Vorgaben nennen mal diesen, mal jenen
        for (const QString &n : QStringList(t.name()) + t.aliases()) if (!mimes.contains(n)) mimes << n;
    }
    if (mimes.isEmpty()) return false;
    const QString path = userList();
    QDir().mkpath(QFileInfo(path).path());
    QFile old(path);
    if (old.exists() && !old.open(QIODevice::ReadOnly)) return false; // nie Unlesbares überschreiben
    QSaveFile f(path);
    if (!f.open(QIODevice::WriteOnly)) return false;
    f.write(withDefault(QString::fromUtf8(old.isOpen() ? old.readAll() : QByteArray()), mimes, id).toUtf8());
    return f.commit();
}

QString OpenWith::runKind(const QString &path) const {
    const QFileInfo fi(path);
    if (!fi.isFile()) return {};
    const QString ext = fi.suffix().toLower();
    if (ext == "bat" || ext == "cmd") return "batch";
    const QMimeType t = QMimeDatabase().mimeTypeForFile(path);
    if (t.inherits("application/java-archive")) return "java";
    if (ext == "appimage") return "program";
    if (isElf(path)) return t.name() == "application/x-executable" || t.name() == "application/x-pie-executable" || fi.isExecutable() ? "program" : "";
    if (t.inherits("application/x-shellscript")) return "script";
    QFile f(path);
    return f.open(QIODevice::ReadOnly) && f.read(2) == "#!" ? "script" : "";
}

bool OpenWith::run(const QString &path) const {
    const QString kind = runKind(path), dir = QFileInfo(path).absolutePath();
    if (kind.isEmpty()) return false;
    Opened::note(path);
    if (kind == "batch") return start({"nocta-run", "--open", path}, dir);
    const QString helper = qEnvironmentVariable("NOCTA_RUN_FILE", "/usr/lib/nocta/run-file");
    return start({"nocta-terminal", "--title", QFileInfo(path).fileName(), "-e", helper, kind, path}, dir);
}

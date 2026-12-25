#include "transfer.h"
#include <QClipboard>
#include <QDBusArgument>
#include <QDBusConnection>
#include <QDBusConnectionInterface>
#include <QDBusMessage>
#include <QDBusMetaType>
#include <QDBusUnixFileDescriptor>
#include <QDrag>
#include <QFileInfo>
#include <QGuiApplication>
#include <QPainter>
#include <QPixmap>
#include <QQuickItem>
#include <QQuickWindow>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

static const char kGnome[] = "x-special/gnome-copied-files";
static const char kKdeCut[] = "application/x-kde-cutselection";
static const char kPortal[] = "application/vnd.portal.filetransfer";
static const char kPortalService[] = "org.freedesktop.portal.Documents";

// ---- Angebot ---------------------------------------------------------------------------------

FileMime::FileMime(const QStringList &paths, bool move) : m_paths(paths) {
    QList<QUrl> urls;
    QByteArray gnome = move ? "cut" : "copy";
    bool plainFiles = true;
    for (const QString &p : paths) {
        urls << QUrl::fromLocalFile(p);
        gnome += '\n' + urls.last().toEncoded();
        plainFiles = plainFiles && QFileInfo(p).isFile();
    }
    setUrls(urls);
    setText(paths.join('\n')); // z. B. fürs Terminal
    setData(kGnome, gnome);
    if (move) setData(kKdeCut, "1");
    // Nur anbieten, was auch klappt: Das Portal muss laufen, und Ordner nimmt es nicht überall an
    QDBusConnection bus = QDBusConnection::sessionBus();
    m_portal = plainFiles && !paths.isEmpty() && bus.isConnected() && bus.interface()->isServiceRegistered(kPortalService);
}

QStringList FileMime::formats() const {
    QStringList f = QMimeData::formats();
    if (m_portal) f << kPortal;
    return f;
}

bool FileMime::hasFormat(const QString &mime) const { return (m_portal && mime == kPortal) || QMimeData::hasFormat(mime); }

QVariant FileMime::retrieveData(const QString &mime, QMetaType type) const {
    if (mime != kPortal || !m_portal) return QMimeData::retrieveData(mime, type);
    if (!m_key.isEmpty()) return m_key;
    qDBusRegisterMetaType<QList<QDBusUnixFileDescriptor>>();
    QDBusConnection bus = QDBusConnection::sessionBus();
    auto call = [&](const char *method, const QVariantList &args) {
        QDBusMessage m = QDBusMessage::createMethodCall(kPortalService, "/org/freedesktop/portal/documents",
                                                        "org.freedesktop.portal.FileTransfer", method);
        m.setArguments(args);
        return bus.call(m, QDBus::Block, 3000);
    };
    // autostop aus: Aus der Zwischenablage darf mehrmals eingefügt werden. Die Freigabe endet mit
    // dem Dateimanager.
    const QDBusMessage started = call("StartTransfer", {QVariantMap{{"writable", false}, {"autostop", false}}});
    if (started.type() != QDBusMessage::ReplyMessage || started.arguments().isEmpty()) return {};
    const QString key = started.arguments().first().toString();
    for (int i = 0; i < m_paths.size(); i += 16) { // höchstens 16 Dateien je Aufruf
        QList<QDBusUnixFileDescriptor> fds;
        for (const QString &p : m_paths.mid(i, 16)) {
            const int fd = ::open(QFile::encodeName(p).constData(), O_PATH | O_CLOEXEC);
            if (fd < 0) return {};
            fds << QDBusUnixFileDescriptor(fd); // dupliziert
            ::close(fd);
        }
        if (call("AddFiles", {key, QVariant::fromValue(fds), QVariantMap()}).type() != QDBusMessage::ReplyMessage) return {};
    }
    m_key = key.toUtf8();
    return m_key;
}

// ---- Zwischenablage --------------------------------------------------------------------------

void Transfer::copy(const QStringList &paths, bool move) {
    if (!paths.isEmpty()) QGuiApplication::clipboard()->setMimeData(new FileMime(paths, move));
}

QStringList Transfer::localPaths(const QList<QUrl> &urls) {
    QStringList out;
    for (const QUrl &u : urls)
        if (u.isLocalFile()) {
            QString p = u.toLocalFile();
            while (p.size() > 1 && p.endsWith('/')) p.chop(1); // Ordner kommen teils mit Schrägstrich
            out << p;
        }
    return out;
}

QVariantMap Transfer::parse(const QMimeData *m) {
    if (!m) return {{"paths", QStringList()}, {"move", false}};
    // Jede Art zu lesen fragt das andere Programm (Qt wartet dabei höchstens 1 s). Die GNOME-Art
    // sagt alles auf einmal, also zuerst; sonst könnte „ausgeschnitten“ auf halbem Weg verloren gehen.
    bool move = false;
    QList<QUrl> urls;
    if (m->hasFormat(kGnome)) {
        const QList<QByteArray> lines = m->data(kGnome).split('\n');
        move = lines.first().trimmed() == "cut";
        for (const QByteArray &l : lines.mid(1))
            if (!l.trimmed().isEmpty()) urls << QUrl::fromEncoded(l.trimmed());
    }
    if (urls.isEmpty()) {
        urls = m->urls();
        move = !urls.isEmpty() && m->hasFormat(kKdeCut) && m->data(kKdeCut).startsWith('1');
    }
    return {{"paths", localPaths(urls)}, {"move", move}};
}

QVariantMap Transfer::clipboard() const { return parse(QGuiApplication::clipboard()->mimeData()); }
void Transfer::clearClipboard() { QGuiApplication::clipboard()->clear(); }

// ---- Ziehen und Ablegen ----------------------------------------------------------------------

bool Transfer::moves(Qt::KeyboardModifiers mods, const QStringList &paths, const QString &dir) {
    const bool shift = mods & Qt::ShiftModifier, ctrl = mods & Qt::ControlModifier;
    if (shift != ctrl) return shift;
    struct stat to {}, from {};
    if (::stat(QFile::encodeName(dir).constData(), &to) != 0) return false;
    for (const QString &p : paths)
        if (::lstat(QFile::encodeName(p).constData(), &from) != 0 || from.st_dev != to.st_dev) return false;
    return !paths.isEmpty();
}

bool Transfer::dropMoves(const QStringList &paths, const QString &dir) const {
    return moves(QGuiApplication::queryKeyboardModifiers(), paths, dir);
}

QPixmap Transfer::dragPixmap(const QImage &icon, qreal size, int count) {
    const qreal dpr = icon.isNull() ? qGuiApp->devicePixelRatio() : qMax(1.0, icon.width() / size);
    QPixmap pm(QSizeF(size + 12, size + 12).toSize() * dpr);
    pm.setDevicePixelRatio(dpr);
    pm.fill(Qt::transparent);
    QPainter p(&pm);
    p.setRenderHints(QPainter::Antialiasing | QPainter::SmoothPixmapTransform);
    const QRectF at(0, 10, size, size);
    // Mehrere Dateien: ein zweites Symbol schaut dahinter hervor, die Anzahl steht in der Ecke
    if (count > 1) {
        p.setOpacity(0.5);
        p.drawImage(at.translated(6, -6), icon);
        p.setOpacity(1);
    }
    p.drawImage(at, icon);
    if (count > 1) {
        const QString n = count > 99 ? QStringLiteral("99+") : QString::number(count);
        QFont f = p.font();
        f.setPixelSize(11);
        f.setBold(true);
        p.setFont(f);
        const qreal w = qMax(18.0, p.fontMetrics().horizontalAdvance(n) + 10.0);
        const QRectF badge(size + 12 - w, 0, w, 18);
        p.setPen(Qt::NoPen);
        p.setBrush(QColor("#5EE8D2"));
        p.drawRoundedRect(badge, 9, 9);
        p.setPen(QColor("#0B1418"));
        p.drawText(badge, Qt::AlignCenter, n);
    }
    return pm;
}

void Transfer::startDrag(const QStringList &paths, const QString &icon, qreal iconSize) {
    auto *win = qobject_cast<QQuickWindow *>(QGuiApplication::focusWindow());
    if (!win || paths.isEmpty()) return;
    const QPixmap pm = dragPixmap(QImage::fromData(QByteArray::fromBase64(icon.section(',', 1).toLatin1())), iconSize, int(paths.size()));
    // exec() läuft bis zum Ablegen; deshalb erst nach dem Mausereignis, aus dem dieser Aufruf kommt
    QMetaObject::invokeMethod(this, [this, win, paths, pm, iconSize] {
        // Das Loslassen sieht das Fenster nicht mehr: Die Kachel darf nicht gedrückt bleiben
        if (QQuickItem *g = win->mouseGrabberItem()) g->ungrabMouse();
        auto *drag = new QDrag(this); // räumt sich nach dem Ablegen selbst weg
        drag->setMimeData(new FileMime(paths, false));
        drag->setPixmap(pm);
        drag->setHotSpot(QPoint(int(iconSize / 2), int(iconSize / 2) + 10));
        // Das Ergebnis ist egal: Wer verschiebt, bewegt die Datei selbst, gelöscht wird hier nie
        drag->exec(Qt::CopyAction | Qt::MoveAction, Qt::CopyAction);
    }, Qt::QueuedConnection);
}

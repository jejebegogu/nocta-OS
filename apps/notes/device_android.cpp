// Android: Stift, Ränder und Dateien aus PenumbraActivity.java
#include "device.h"
#include "sidebutton.h"
#include <QCoreApplication>
#include <QGuiApplication>
#include <QJniObject>
#include <QMimeDatabase>
#include <QPointingDevice>
#include <QTimer>
#include <QWindow>
#include <qpa/qwindowsysteminterface.h>

namespace {
enum Phase { Hover, Down, Move, Up, Leave, Cancel }; // wie in PenumbraActivity.java
constexpr int kAwayMs = 140; // Android meldet den Stift bei jedem Aufsetzen und Abheben kurz ab

const QPointingDevice *tool(bool rubber) {
    const auto make = [](QPointingDevice::PointerType type, const char *name) {
        auto *d = new QPointingDevice(QString::fromLatin1(name), 0x5e0 + int(type), QInputDevice::DeviceType::Stylus, type,
            QInputDevice::Capability::Position | QInputDevice::Capability::Pressure | QInputDevice::Capability::Hover, 1, 2, {}, QPointingDeviceUniqueId::fromNumericId(1), qApp);
        QWindowSystemInterface::registerInputDevice(d);
        return d;
    };
    static const QPointingDevice *pen = make(QPointingDevice::PointerType::Pen, "S Pen"), *eraser = make(QPointingDevice::PointerType::Eraser, "S Pen Radierer");
    return rubber ? eraser : pen;
}

class Stylus : public QObject {
public:
    Stylus() : QObject(qApp) {
        m_away.setSingleShot(true);
        m_away.setInterval(kAwayMs);
        connect(&m_away, &QTimer::timeout, this, [this] { leave(); });
    }
    void sample(qint64 ms, Phase phase, bool rubber, bool button, QPointF p, double pressure) {
        QWindow *w = QGuiApplication::topLevelWindows().value(0);
        if (!w || !w->handle()) return;
        if (phase == Leave) { m_away.start(); return; }
        m_away.stop();
        const bool contact = phase == Down || phase == Move;
        const bool tap = m_button.update(button, contact, ms);
        const bool eraser = rubber || button;
        if (!m_near) {
            m_near = true;
            QWindowSystemInterface::handleTabletEnterLeaveProximityEvent(w, ulong(ms), tool(eraser), true);
        }
        send(w, ms, eraser, p, contact ? Qt::LeftButton : Qt::NoButton, contact ? pressure : 0);
        if (tap && !contact) { // kurz angetippt: wie die obere Taste am Laptop
            send(w, ms, rubber, p, Qt::RightButton, 0);
            send(w, ms, rubber, p, Qt::NoButton, 0);
        }
        if (phase == Cancel) leave();
    }

private:
    void send(QWindow *w, qint64 ms, bool eraser, QPointF p, Qt::MouseButtons b, double pressure) {
        const QPointF global = p + QPointF(w->handle()->geometry().topLeft());
        QWindowSystemInterface::handleTabletEvent(w, ulong(ms), tool(eraser), p, global, b, pressure, 0, 0, 0, 0, 0);
    }
    void leave() {
        if (!m_near) return;
        m_near = false;
        m_button = {};
        QWindow *w = QGuiApplication::topLevelWindows().value(0);
        QWindowSystemInterface::handleTabletEnterLeaveProximityEvent(w, 0, tool(false), false);
    }
    QTimer m_away;
    SideButton m_button;
    bool m_near = false;
};
Stylus *s_stylus = nullptr;

QJniObject activity() { return QJniObject(QNativeInterface::QAndroidApplication::context()); }
QString text(jstring s) { return s ? QJniObject(s).toString() : QString(); }
} // namespace

void Device::start() {
    s_stylus = new Stylus;
    activity().callMethod<void>("start");
}
void Device::open(const QString &tag, const QStringList &globs) {
    QStringList mimes;
    for (const QString &g : globs) {
        const QString m = QMimeDatabase().mimeTypeForFile("x" + g.mid(1), QMimeDatabase::MatchExtension).name();
        if (!mimes.contains(m)) mimes << m;
    }
    activity().callMethod<void>("open", "(Ljava/lang/String;Ljava/lang/String;)V", QJniObject::fromString(tag).object<jstring>(), QJniObject::fromString(mimes.join(' ')).object<jstring>());
}
void Device::save(const QStringList &files, const QString &mime) {
    activity().callMethod<void>("save", "(Ljava/lang/String;Ljava/lang/String;)V", QJniObject::fromString(files.join('\n')).object<jstring>(), QJniObject::fromString(mime).object<jstring>());
}
void Device::toBack() { activity().callMethod<void>("toBack"); }
void Device::hidePointer(bool on) { activity().callMethod<void>("hidePointer", "(Z)V", jboolean(on)); }

// Aufrufe aus Java kommen im Faden der Android-Oberfläche an
extern "C" {
JNIEXPORT void JNICALL Java_os_nocta_penumbra_PenumbraActivity_pen(JNIEnv *, jclass, jlong ms, jint phase, jboolean rubber, jboolean button, jfloat x, jfloat y, jfloat pressure) {
    QMetaObject::invokeMethod(s_stylus, [=] { s_stylus->sample(ms, Phase(phase), rubber, button, {x, y}, qBound(0.0, double(pressure), 1.0)); }, Qt::QueuedConnection);
}
JNIEXPORT void JNICALL Java_os_nocta_penumbra_PenumbraActivity_insets(JNIEnv *, jclass, jint l, jint t, jint r, jint b, jint k) {
    QMetaObject::invokeMethod(qApp, [=] { const double d = qApp->devicePixelRatio(); Device::instance()->setMargins(l / d, t / d, r / d, b / d, k / d); }, Qt::QueuedConnection);
}
JNIEXPORT void JNICALL Java_os_nocta_penumbra_PenumbraActivity_picked(JNIEnv *, jclass, jstring tag, jstring path) {
    QMetaObject::invokeMethod(qApp, [t = text(tag), p = text(path)] { emit Device::instance()->picked(t, p); }, Qt::QueuedConnection);
}
JNIEXPORT void JNICALL Java_os_nocta_penumbra_PenumbraActivity_saved(JNIEnv *, jclass, jboolean ok, jstring name) {
    QMetaObject::invokeMethod(qApp, [ok, n = text(name)] { emit Device::instance()->saved(ok, n); }, Qt::QueuedConnection);
}
}

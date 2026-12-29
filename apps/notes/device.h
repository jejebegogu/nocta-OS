// Das Gerät unter der App. Am Laptop leer; unter Android kommen von hier Ränder, Tastatur, Dateiauswahl
// und der Stift (device_android.cpp). QML sieht es als `device`.
#pragma once
#include <QObject>
#include <QStringList>

class Device : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool android READ android CONSTANT)
    // Was Statusleiste, Kamera, Gestenleiste und Tastatur verdecken
    Q_PROPERTY(double left MEMBER m_left NOTIFY changed)
    Q_PROPERTY(double top MEMBER m_top NOTIFY changed)
    Q_PROPERTY(double right MEMBER m_right NOTIFY changed)
    Q_PROPERTY(double bottom MEMBER m_bottom NOTIFY changed)
    Q_PROPERTY(double keyboard MEMBER m_keyboard NOTIFY changed)
public:
    static Device *instance() { static Device d; return &d; }
    static constexpr bool android() {
#ifdef Q_OS_ANDROID
        return true;
#else
        return false;
#endif
    }
    void setMargins(double l, double t, double r, double b, double keyboard) {
        m_left = l; m_top = t; m_right = r; m_bottom = b; m_keyboard = keyboard;
        emit changed();
    }
#ifdef Q_OS_ANDROID
    void start();                                                    // nach dem Laden der Oberfläche
    void open(const QString &tag, const QStringList &globs);         // Antwort: picked
    void save(const QStringList &files, const QString &mime);        // Antwort: saved, bei Abbruch keine
    Q_INVOKABLE void toBack();
    void hidePointer(bool on);
#else
    Q_INVOKABLE void toBack() {}
    void hidePointer(bool) {}
#endif

signals:
    void changed();
    void picked(const QString &tag, const QString &path); // Pfad leer: ließ sich nicht lesen
    void saved(bool ok, const QString &name);

private:
    double m_left = 0, m_top = 0, m_right = 0, m_bottom = 0, m_keyboard = 0;
};

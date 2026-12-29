// Was wann zuletzt geöffnet wurde (D-225). Die Zugriffszeit des Dateisystems taugt dafür nicht: Linux
// schreibt sie höchstens einmal am Tag fort, und schon ein Vorschaubild ändert sie. Eigenes Protokoll
// in ~/.local/share/nocta/files-opened, dazu die Liste der GTK-Programme (recently-used.xbel).
#pragma once
#include <QHash>
#include <QObject>
#include <QString>

class Opened : public QObject {
    Q_OBJECT
public:
    static Opened *instance();
    static void note(const QString &path);
    static QHash<QString, qint64> all(); // Pfad → ms seit 1970
signals:
    void changed();
};

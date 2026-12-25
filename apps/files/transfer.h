// Dateien an andere Programme geben und von ihnen nehmen: Zwischenablage (Strg+C, Strg+X, Strg+V)
// und Ziehen und Ablegen. Gemeinsames Format ist text/uri-list, dazu die üblichen Zusätze der
// anderen Dateimanager (Ausschneiden) und das Dateiportal für Flatpak-Apps.
#pragma once
#include <QImage>
#include <QMimeData>
#include <QObject>
#include <QStringList>
#include <QUrl>
#include <QVariantMap>

// Dateien als QMimeData. Flatpak-Apps sehen die Pfade des Systems nicht; sie fragen nach
// application/vnd.portal.filetransfer, und erst dann wird die Freigabe beim Portal angelegt.
class FileMime : public QMimeData {
    Q_OBJECT
public:
    FileMime(const QStringList &paths, bool move);
    QStringList formats() const override;
    bool hasFormat(const QString &mime) const override;

protected:
    QVariant retrieveData(const QString &mime, QMetaType type) const override;

private:
    QStringList m_paths;
    bool m_portal;
    mutable QByteArray m_key;
};

class Transfer : public QObject {
    Q_OBJECT
public:
    using QObject::QObject;
    Q_INVOKABLE void copy(const QStringList &paths, bool move);
    // Dateien in der Zwischenablage, egal von welchem Programm: {paths, move}
    Q_INVOKABLE QVariantMap clipboard() const;
    Q_INVOKABLE void clearClipboard();
    // Ziehen beginnen; `icon` ist das Symbol der gegriffenen Datei (data:-URL des Canvas)
    Q_INVOKABLE void startDrag(const QStringList &paths, const QString &icon, qreal iconSize);
    // Beim Ablegen verschieben (true) oder kopieren? Umschalt bzw. Strg entscheidet, sonst:
    // auf demselben Laufwerk verschieben, auf ein anderes kopieren
    Q_INVOKABLE bool dropMoves(const QStringList &paths, const QString &dir) const;
    Q_INVOKABLE static QStringList localPaths(const QList<QUrl> &urls);

    static QVariantMap parse(const QMimeData *m);
    static bool moves(Qt::KeyboardModifiers mods, const QStringList &paths, const QString &dir);
    static QPixmap dragPixmap(const QImage &icon, qreal size, int count);
};

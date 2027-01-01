// Bilder nach Inhalt abgelegt (~/.local/share/nocta/battlemap/bilder/<sha1>.<Endung>) und das Packen in .battlemap-Dateien
#pragma once
#include "model.h"
#include <QQuickImageProvider>

namespace assets {
struct Info { QSize size; bool anim = false, opaque = false; };
QString dir();
QString path(const QString &id);
bool okId(const QString &id);
QString add(const QByteArray &data, const QString &ext); // Kennung oder leer, wenn es kein Bild ist
QString add(const QImage &img);
QString addFile(const QString &file);
Info info(const QString &id);
void clean(const QStringList &used); // alles andere löschen
// .battlemap: Zip mit battlemap.json und bilder/…; leer oder die Fehlermeldung
QString writeFile(const QString &file, const State &s);
QString readFile(const QString &file, State *s);
} // namespace assets

// image://token/<Kennung>?r: rund zuschneiden, g: grau (tot)
class TokenImages : public QQuickImageProvider {
public:
    TokenImages() : QQuickImageProvider(QQuickImageProvider::Image, QQmlImageProviderBase::ForceAsynchronousImageLoading) {}
    QImage requestImage(const QString &id, QSize *size, const QSize &want) override;
};

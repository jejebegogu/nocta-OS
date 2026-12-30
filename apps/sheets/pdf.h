#pragma once
#include <QString>
#include <QVariantMap>
// Bogen als PDF mit klickbaren Links; doc kommt aus Pdf.js. Gibt leer oder den Fehler zurück
QString writePdf(const QVariantMap &doc, const QString &path);

// Wofür das Passwort gebraucht wird, in verständlichen Worten. udisks2 und pkexec beschreiben sich nur
// auf Englisch und technisch („Authentication is required to mount … (/dev/nvme0n1p3)“).
#pragma once
#include "i18n.h"
#include <QMap>
#include <QRegularExpression>
#include <QString>

namespace nocta {

// Leer, wenn wir die Aktion nicht kennen: Dann gilt der Text von polkit
inline QString reason(const QString &action, const QMap<QString, QString> &details) {
    if (action == "org.freedesktop.policykit.exec") {
        // Pfad nie weglassen: Daran erkennt man, was da Rechte will
        const QString program = details.value("program");
        return program.isEmpty() ? QString() : QString(tr("Dieses Programm möchte mit Administratorrechten laufen: %1")).arg(program);
    }
    if (!action.startsWith("org.freedesktop.udisks2.")) return {};
    const QString what = action.section('.', 3);
    QString drive = details.value("id.label");
    if (drive.isEmpty()) drive = details.value("drive").remove(QRegularExpression("\\s*\\(/dev/[^)]*\\)$")).trimmed();
    if (drive.isEmpty()) drive = details.value("device");
    if (drive.isEmpty()) return {};
    if (what.startsWith("filesystem-mount")) return QString(tr("Um das Laufwerk „%1“ zu öffnen, wird ein Passwort gebraucht.")).arg(drive);
    if (what.startsWith("filesystem-unmount") || what.startsWith("eject-media") || what.startsWith("power-off-drive"))
        return QString(tr("Um das Laufwerk „%1“ auszuwerfen, wird ein Passwort gebraucht.")).arg(drive);
    if (what.startsWith("encrypted-unlock")) return QString(tr("Um das verschlüsselte Laufwerk „%1“ zu entsperren, wird ein Passwort gebraucht.")).arg(drive);
    return {};
}

} // namespace nocta

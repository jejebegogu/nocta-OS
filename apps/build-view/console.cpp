#include "console.h"
#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>

QVariant Console::data(const QModelIndex &i, int role) const {
    return i.isValid() && i.row() < m_lines.size() && role == Qt::DisplayRole ? QVariant(m_lines[i.row()]) : QVariant();
}

void Console::poll() {
    QFile f(m_path);
    if (f.open(QIODevice::ReadOnly)) {
        const qint64 size = f.size();
        if (m_pos > size) { // VM neu gestartet, die Datei fängt von vorn an
            m_pos = 0;
            m_rest.clear();
            if (!m_job.isEmpty()) { m_job.clear(); emit jobChanged(); }
            clearImage();
        }
        if (m_pos < 0) m_pos = qMax<qint64>(0, size - Tail);
        f.seek(m_pos);
        const QByteArray data = f.read(4 << 20);
        m_pos += data.size();
        m_rest += data;
        qsizetype from = 0;
        for (qsizetype nl; (nl = m_rest.indexOf('\n', from)) >= 0; from = nl + 1) take(m_rest.mid(from, nl - from));
        m_rest.remove(0, from);
        if (m_rest.size() > (1 << 20)) m_rest.clear(); // so lang ist keine Meldung
    }
    if (!m_image.isNull() && m_age.elapsed() > FrameAge) clearImage();
}

// Der Kernel der VM schreibt auf dieselbe Konsole. Was er zerreißt, fällt weg.
void Console::take(const QByteArray &line) {
    static const QByteArray job = "NOCTA-LAUF: ", out = "NOCTA-AUSGABE: ", pic = "NOCTA-BILD: ";
    if (const auto i = line.indexOf(job); i >= 0) {
        const QJsonObject o = QJsonDocument::fromJson(line.mid(i + job.size()).trimmed()).object();
        if (!o.contains("titel") || !o.contains("schritt")) return;
        const QVariantMap next = o.toVariantMap();
        if (next == m_job) return;
        // Neuer Lauf oder Ende: das Test-Nocta gibt es nicht mehr
        if (next["start"] != m_job["start"] || !next["ende"].isNull()) clearImage();
        m_job = next;
        emit jobChanged();
    } else if (const auto i = line.indexOf(out); i >= 0) {
        QStringList l;
        for (const auto &v : QJsonDocument::fromJson(line.mid(i + out.size()).trimmed()).array()) l << v.toString().left(400);
        append(l);
    } else if (const auto i = line.indexOf(pic); i >= 0) {
        const auto raw = QByteArray::fromBase64Encoding(line.mid(i + pic.size()).trimmed(), QByteArray::AbortOnBase64DecodingErrors);
        QImage img;
        if (!raw || !img.loadFromData(*raw, "JPEG") || img.width() > 2000 || img.height() > 2000) return;
        m_image = img;
        ++m_frame;
        m_age.start();
        emit frameChanged();
    }
}

void Console::append(const QStringList &lines) {
    if (lines.isEmpty()) return;
    beginInsertRows({}, int(m_lines.size()), int(m_lines.size() + lines.size()) - 1);
    m_lines += lines;
    endInsertRows();
    if (const int over = int(m_lines.size()) - MaxLines; over > 200) {
        beginRemoveRows({}, 0, over - 1);
        m_lines.remove(0, over);
        endRemoveRows();
    }
}

void Console::clearImage() {
    if (m_image.isNull()) return;
    m_image = {};
    emit frameChanged();
}

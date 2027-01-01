#include "xcf.h"
#include "i18n.h"
#include <QFile>
#include <QHash>
#include <QRegularExpression>
#include <QtEndian>
#include <cmath>
#include <numeric>

namespace {
struct Bad {};
struct In {
    const uchar *d;
    qint64 n, at = 0;
    bool wide = false;
    void need(qint64 k) const { if (k < 0 || at < 0 || at > n - k) throw Bad(); }
    quint32 u32() { need(4); const auto v = qFromBigEndian<quint32>(d + at); at += 4; return v; }
    qint64 ptr() { if (!wide) return u32(); need(8); const auto v = qFromBigEndian<qint64>(d + at); at += 8; if (v < 0) throw Bad(); return v; }
    float f32() { const quint32 v = u32(); float f; memcpy(&f, &v, 4); return f; }
    QByteArray bytes(qint64 k) { need(k); QByteArray b(reinterpret_cast<const char *>(d + at), k); at += k; return b; }
    QString str() { const quint32 k = u32(); return k ? QString::fromUtf8(bytes(k).chopped(1)) : QString(); }
};

enum class Kind { U8, U16, U32, Half, Float, Double };
struct Depth { Kind kind = Kind::U8; bool linear = false; int bytes = 1; };
Depth depth(quint32 v, quint32 p) {
    if (v < 4) return {};
    if (v == 4) { // alte Nummern aus der Entwicklung von 2.9
        static const Depth t[] = {{Kind::U8, false, 1}, {Kind::U16, false, 2}, {Kind::U32, true, 4}, {Kind::Half, true, 2}, {Kind::Float, true, 4}};
        return t[qMin(p, 4u)];
    }
    const bool lin = p % 100 < 50;
    const quint32 c = p / 100;
    if (v < 7) { // 100 u8, 200 u16, 300 u32, 400 half, 500 float
        static const Depth t[] = {{}, {Kind::U8, false, 1}, {Kind::U16, false, 2}, {Kind::U32, false, 4}, {Kind::Half, false, 2}, {Kind::Float, false, 4}};
        Depth d = t[qMin(c, 5u)]; d.linear = lin; return d;
    }
    switch (c) {
    case 1: return {Kind::U8, lin, 1};
    case 2: return {Kind::U16, lin, 2};
    case 3: return {Kind::U32, lin, 4};
    case 5: return {Kind::Half, lin, 2};
    case 6: return {Kind::Float, lin, 4};
    case 7: return {Kind::Double, lin, 8};
    default: throw Bad();
    }
}
double value(const uchar *p, Kind k) {
    switch (k) {
    case Kind::U8: return *p / 255.0;
    case Kind::U16: return qFromBigEndian<quint16>(p) / 65535.0;
    case Kind::U32: return qFromBigEndian<quint32>(p) / 4294967295.0;
    case Kind::Half: { const quint16 v = qFromBigEndian<quint16>(p); qfloat16 f; memcpy(&f, &v, 2); return double(float(f)); }
    case Kind::Float: { const quint32 v = qFromBigEndian<quint32>(p); float f; memcpy(&f, &v, 4); return f; }
    case Kind::Double: { const quint64 v = qFromBigEndian<quint64>(p); double f; memcpy(&f, &v, 8); return f; }
    }
    return 0;
}
uchar to8(double v, bool linear) {
    if (!(v > 0)) return 0;
    if (linear) v = v <= 0.0031308 ? v * 12.92 : 1.055 * std::pow(v, 1 / 2.4) - 0.055;
    return uchar(qMin(255.0, v * 255 + 0.5));
}

struct Head { quint32 version = 0, base = 0, compression = 0; Depth depth; QList<QRgb> colors; };

// Eine Kachel entpacken: pixelweise hintereinander, wie ohne Kompression
QByteArray tile(In in, qint64 at, int pixels, int bpp, quint32 compression) {
    const qint64 want = qint64(pixels) * bpp;
    in.at = at;
    if (compression == 0) return in.bytes(want);
    if (compression == 2) { // zlib; die Länge steht nirgends, qUncompress braucht nur die Zielgröße vorn
        in.need(1);
        QByteArray b(4, 0);
        qToBigEndian<quint32>(quint32(want), b.data());
        b.append(reinterpret_cast<const char *>(in.d + at), qMin<qint64>(in.n - at, want + want / 100 + 1024));
        QByteArray out = qUncompress(b);
        if (out.size() != want) throw Bad();
        return out;
    }
    if (compression != 1) throw Bad();
    QByteArray out(want, 0);
    for (int c = 0; c < bpp; ++c) { // RLE, jedes Byte des Pixels für sich
        char *o = out.data() + c;
        int left = pixels;
        while (left > 0) {
            in.need(1);
            const int op = in.d[in.at++];
            int count;
            bool same;
            if (op >= 128) {
                count = 256 - op; same = false;
                if (op == 128) { in.need(2); count = in.d[in.at] << 8 | in.d[in.at + 1]; in.at += 2; }
            } else {
                count = op + 1; same = true;
                if (op == 127) { in.need(2); count = in.d[in.at] << 8 | in.d[in.at + 1]; in.at += 2; }
            }
            if (count > left) throw Bad();
            in.need(same ? 1 : count);
            for (int i = 0; i < count; ++i, o += bpp) *o = char(in.d[in.at + (same ? 0 : i)]);
            in.at += same ? 1 : count;
            left -= count;
        }
    }
    return out;
}

// Ruft für jede Kachel f(x, y, b, h, Daten, Bytes je Pixel) auf
template <typename F> void tiles(In in, qint64 hierarchy, quint32 compression, F f) {
    in.at = hierarchy;
    const int w = in.u32(), h = in.u32(), bpp = in.u32();
    if (w < 1 || h < 1 || w > 262144 || h > 262144 || bpp < 1 || bpp > 32) throw Bad();
    in.at = in.ptr();
    if (int(in.u32()) != w || int(in.u32()) != h) throw Bad();
    for (int y = 0; y < h; y += 64)
        for (int x = 0; x < w; x += 64) {
            const qint64 at = in.ptr();
            if (!at) return;
            const int tw = qMin(64, w - x), th = qMin(64, h - y);
            f(x, y, tw, th, tile(in, at, tw * th, bpp, compression), bpp);
        }
}

struct Raw { XcfLayer l; QList<quint32> path; bool group = false; };

Raw layer(In in, qint64 at, const Head &head) {
    in.at = at;
    Raw r;
    const int w = in.u32(), h = in.u32();
    const quint32 type = in.u32();
    r.l.name = in.str();
    bool useMask = true;
    QPoint off;
    while (true) {
        const quint32 id = in.u32(), len = in.u32();
        const qint64 end = in.at + len;
        in.need(len);
        if (id == 0) break;
        if (id == 6 && len >= 4) r.l.opacity = in.u32() / 255.0;
        else if (id == 33 && len >= 4) r.l.opacity = qBound(0.0, double(in.f32()), 1.0);
        else if (id == 8 && len >= 4) r.l.visible = in.u32();
        else if (id == 11 && len >= 4) useMask = in.u32();
        else if (id == 15 && len >= 8) { off.setX(int(in.u32())); off.setY(int(in.u32())); }
        else if (id == 29) r.group = true;
        else if (id == 30) for (quint32 i = 0; i < len / 4; ++i) r.path << in.u32();
        in.at = end;
    }
    const qint64 pixels = in.ptr(), mask = in.ptr();
    if (r.group || w < 1 || h < 1) return r;
    const int kind = type / 2; // 0 RGB, 1 Grau, 2 Palette
    const bool alpha = type % 2;
    const Depth dp = head.depth;
    const int channels = (kind == 0 ? 3 : 1) + alpha;
    if (type > 5) throw Bad();
    // Nur Kacheln behalten, in denen etwas ist: Bei 60 Ebenen in voller Leinwandgröße reicht sonst der Speicher nicht
    QHash<QPair<int, int>, QImage> kept;
    tiles(in, pixels, head.compression, [&](int x, int y, int tw, int th, const QByteArray &data, int bpp) {
        const int b = kind == 2 ? 1 : dp.bytes;
        if (bpp != channels * b) throw Bad();
        QImage t(tw, th, QImage::Format_ARGB32);
        const uchar *p = reinterpret_cast<const uchar *>(data.constData());
        int seen = 0;
        for (int j = 0; j < th; ++j) {
            auto *o = reinterpret_cast<QRgb *>(t.scanLine(j));
            for (int i = 0; i < tw; ++i, p += bpp) {
                const int a = !alpha ? 255 : b == 1 ? p[(channels - 1) * b] : to8(value(p + (channels - 1) * b, dp.kind), false);
                seen |= a;
                if (!a) { o[i] = 0; continue; }
                if (kind == 2) { o[i] = (head.colors.value(p[0], 0xff000000) & 0xffffff) | uint(a) << 24; continue; }
                uchar c[3];
                for (int k = 0; k < (kind == 0 ? 3 : 1); ++k) c[k] = b == 1 && !dp.linear ? p[k] : to8(value(p + k * b, dp.kind), dp.linear);
                o[i] = kind == 0 ? qRgba(c[0], c[1], c[2], a) : qRgba(c[0], c[0], c[0], a);
            }
        }
        if (seen) kept.insert({x, y}, t);
    });
    if (mask && useMask) {
        In m = in;
        m.at = mask;
        m.u32(); m.u32(); m.str();
        while (true) { const quint32 id = m.u32(), len = m.u32(); m.need(len); m.at += len; if (!id) break; }
        tiles(in, m.ptr(), head.compression, [&](int x, int y, int tw, int th, const QByteArray &data, int bpp) {
            const auto it = kept.find({x, y});
            if (it == kept.end() || bpp != dp.bytes) return;
            const uchar *p = reinterpret_cast<const uchar *>(data.constData());
            for (int j = 0; j < th; ++j) {
                auto *o = reinterpret_cast<QRgb *>(it->scanLine(j));
                for (int i = 0; i < tw; ++i, p += bpp) { const int a = qAlpha(o[i]) * to8(value(p, dp.kind), false) / 255; o[i] = (o[i] & 0xffffff) | uint(a) << 24; }
            }
        });
    }
    QRect box;
    for (auto it = kept.cbegin(); it != kept.cend(); ++it)
        for (int j = 0; j < it->height(); ++j) {
            const auto *o = reinterpret_cast<const QRgb *>(it->constScanLine(j));
            int a = 0, b = it->width() - 1;
            while (a <= b && !qAlpha(o[a])) ++a;
            while (b > a && !qAlpha(o[b])) --b;
            if (a <= b) box |= QRect(QPoint(it.key().first + a, it.key().second + j), QPoint(it.key().first + b, it.key().second + j));
        }
    if (box.isEmpty()) return r;
    if (qint64(box.width()) * box.height() > 400000000) throw Bad();
    r.l.image = QImage(box.size(), QImage::Format_ARGB32);
    r.l.image.fill(0);
    for (auto it = kept.cbegin(); it != kept.cend(); ++it) {
        const QRect t(QPoint(it.key().first, it.key().second), it->size()), c = t & box;
        for (int y = c.top(); y <= c.bottom(); ++y)
            memcpy(r.l.image.scanLine(y - box.top()) + 4 * (c.left() - box.left()), it->constScanLine(y - t.top()) + 4 * (c.left() - t.left()), 4 * size_t(c.width()));
    }
    r.l.at = off + box.topLeft();
    return r;
}
} // namespace

Xcf readXcf(const QString &file) {
    Xcf x;
    QFile f(file);
    if (!f.open(QIODevice::ReadOnly)) { x.error = f.errorString(); return x; }
    const uchar *map = f.map(0, f.size());
    if (!map || f.size() < 30 || memcmp(map, "gimp xcf ", 9)) { x.error = nocta::tr("Das ist keine GIMP-Datei."); return x; }
    try {
        In in{map, f.size(), 9};
        Head head;
        const QByteArray v = in.bytes(5);
        head.version = v.startsWith("file") ? 0 : v.mid(1, 3).toUInt();
        in.wide = head.version >= 11;
        const int width = int(in.u32()), height = int(in.u32()); // nacheinander: in einem Aufruf wäre die Reihenfolge offen
        x.size = {width, height};
        head.base = in.u32();
        if (head.version >= 4) head.depth = depth(head.version, in.u32());
        if (x.size.width() < 1 || x.size.height() < 1 || x.size.width() > 262144 || x.size.height() > 262144) throw Bad();
        while (true) {
            const quint32 id = in.u32(), len = in.u32();
            qint64 end = in.at + len;
            if (id == 0) break;
            if (id == 1) { const quint32 n = in.u32(); if (n > 256) throw Bad(); end = in.at + 3 * n; for (quint32 i = 0; i < n; ++i) { const QByteArray c = in.bytes(3); head.colors << qRgb(uchar(c[0]), uchar(c[1]), uchar(c[2])); } }
            else if (id == 17) head.compression = uchar(in.bytes(1)[0]);
            else if (id == 21)
                while (in.at < end) {
                    const QString name = in.str();
                    in.u32();
                    const QString text = QString::fromUtf8(in.bytes(in.u32()));
                    if (name != "gimp-image-grid") continue;
                    const auto num = [&](const char *k) { const auto m = QRegularExpression(QString("\\(%1 (-?[0-9.]+)").arg(k)).match(text); return m.hasMatch() ? m.captured(1).toDouble() : 0.0; };
                    x.grid = num("xspacing");
                    x.gridAt = {num("xoffset"), num("yoffset")};
                }
            in.need(0);
            in.at = end;
        }
        QList<qint64> at;
        for (qint64 p; (p = in.ptr());) { at << p; if (at.size() > 5000) throw Bad(); }
        QList<Raw> raw;
        for (const qint64 p : at) raw << layer(in, p, head);
        // Gruppen: Pfad [2, 0] liegt in der dritten obersten Ebene; ausgeblendete Gruppen verstecken alles darin
        QHash<QString, int> groups;
        int top = -1;
        const auto key = [](const QList<quint32> &p, int n) { QString s; for (int i = 0; i < n; ++i) s += QString::number(p[i]) + "/"; return s; };
        for (int i = 0; i < raw.size(); ++i) {
            QList<quint32> p = raw[i].path;
            if (p.size() < 2) p = {quint32(++top)};
            raw[i].path = p;
            if (raw[i].group) groups[key(p, p.size())] = i;
        }
        for (Raw &r : raw) {
            if (r.group || r.l.image.isNull()) continue;
            for (int n = r.path.size() - 1; n >= 1; --n)
                if (const auto it = groups.constFind(key(r.path, n)); it != groups.constEnd()) {
                    const XcfLayer &g = raw[*it].l;
                    if (r.l.group.isEmpty()) r.l.group = g.name;
                    r.l.visible = r.l.visible && g.visible;
                    r.l.opacity *= g.opacity;
                }
            x.layers << r.l;
        }
        if (x.layers.isEmpty()) x.error = nocta::tr("In dieser GIMP-Datei ist keine Ebene mit Inhalt.");
    } catch (const Bad &) {
        x.error = nocta::tr("Diese GIMP-Datei ist beschädigt oder aus einer Fassung, die noch nicht gelesen werden kann.");
    }
    return x;
}

QList<QRect> islands(const QImage &img) {
    const int k = qMax(1, qMax(img.width(), img.height()) / 1200), w = (img.width() + k - 1) / k, h = (img.height() + k - 1) / k;
    std::vector<int> id(size_t(w) * h, -1);
    std::vector<int> up;
    const auto root = [&](int i) { while (up[i] != i) i = up[i] = up[up[i]]; return i; };
    for (int y = 0; y < h; ++y) {
        const auto *l = reinterpret_cast<const QRgb *>(img.constScanLine(y * k));
        for (int x = 0; x < w; ++x) {
            if (qAlpha(l[x * k]) < 40) continue;
            int me = -1;
            for (const auto &[dx, dy] : {std::pair{-1, 0}, {-1, -1}, {0, -1}, {1, -1}}) {
                if (x + dx < 0 || x + dx >= w || y + dy < 0) continue;
                const int o = id[size_t(y + dy) * w + x + dx];
                if (o < 0) continue;
                if (me < 0) me = root(o); else up[root(o)] = me = root(me);
            }
            if (me < 0) { me = int(up.size()); up.push_back(me); }
            id[size_t(y) * w + x] = me;
        }
    }
    QHash<int, QRect> box;
    for (int y = 0; y < h; ++y) for (int x = 0; x < w; ++x) if (const int i = id[size_t(y) * w + x]; i >= 0) box[root(i)] |= QRect(x * k, y * k, k, k);
    QList<QRect> all = box.values();
    std::sort(all.begin(), all.end(), [](const QRect &a, const QRect &b) { return qMax(a.width(), a.height()) > qMax(b.width(), b.height()); });
    QList<QRect> big;
    for (const QRect &r : all) {
        const int most = qMax(r.width(), r.height());
        if (big.isEmpty() || most * 4 >= qMax(big[0].width(), big[0].height())) { big << r; continue; }
        int best = 0; // Krümel, z. B. ein Stück Name: zum nächsten Teil
        for (int i = 1; i < big.size(); ++i) if ((big[i].center() - r.center()).manhattanLength() < (big[best].center() - r.center()).manhattanLength()) best = i;
        big[best] |= r;
    }
    for (QRect &r : big) r &= img.rect();
    std::sort(big.begin(), big.end(), [](const QRect &a, const QRect &b) { const int ra = a.center().y() / qMax(1, a.height()), rb = b.center().y() / qMax(1, a.height()); return ra != rb ? ra < rb : a.x() < b.x(); });
    return big;
}

QImage cut(const QImage &img, const QRect &r, const QList<QRect> &all) {
    QImage c = img.copy(r);
    for (const QRect &o : all) { // ragt ein Nachbar ins Rechteck, gehört sein eigener Bereich ihm
        const QRect x = o & r;
        if (o == r || x.isEmpty()) continue;
        for (int y = x.top(); y <= x.bottom(); ++y) {
            auto *l = reinterpret_cast<QRgb *>(c.scanLine(y - r.top()));
            for (int i = x.left(); i <= x.right(); ++i)
                if (QPoint(i, y) != r.center() && (QPoint(i, y) - o.center()).manhattanLength() < (QPoint(i, y) - r.center()).manhattanLength()) l[i - r.left()] = 0;
        }
    }
    return c;
}

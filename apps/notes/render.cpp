#include "render.h"
#include "dice.h"
#include "pdf.h"
#include "textbox.h"
#include <QCache>
#include <QFileInfo>
#include <QHash>
#include <QImageReader>
#include <QMutex>
#include <QRandomGenerator>
#include <QtMath>

namespace render {

namespace {

// ---- Anhänge ----

struct Pdf {
    explicit Pdf(const QString &file) : doc(file) {}
    QMutex lock; // ein Dokument nur in einem Thread zugleich benutzen
    PdfFile doc;
};

std::shared_ptr<Pdf> pdf(const QString &file) {
    static QMutex lock;
    static QHash<QString, std::shared_ptr<Pdf>> open;
    QMutexLocker l(&lock);
    auto &p = open[file];
    if (!p) {
        if (open.size() > 12) { const auto keep = p; open.clear(); }
        auto n = std::make_shared<Pdf>(file);
        open[file] = n;
        return n;
    }
    return p;
}

// Bild in halben Stufen, damit Verkleinern sauber bleibt
QImage picture(const QString &file, int needWidth) {
    static QMutex lock;
    static QCache<QString, QImage> cache(256 * 1024); // KB
    int level = 0;
    const auto key = [&](int lv) { return file + "@" + QString::number(lv); };
    QMutexLocker l(&lock);
    QImage *full = cache.object(key(0));
    if (!full) {
        QImageReader r(file);
        r.setAutoTransform(true);
        r.setAllocationLimit(1024);
        QImage img = r.read();
        if (img.isNull()) return {};
        img = img.convertToFormat(img.hasAlphaChannel() ? QImage::Format_ARGB32_Premultiplied : QImage::Format_RGB32);
        const QImage copy = img;
        cache.insert(key(0), new QImage(img), qMax(1, int(img.sizeInBytes() / 1024)));
        full = cache.object(key(0));
        if (!full) return copy;
    }
    QImage img = *full;
    while (img.width() / 2 >= needWidth && img.width() > 64) {
        level++;
        if (QImage *hit = cache.object(key(level))) { img = *hit; continue; }
        img = img.scaled(qMax(1, img.width() / 2), qMax(1, img.height() / 2), Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
        cache.insert(key(level), new QImage(img), qMax(1, int(img.sizeInBytes() / 1024)));
    }
    return img;
}

// Anhang so zeichnen, dass er box (mm, ungedreht) ausfüllt; crop 0…1 ist der sichtbare Teil
void asset(QPainter &p, const QString &file, int pdfPage, const QRectF &box, const QRectF &crop, const QRectF &visible, double scale) {
    const auto missing = [&] {
        p.fillRect(box, QColor(140, 150, 155, 60));
        p.setPen(QPen(QColor(140, 150, 155), 0.4));
        p.drawLine(box.topLeft(), box.bottomRight());
        p.drawLine(box.topRight(), box.bottomLeft());
    };
    if (pdfPage < 0) {
        const QImage img = picture(file, int(std::ceil(box.width() / crop.width() * scale)));
        if (img.isNull()) return missing();
        p.setRenderHint(QPainter::SmoothPixmapTransform);
        if (p.transform().type() > QTransform::TxScale) p.setRenderHint(QPainter::Antialiasing); // schräge Kanten glatt
        p.drawImage(box, img, QRectF(crop.x() * img.width(), crop.y() * img.height(), crop.width() * img.width(), crop.height() * img.height()));
        return;
    }
    const auto d = pdf(file);
    QMutexLocker l(&d->lock);
    if (!d->doc.has(pdfPage)) return missing();
    const QRectF part = box.intersected(visible);
    if (part.isEmpty()) return;
    // Nur den sichtbaren Ausschnitt rastern, auf ganze Pixel gelegt
    const double fullW = box.width() / crop.width(); // mm der ganzen PDF-Seite
    const double fullH = box.height() / crop.height();
    const double ox = (part.x() - box.x() + crop.x() * fullW) * scale, oy = (part.y() - box.y() + crop.y() * fullH) * scale;
    const int x = int(std::floor(ox)), y = int(std::floor(oy));
    const int w = int(std::ceil(ox + part.width() * scale)) - x, h = int(std::ceil(oy + part.height() * scale)) - y;
    const QImage img = d->doc.render(pdfPage, {fullW * scale, fullH * scale}, {x, y, w, h});
    if (img.isNull()) return missing();
    p.save();
    p.setClipRect(part, Qt::IntersectClip);
    p.setRenderHint(QPainter::SmoothPixmapTransform);
    p.drawImage(QRectF(part.x() + (x - ox) / scale, part.y() + (y - oy) / scale, w / scale, h / scale), img);
    p.restore();
}

// ---- Papier ----

// Papierstruktur wie Zeichenpapier: ein Höhenbild aus Faserfilz, von links oben schräg beleuchtet.
// 50 × 50 mm, kachelbar
QImage grain() {
    static const QImage img = [] {
        constexpr int n = 1024;
        QVector<float> h(n * n, 0.f);
        QRandomGenerator rnd(20261226);
        const auto at = [&](int x, int y) -> float & { return h[((y % n + n) % n) * n + (x % n + n) % n]; };
        // Unebenheiten von 0,15 bis 3 mm, je gröber, desto flacher ihre Hänge
        for (const auto &[cells, amp] : {std::pair{341, 0.6f}, {205, 0.9f}, {93, 0.9f}, {17, 1.0f}}) {
            QVector<float> g(cells * cells);
            for (float &x : g) x = float(rnd.generateDouble() * 2 - 1);
            const auto smooth = [](float t) { return t * t * (3 - 2 * t); };
            for (int y = 0; y < n; y++) {
                const float fy = float(y) * cells / n;
                const int y0 = int(fy), y1 = (y0 + 1) % cells;
                const float ty = smooth(fy - y0);
                for (int x = 0; x < n; x++) {
                    const float fx = float(x) * cells / n;
                    const int x0 = int(fx), x1 = (x0 + 1) % cells;
                    const float tx = smooth(fx - x0);
                    const float a = g[y0 * cells + x0], b = g[y0 * cells + x1], c = g[y1 * cells + x0], d = g[y1 * cells + x1];
                    h[y * n + x] += amp * ((a + (b - a) * tx) * (1 - ty) + (c + (d - c) * tx) * ty);
                }
            }
        }
        for (int i = 0; i < 9000; i++) { // Fasern liegen als flache Wülste obenauf
            double x = rnd.bounded(n), y = rnd.bounded(n), a = rnd.generateDouble() * 2 * M_PI;
            const double bend = (rnd.generateDouble() - 0.5) * 0.1;
            const float up = 0.1f + 0.3f * float(rnd.generateDouble());
            const int l = 15 + rnd.bounded(45);
            for (int k = 0; k < l; k++) {
                const float s = up * float(std::sin(M_PI * k / l));
                const int px = int(std::floor(x)), py = int(std::floor(y));
                at(px, py) += s;
                for (const auto &[dx, dy] : {std::pair{1, 0}, {-1, 0}, {0, 1}, {0, -1}}) at(px + dx, py + dy) += s * 0.5f;
                x += std::cos(a);
                y += std::sin(a);
                a += bend;
            }
        }
        QImage out(n, n, QImage::Format_ARGB32_Premultiplied);
        for (int y = 0; y < n; y++) {
            QRgb *line = reinterpret_cast<QRgb *>(out.scanLine(y));
            for (int x = 0; x < n; x++) { // Hang zum Licht hell, abgewandt dunkel, beides fast durchsichtig
                const float f = at(x + 1, y) - at(x - 1, y) + at(x, y + 1) - at(x, y - 1) + at(x + 1, y + 1) - at(x - 1, y - 1);
                const int al = qBound(0, int(std::abs(f) * 24), 80);
                line[x] = f < 0 ? qRgba(0, 0, 0, al * 7 / 10) : qRgba(al, al, al, al);
            }
        }
        return out;
    }();
    return img;
}

// Leinen: Fäden laufen abwechselnd über- und untereinander, jeder etwas anders dick und hell.
// 60 × 60 mm, kachelbar
QImage linen() {
    static const QImage img = [] {
        constexpr int n = 1024, threads = 100;
        constexpr double pitch = double(n) / threads;
        QRandomGenerator rnd(5);
        QVector<double> tone[2], slub[2], phase[2];
        for (int k = 0; k < 2; k++)
            for (int i = 0; i < threads; i++) {
                tone[k] << (rnd.generateDouble() - 0.5) * 0.9;
                slub[k] << rnd.generateDouble() * 0.5;
                phase[k] << rnd.generateDouble() * 2 * M_PI;
            }
        QImage out(n, n, QImage::Format_ARGB32_Premultiplied);
        for (int y = 0; y < n; y++) {
            QRgb *line = reinterpret_cast<QRgb *>(out.scanLine(y));
            for (int x = 0; x < n; x++) {
                const int i = int(x / pitch), j = int(y / pitch);
                const double fx = x / pitch - i - 0.5, fy = y / pitch - j - 0.5;
                const bool warp = (i + j) % 2 == 0; // senkrechter Faden liegt oben
                const double across = warp ? fx : fy, along = warp ? fy : fx;
                const int k = warp ? 0 : 1, id = qMin(threads - 1, warp ? i : j);
                const double way = 2 * M_PI * (warp ? y : x) / n;
                // Runder Faden, in der Mitte am höchsten, Licht von links oben
                double f = std::cos(M_PI * across * 0.92) * (0.6 + 0.4 * std::cos(M_PI * along)) - 0.62 - across * 0.55;
                f += tone[k][id] + slub[k][id] * std::sin(3 * way + phase[k][id]);
                f += (rnd.generateDouble() - 0.5) * 0.5;
                const int al = qBound(0, int(std::abs(f) * 52), 90);
                line[x] = f < 0 ? qRgba(0, 0, 0, al) : qRgba(al, al, al, al);
            }
        }
        return out;
    }();
    return img;
}

QColor lineColor(const PageStyle &s) {
    if (s.line) return QColor(s.line);
    if (s.kind == "legal") return QColor(118, 160, 205);
    if (s.kind == "college") return QColor(150, 186, 222);
    return s.dark() ? QColor(255, 255, 255, 52) : QColor(70, 105, 140, 92);
}

} // namespace

void paper(QPainter &p, const PageStyle &s, const QRectF &clip, double scale) {
    const QRectF pageRect = s.infinite ? clip : QRectF(QPointF(0, 0), s.size);
    const QRectF c = clip.intersected(pageRect);
    if (c.isEmpty()) return;
    p.fillRect(c, QColor(s.paper));
    if (s.texture && s.textureStrength > 0) {
        p.save();
        p.setOpacity(s.textureStrength * (s.dark() ? 0.9 : 1.0));
        p.setRenderHint(QPainter::SmoothPixmapTransform);
        QBrush b(s.fabric ? linen() : grain());
        const double mm = (s.fabric ? 60.0 : 50.0) / 1024;
        b.setTransform(QTransform::fromScale(mm, mm));
        p.fillRect(c, b);
        p.restore();
    }
    const double d = s.spacing;
    // Zu eng für diese Vergrößerung: Linien würden zu einer grauen Fläche
    if (d * scale < 2.2 && s.kind != "cornell" && s.kind != "vocab") return;
    QColor lc = lineColor(s);
    const double w = qMax(0.13, 0.7 / scale);
    const QPen thin(lc, w, Qt::SolidLine, Qt::FlatCap);
    const double L = pageRect.left(), R = pageRect.right();
    const double top = s.infinite ? -1e9 : 0, bottom = s.infinite ? 1e9 : s.size.height();
    p.save();
    p.setRenderHint(QPainter::Antialiasing);
    p.setClipRect(c, Qt::IntersectClip);
    p.setPen(thin);
    const auto rows = [&](double first, double step, double until, auto draw) {
        for (qint64 i = qMax<qint64>(s.infinite ? qint64(-1e9) : 0, qint64(std::floor((c.top() - first) / step))); ; i++) {
            const double y = first + double(i) * step;
            if (y > qMin(until, c.bottom() + step)) break;
            if (y >= top) draw(y, i);
        }
    };
    const auto cols = [&](double first, double step, double until, auto draw) {
        for (qint64 i = qMax<qint64>(s.infinite ? qint64(-1e9) : 0, qint64(std::floor((c.left() - first) / step))); ; i++) {
            const double x = first + double(i) * step;
            if (x > qMin(until, c.right() + step)) break;
            draw(x, i);
        }
    };
    const QColor red = s.dark() ? QColor(255, 140, 130, 130) : QColor(222, 96, 96, 170);
    const auto redLine = [&](double x) {
        p.setPen(QPen(red, qMax(0.2, 0.8 / scale)));
        p.drawLine(QPointF(x, c.top()), QPointF(x, c.bottom()));
        p.setPen(thin);
    };
    const double head = s.infinite ? 0 : qMax(18.0, 2 * d); // oben frei für die Überschrift
    if (s.kind == "lined" || s.kind == "college" || s.kind == "legal") {
        rows(s.infinite ? 0 : s.kind == "lined" ? head : 28, d, bottom - d * 0.6, [&](double y, qint64) { p.drawLine(QPointF(L, y), QPointF(R, y)); });
        if (!s.infinite && s.kind == "legal") { redLine(31); redLine(32.4); }
        if (!s.infinite && s.kind == "college") {
            redLine(32);
            for (double y : {0.1, 0.5, 0.9}) { // Lochung
                const QPointF hole(9, s.size.height() * y);
                p.setPen(Qt::NoPen);
                p.setBrush(s.dark() ? QColor(255, 255, 255, 26) : QColor(30, 43, 53, 46));
                p.drawEllipse(hole, 3.2, 3.2);
                p.setBrush(Qt::NoBrush);
                p.setPen(thin);
            }
        }
    } else if (s.kind == "grid") {
        p.setRenderHint(QPainter::Antialiasing, scale * w > 1.2 || d * scale > 6);
        rows(0, d, bottom, [&](double y, qint64) { p.drawLine(QPointF(L, y), QPointF(R, y)); });
        cols(0, d, R, [&](double x, qint64) { p.drawLine(QPointF(x, c.top()), QPointF(x, c.bottom())); });
    } else if (s.kind == "dots") {
        lc.setAlphaF(qMin(1.0, lc.alphaF() * 1.9));
        p.setPen(Qt::NoPen);
        p.setBrush(lc);
        const double r = qMax(0.26, 0.8 / scale);
        rows(s.infinite ? 0 : d, d, bottom - d / 2, [&](double y, qint64) {
            cols(s.infinite ? 0 : d, d, R - (s.infinite ? 0 : d / 2), [&](double x, qint64) { p.drawEllipse(QPointF(x, y), r, r); });
        });
    } else if (s.kind == "iso") { // gleichseitige Dreiecke
        const double step = d * std::sqrt(3.0) / 2, k = std::tan(M_PI / 6);
        cols(0, step, R, [&](double x, qint64) { p.drawLine(QPointF(x, c.top()), QPointF(x, c.bottom())); });
        const double w0 = c.left(), w1 = c.right();
        for (int sign : {1, -1}) {
            const double a = std::min(c.top() - sign * k * w0, c.top() - sign * k * w1), b = std::max(c.bottom() - sign * k * w0, c.bottom() - sign * k * w1);
            for (qint64 i = qint64(std::floor(a / d)); i * d <= b; i++)
                p.drawLine(QPointF(w0, i * d + sign * k * w0), QPointF(w1, i * d + sign * k * w1));
        }
    } else if (s.kind == "script") { // Schönschrift: Grundlinie, Mittellinie, gestrichelte Hilfslinien
        const double block = d * 4;
        QPen dash(lc, w);
        dash.setDashPattern({1.2 / w, 1.0 / w});
        rows(s.infinite ? 0 : head, block, bottom - block * 0.6, [&](double y, qint64) {
            p.drawLine(QPointF(L, y), QPointF(R, y));
            p.drawLine(QPointF(L, y + 2 * d), QPointF(R, y + 2 * d));
            p.setPen(dash);
            p.drawLine(QPointF(L, y + d), QPointF(R, y + d));
            p.drawLine(QPointF(L, y + 3 * d), QPointF(R, y + 3 * d));
            p.setPen(thin);
        });
    } else if (s.kind == "music") {
        const double gap = d / 4, block = d * 2.8, side = s.infinite ? 0 : 12;
        rows(s.infinite ? 0 : 22, block, bottom - d * 1.6, [&](double y, qint64) {
            for (int i = 0; i < 5; i++) p.drawLine(QPointF(L + side, y + i * gap), QPointF(R - side, y + i * gap));
        });
    } else if (s.kind == "cornell") {
        const double foot = bottom - 50, cue = 62, first = 26;
        rows(first + d, d, foot - 1, [&](double y, qint64) { p.drawLine(QPointF(cue, y), QPointF(R, y)); });
        p.setPen(QPen(red, qMax(0.25, 1.0 / scale)));
        p.drawLine(QPointF(L, first), QPointF(R, first));
        p.drawLine(QPointF(cue, first), QPointF(cue, foot));
        p.drawLine(QPointF(L, foot), QPointF(R, foot));
    } else if (s.kind == "vocab") { // zwei Spalten, jede Zeile eine Karte
        p.setPen(QPen(lc, qMax(0.18, 0.9 / scale)));
        const double mid = s.size.width() / 2;
        rows(20, d, bottom - 4, [&](double y, qint64) { p.drawLine(QPointF(L + 8, y), QPointF(R - 8, y)); });
        const int n = int((bottom - 4 - 20) / d);
        p.setPen(QPen(red, qMax(0.25, 1.0 / scale)));
        p.drawLine(QPointF(mid, 20), QPointF(mid, 20 + n * d));
    }
    if (s.margin && !s.infinite && s.kind != "legal" && s.kind != "college" && s.kind != "cornell" && s.kind != "vocab")
        redLine(s.size.width() > 150 ? 25 : 15);
    p.restore();
}

void element(QPainter &p, const Element &e, const PageStyle &style, const QString &dir, const QRectF &clip, double scale, bool forPdf) {
    if (e.kind == Element::Stroke) {
        QColor c = QColor::fromRgb(e.color);
        p.setPen(Qt::NoPen);
        p.setRenderHint(QPainter::Antialiasing);
        if (e.highlighter()) {
            // Auf hellem Papier wie echter Textmarker: Schrift darunter bleibt schwarz
            const bool multiply = !forPdf && !style.dark();
            c.setAlphaF(multiply ? 0.62 : 0.38);
            if (multiply) p.setCompositionMode(QPainter::CompositionMode_Multiply);
            p.fillPath(e.path(), c);
            p.setCompositionMode(QPainter::CompositionMode_SourceOver);
        } else {
            p.fillPath(e.path(), c);
        }
        return;
    }
    if (e.kind == Element::Text) return textbox::paint(p, e);
    p.save();
    p.translate(e.center);
    p.rotate(e.angle);
    const QRectF box(-e.size.width() / 2, -e.size.height() / 2, e.size.width(), e.size.height());
    QTransform inv;
    inv.rotate(-e.angle);
    inv.translate(-e.center.x(), -e.center.y());
    if (!e.dice.isEmpty()) dice::paint(p, e);
    else asset(p, dir + "/anhang/" + e.asset, e.pdfPage, box, e.crop, inv.mapRect(clip), scale);
    p.restore();
}

void page(QPainter &p, const PageSnap &s, const QRectF &clip, double scale, const QSet<const Element *> &skip, bool forPdf, const Element *wordless) {
    paper(p, s.style, clip, scale);
    if (!s.bg.isEmpty()) {
        const QRectF box(QPointF(0, 0), s.style.size);
        asset(p, s.dir + "/anhang/" + s.bg, s.bgPage, box, QRectF(0, 0, 1, 1), clip, scale);
    }
    const auto draw = [&](const Element &e) {
        if (!skip.isEmpty() && skip.contains(&e)) return;
        if (!e.bounds().adjusted(-1, -1, 1, 3).intersects(clip)) return;
        if (&e == wordless) textbox::paint(p, e, false);
        else element(p, e, s.style, s.dir, clip, scale, forPdf);
    };
    if (!forPdf) {
        for (const ElementPtr &e : s.items) draw(*e);
        return;
    }
    // PDF-Dateien können hier nicht „multiplizieren“: Textmarker liegt dort unter der Tinte,
    // aber weiter über den Bildern und Zetteln, auf denen er gemalt wurde
    for (int i = 0; i < s.items.size();) {
        if (s.items[i]->kind != Element::Stroke) { draw(*s.items[i++]); continue; }
        int end = i;
        while (end < s.items.size() && s.items[end]->kind == Element::Stroke) end++;
        for (const bool marker : {true, false})
            for (int k = i; k < end; k++) if (s.items[k]->highlighter() == marker) draw(*s.items[k]);
        i = end;
    }
}

bool overhangs(const Element &e, const PageStyle &style) {
    return e.kind != Element::Stroke && !style.infinite && !QRectF(QPointF(0, 0), style.size).adjusted(-0.2, -0.2, 0.2, 0.2).contains(e.bounds());
}

QRectF overhangRect(const Element &e) { return e.bounds().adjusted(-1, -1, 1, 3); }

void overhang(QPainter &p, const PageSnap &s, const QRectF &clip, double scale, const QSet<const Element *> &skip, bool forPdf, const Element *wordless, const Element *only) {
    p.save();
    QPainterPath outside;
    outside.addRect(clip);
    // Ein Bildpunkt Überlappung, sonst blitzt beim Zoomen eine Fuge auf. Auf ganzen Bildpunkten, sonst schimmert der Schatten durch
    const QPointF end(std::floor(s.style.size.width() * scale) - 1, std::floor(s.style.size.height() * scale) - 1);
    QPainterPath sheet;
    sheet.addRect(QRectF(QPointF(1, 1) / scale, end / scale));
    p.setClipPath(outside.subtracted(sheet), Qt::IntersectClip);
    QPainterPath under;
    for (const ElementPtr &ptr : s.items) {
        const Element &e = *ptr;
        if (!skip.isEmpty() && skip.contains(&e)) continue;
        const bool stroke = e.kind == Element::Stroke;
        if (!stroke && overhangs(e, s.style)) {
            QPainterPath shape;
            shape.addPolygon(e.corners());
            shape.closeSubpath();
            under = under.united(shape);
        }
        if ((only && only != &e) || !overhangRect(e).intersects(clip) || (stroke && under.isEmpty())) continue;
        p.save();
        if (stroke) p.setClipPath(under, Qt::IntersectClip);
        if (&e == wordless) textbox::paint(p, e, false);
        else element(p, e, s.style, s.dir, clip, scale, forPdf);
        p.restore();
    }
    p.restore();
}

void sheet(QPainter &p, const PageSnap &s, double scale, bool forPdf) {
    const QRectF r = contentRect(s), full = fullRect(s);
    if (full != r) p.fillRect(full, Qt::white);
    p.save();
    p.setClipRect(r, Qt::IntersectClip);
    page(p, s, r, scale, {}, forPdf);
    p.restore();
    if (full != r) overhang(p, s, full, scale, {}, forPdf);
}

QImage image(const PageSnap &s, const QRectF &rect, double scale) {
    QImage img(qMax(1, qRound(rect.width() * scale)), qMax(1, qRound(rect.height() * scale)), QImage::Format_RGB32);
    img.fill(QColor(s.style.paper));
    QPainter p(&img);
    p.scale(scale, scale);
    p.translate(-rect.topLeft());
    page(p, s, rect, scale);
    return img;
}

QRectF contentRect(const PageSnap &s) {
    if (!s.style.infinite) return {QPointF(0, 0), s.style.size};
    QRectF r;
    for (const ElementPtr &e : s.items) r = r.isNull() ? e->bounds() : r.united(e->bounds());
    return r.isNull() ? QRectF(0, 0, 210, 148) : r.adjusted(-12, -12, 12, 12);
}

QRectF fullRect(const PageSnap &s) {
    QRectF r = contentRect(s);
    for (const ElementPtr &e : s.items) if (overhangs(*e, s.style)) r = r.united(overhangRect(*e));
    constexpr double px = 25.4 / 200; // die Seite beginnt auf einem ganzen Bildpunkt
    r.setTopLeft(QPointF(std::floor(r.left() / px), std::floor(r.top() / px)) * px);
    return r;
}

QSizeF assetSize(const QString &dir, const QString &name, int pdfPage) {
    const QString file = dir + "/anhang/" + name;
    if (pdfPage < 0) {
        QImageReader r(file);
        r.setAutoTransform(true);
        QSize s = r.size();
        if (r.transformation() & QImageIOHandler::TransformationRotate90) s.transpose();
        return s;
    }
    const auto d = pdf(file);
    QMutexLocker l(&d->lock);
    return d->doc.size(pdfPage) * 25.4 / 72;
}

int pdfPages(const QString &file) {
    return PdfFile(file).pages();
}

} // namespace render

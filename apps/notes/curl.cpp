#include "curl.h"
#include <QSGFlatColorMaterial>
#include <QSGGeometryNode>
#include <QSGTextureMaterial>
#include <QSGVertexColorMaterial>
#include <algorithm>
#include <cmath>
#include <vector>

namespace curl {

namespace {
constexpr int kX = 56, kY = 24;
struct V { float x, y, u, v; double a; double d; }; // a = Winkel auf der Rolle

QSGGeometryNode *mesh(QSGGeometry *g, QSGMaterial *m) {
    auto *n = new QSGGeometryNode;
    g->setDrawingMode(QSGGeometry::DrawTriangles);
    n->setGeometry(g);
    n->setMaterial(m);
    n->setFlags(QSGNode::OwnsGeometry | QSGNode::OwnsMaterial | QSGNode::OwnedByParent);
    return n;
}
void put(QSGGeometry::ColoredPoint2D &p, float x, float y, double alpha, int white = 0) {
    const auto a = uchar(std::clamp(alpha, 0.0, 1.0) * 255);
    const auto c = uchar(white * a / 255);
    p.set(x, y, c, c, c, a);
}
} // namespace

QSGNode *node(const Look &look, QSGTexture *front, QSGTexture *back) {
    auto *root = new QSGNode;
    const QRectF r = look.rect;
    const double W = r.width(), H = r.height(), t = std::clamp(look.progress, 0.0, 1.0);
    const double R = W * (0.10 + 0.05 * std::sin(M_PI * t));
    // Faltlinie: anfangs schräg (Ecke zuerst), zum Ende hin senkrecht am Bund
    const double tilt = (look.grip - 0.5) * 0.9 * std::pow(1 - t, 1.2);
    const double nx = std::cos(tilt), ny = std::sin(tilt);
    // Abstand entlang n; bei t=0 liegt die ganze Seite davor, bei t=1 alles dahinter
    const auto along = [&](double x, double y) { return x * nx + (y - H / 2) * ny; };
    const double far = std::max(along(W, 0), along(W, H)), near = std::min(along(0, 0), along(0, H)) - M_PI * R * 0.5;
    const double e = t * t * (3 - 2 * t) * 0.35 + t * 0.65;
    const double fold = far + (near - far) * e;
    std::vector<V> pts((kX + 1) * (kY + 1));
    for (int j = 0; j <= kY; j++)
        for (int i = 0; i <= kX; i++) {
            const double x = W * i / kX, y = H * j / kY, d = along(x, y) - fold;
            double a = 0, moved = d;
            if (d > 0) {
                a = std::min(d / R, M_PI);
                moved = d < M_PI * R ? R * std::sin(a) : -(d - M_PI * R);
            }
            // Was angehoben ist, kommt dem Auge etwas näher
            const double lift = d > 0 ? (1 - std::cos(a)) * 0.012 : 0;
            double px = x + nx * (moved - d), py = y + ny * (moved - d);
            px += (px - W / 2) * lift;
            py += (py - H / 2) * lift;
            pts[size_t(j * (kX + 1) + i)] = {float(r.x() + px), float(r.y() + py), float(i) / kX, float(j) / kY, a, d};
        }
    struct Cell { int i, j; double d; bool back; };
    std::vector<Cell> cells;
    for (int j = 0; j < kY; j++)
        for (int i = 0; i < kX; i++) {
            const V &p = pts[size_t(j * (kX + 1) + i)], &q = pts[size_t((j + 1) * (kX + 1) + i + 1)];
            cells.push_back({i, j, (p.d + q.d) / 2, (p.a + q.a) / 2 > M_PI / 2});
        }
    // Weiter hinten auf der Rolle liegt weiter oben
    std::stable_sort(cells.begin(), cells.end(), [](const Cell &a, const Cell &b) { return a.d < b.d; });
    const auto flip = std::count_if(cells.begin(), cells.end(), [](const Cell &c) { return c.back; });

    // Schatten auf der Seite darunter, dicht an der Rolle am dunkelsten
    if (t > 0.002 && t < 0.998) {
        auto *g = new QSGGeometry(QSGGeometry::defaultAttributes_ColoredPoint2D(), 6 * 8);
        auto *v = g->vertexDataAsColoredPoint2D();
        const double strength = 0.42 * std::min(1.0, 8 * t) * std::min(1.0, 6 * (1 - t));
        const auto edge = [&](double y, double off) { return std::clamp((fold + off - (y - H / 2) * ny) / nx, 0.0, W); };
        const auto shade = [&](double off) { return strength * std::pow(1 - off / (R * 3.4), 2.2); };
        for (int k = 0; k < 8; k++) {
            const double a = R * 3.4 * k / 8, b = R * 3.4 * (k + 1) / 8;
            const float top = float(r.y()), bottom = float(r.y() + H);
            const float ax = float(r.x() + edge(0, a)), bx = float(r.x() + edge(0, b)), cx = float(r.x() + edge(H, a)), dx = float(r.x() + edge(H, b));
            put(*v++, ax, top, shade(a)); put(*v++, bx, top, shade(b)); put(*v++, cx, bottom, shade(a));
            put(*v++, bx, top, shade(b)); put(*v++, dx, bottom, shade(b)); put(*v++, cx, bottom, shade(a));
        }
        auto *m = new QSGVertexColorMaterial;
        m->setFlag(QSGMaterial::Blending);
        root->appendChildNode(mesh(g, m));
    }

    static constexpr int kCorner[6][2] = {{0, 0}, {1, 0}, {0, 1}, {1, 0}, {1, 1}, {0, 1}};
    const auto side = [&](bool wantBack, QSGTexture *tex) {
        const int n = int(wantBack ? flip : long(cells.size()) - flip);
        if (!n || !tex) return;
        auto *g = new QSGGeometry(QSGGeometry::defaultAttributes_TexturedPoint2D(), n * 6);
        auto *light = new QSGGeometry(QSGGeometry::defaultAttributes_ColoredPoint2D(), n * 6);
        auto *v = g->vertexDataAsTexturedPoint2D();
        auto *l = light->vertexDataAsColoredPoint2D();
        const QRectF sub = tex->normalizedTextureSubRect();
        for (const Cell &c : cells) {
            if (c.back != wantBack) continue;
            for (const auto &k : kCorner) {
                const V &p = pts[size_t((c.j + k[1]) * (kX + 1) + c.i + k[0])];
                (v++)->set(p.x, p.y, float(sub.x() + p.u * sub.width()), float(sub.y() + p.v * sub.height()));
                // Licht von oben links: Wölbung dunkelt zur Kante, Rücken bekommt einen Glanz
                const double s = std::sin(p.a);
                if (wantBack) {
                    const double sheen = std::exp(-std::pow((p.a - 2.25) / 0.33, 2)) * 0.34;
                    const double dark = 0.10 + 0.34 * std::pow(std::max(0.0, s), 1.5) * (p.a < 2.0 ? 1 : 0.35);
                    if (sheen > dark) put(*l++, p.x, p.y, sheen - dark, 255);
                    else put(*l++, p.x, p.y, dark - sheen);
                } else {
                    put(*l++, p.x, p.y, 0.36 * s * s);
                }
            }
        }
        auto *m = new QSGOpaqueTextureMaterial;
        m->setTexture(tex);
        m->setFiltering(QSGTexture::Linear);
        root->appendChildNode(mesh(g, m));
        auto *lm = new QSGVertexColorMaterial;
        lm->setFlag(QSGMaterial::Blending);
        root->appendChildNode(mesh(light, lm));
    };
    side(false, front);
    side(true, back);
    return root;
}

} // namespace curl

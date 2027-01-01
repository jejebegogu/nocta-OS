#include "board.h"
#include "assets.h"
#include "i18n.h"
#include "light.h"
#include <QDir>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QPainter>
#include <QPainterPath>
#include <QProcess>
#include <QRandomGenerator>
#include <QRegularExpression>
#include <QSaveFile>
#include <QStandardPaths>
#include <QThread>
#include <QtMath>


#define tr nocta::tr

void Rows::set(const QVariantList &rows) {
    const auto id = [](const QVariant &v) { return v.toMap().value("id").toString(); };
    QSet<QString> want;
    for (const QVariant &r : rows) want << id(r);
    for (int i = int(m_rows.size()) - 1; i >= 0; --i)
        if (!want.contains(id(m_rows[i]))) { beginRemoveRows({}, i, i); m_rows.removeAt(i); endRemoveRows(); }
    for (int i = 0; i < rows.size(); ++i) {
        const QString want = id(rows[i]);
        if (i >= m_rows.size() || id(m_rows[i]) != want) {
            int k = i + 1;
            while (k < m_rows.size() && id(m_rows[k]) != want) ++k;
            if (k < m_rows.size()) { beginMoveRows({}, k, k, {}, i); m_rows.move(k, i); endMoveRows(); }
            else { beginInsertRows({}, i, i); m_rows.insert(i, rows[i]); endInsertRows(); continue; }
        }
        if (m_rows[i] != rows[i]) { m_rows[i] = rows[i]; emit dataChanged(index(i), index(i)); }
    }
    emit countChanged();
}

Board::Board(QObject *parent) : QObject(parent) {
    m_auto.setSingleShot(true);
    m_auto.setInterval(1200);
    connect(&m_auto, &QTimer::timeout, this, &Board::autosave);
    for (Rows *r : {&m_maps, &m_layers, &m_inventory, &m_groups}) r->setParent(nullptr);
}
Board::~Board() { if (m_auto.isActive()) autosave(); }

// ---------------------------------------------------------------- Rückgängig
void Board::push(const QString &key) {
    if (!key.isEmpty() && key == m_key && m_keyTime.elapsed() < 900 && !m_undo.isEmpty()) { m_keyTime.restart(); return; } // ein Regler, ein Schritt
    m_key = key;
    m_keyTime.start();
    if (!m_undo.isEmpty()) packFogs(&m_undo.last(), m_s);
    m_undo << m_s;
    if (m_undo.size() > 200) m_undo.removeFirst();
    m_redo.clear();
}
void Board::touch() {
    m_dirty = true;
    m_auto.start();
    refresh();
}
void Board::undo() {
    if (m_undo.isEmpty()) return;
    planCancel();
    m_redo << m_s;
    m_s = m_undo.takeLast();
    unpackFogs(&m_s);
    packFogs(&m_redo.last(), m_s);
    m_key.clear();
    touch();
}
void Board::redo() {
    if (m_redo.isEmpty()) return;
    planCancel();
    m_undo << m_s;
    m_s = m_redo.takeLast();
    unpackFogs(&m_s);
    packFogs(&m_undo.last(), m_s);
    m_key.clear();
    touch();
}

void Board::refresh() {
    if (!m_s.map(m_cur)) { m_cur = m_s.maps.isEmpty() ? QString() : m_s.maps.last().id; emit curChanged(); }
    if (!m_live.isEmpty() && !m_s.map(m_live)) { m_live.clear(); emit liveChanged(); }
    const Map *m = cm();
    QVariantList maps, layers, inv, groups;
    for (const Map &x : std::as_const(m_s.maps)) maps << QVariantMap{{"id", x.id}, {"name", x.name}, {"live", x.id == m_live}, {"cur", x.id == m_cur}};
    QHash<QString, const Piece *> here;
    if (m) {
        for (const Piece &p : m->pieces) if (!here.contains(p.token) || here[p.token]->hidden) here[p.token] = &p;
        if (!m->layer(m_layer)) m_layer = m->layers.isEmpty() ? QString() : m->layers.first().id;
        int i = 0;
        for (const Layer &l : m->layers) {
            int n = 0;
            for (const Piece &p : m->pieces) n += p.layer == l.id;
            for (const Aoe &a : m->aoes) n += a.layer == l.id;
            layers << QVariantMap{{"id", l.id}, {"name", l.name}, {"kind", l.kind}, {"visible", l.visible}, {"light", l.light}, {"room", !l.room.isEmpty()}, {"n", n}, {"cur", l.id == m_layer}, {"i", i++}};
        }
    }
    const auto row = [&](const Token &t) {
        QVariantMap r = tokenRow(t);
        r["kind"] = "token";
        r["here"] = here.contains(t.id);
        r["hidden"] = here.contains(t.id) && here[t.id]->hidden;
        r["sel"] = m_inv.contains(t.id);
        return r;
    };
    QSet<QString> shown;
    for (const Folder &f : std::as_const(m_s.folders)) {
        int n = 0, on = 0, hid = 0;
        QVariantList l;
        for (const Token &t : std::as_const(m_s.tokens)) {
            if (t.folder != f.id) continue;
            ++n; on += here.contains(t.id); hid += here.contains(t.id) && here[t.id]->hidden;
            shown << t.id;
            l << row(t);
        }
        inv << QVariantMap{{"id", f.id}, {"kind", "folder"}, {"name", f.name}, {"flag", f.flag}, {"open", f.open}, {"n", n}, {"on", on}, {"hidden", on > 0 && hid == on}};
        for (const QVariant &v : l) { QVariantMap r = v.toMap(); r["shut"] = !f.open; inv << r; }
    }
    QVariantList loose;
    for (const Token &t : std::as_const(m_s.tokens)) if (!shown.contains(t.id)) loose << row(t);
    if (!loose.isEmpty() && !m_s.folders.isEmpty()) inv << QVariantMap{{"id", "-"}, {"kind", "folder"}, {"name", tr("Ohne Ordner")}, {"flag", ""}, {"open", true}, {"n", loose.size()}, {"on", 0}, {"hidden", false}};
    inv << loose;
    for (const Group &g : std::as_const(m_s.groups)) groups << QVariantMap{{"id", g.id}, {"name", g.name}, {"color", g.color}, {"members", g.members}, {"n", g.members.size()}};
    m_maps.set(maps);
    m_layers.set(layers);
    m_inventory.set(inv);
    m_groups.set(groups);
    // Auswahl, die es nicht mehr gibt, fällt weg
    QStringList sel, inventory;
    for (const QString &id : std::as_const(m_sel)) if (!kindOf(id).isEmpty()) sel << id;
    for (const QString &id : std::as_const(m_inv)) if (m_s.token(id)) inventory << id;
    const bool other = sel != m_sel || inventory != m_inv;
    m_sel = sel; m_inv = inventory;
    emit changed();
    if (other) emit selChanged();
    rebuildFocus();
}

void Board::rebuildFocus() {
    QVariantMap f{{"kind", ""}};
    const Map *m = cm();
    QStringList tokens, pieces;
    if (m && !m_sel.isEmpty()) {
        QVariantList walls;
        for (const QString &id : std::as_const(m_sel)) {
            const QString k = kindOf(id);
            if (k == "piece") for (const Piece &p : m->pieces) { if (p.id == id) { pieces << id; if (!tokens.contains(p.token)) tokens << p.token; } }
            if (k == "wall") walls << id;
        }
        if (pieces.isEmpty()) {
            const QString id = m_sel.first(), k = kindOf(id);
            f["kind"] = k; f["id"] = id; f["n"] = m_sel.size();
            if (k == "aoe") for (const Aoe &a : m->aoes) if (a.id == id) f.insert({{"shape", a.kind}, {"name", a.name}, {"color", a.color}, {"size", a.size}, {"width", a.width}, {"rot", a.rot}, {"hidden", a.hidden}, {"layer", a.layer}});
            if (k == "door") for (const Door &d : m->doors) if (d.id == id) f["open"] = d.open;
            if (k == "pin") for (const Pin &p : m->pins) if (p.id == id) { f["title"] = p.title; f["text"] = p.text; }
            if (!walls.isEmpty()) { f["kind"] = "wall"; f["n"] = walls.size(); f["closed"] = roomClosed(); }
        }
    }
    if (tokens.isEmpty() && f["kind"].toString().isEmpty()) tokens = m_inv;
    if (!tokens.isEmpty()) {
        QVariantMap first = tokenRow(*m_s.token(tokens.first()));
        f = {{"kind", "tokens"}, {"tokens", tokens}, {"n", tokens.size()}, {"first", first}, {"pieces", pieces}, {"flag", first["flag"]}};
        if (m && !pieces.isEmpty())
            for (const Piece &p : m->pieces) if (p.id == pieces.first()) { f["hidden"] = p.hidden; f["layer"] = p.layer; }
        QVariantList init;
        for (const Fighter &x : std::as_const(m_s.combat.order)) if (x.token == tokens.first()) f["init"] = x.init;
    }
    if (f != m_focus) { m_focus = f; emit focusChanged(); }
}

void Board::setSel(const QStringList &l) {
    if (l == m_sel && (l.isEmpty() || m_inv.isEmpty())) return;
    m_sel = l;
    if (!l.isEmpty() && !m_inv.isEmpty()) { m_inv.clear(); refresh(); }
    emit selChanged();
    rebuildFocus();
}
void Board::setInv(const QStringList &l) {
    m_inv = l;
    if (!l.isEmpty()) m_sel.clear();
    emit selChanged();
    refresh();
}
void Board::setCur(const QString &id) {
    if (id == m_cur || !m_s.map(id)) return;
    planCancel();
    m_sel.clear();
    m_cur = id;
    emit curChanged();
    emit selChanged();
    m_auto.start();
    refresh();
}
void Board::setLive(const QString &id) {
    if (id == m_live) return;
    m_live = id;
    emit liveChanged();
    m_auto.start();
    refresh();
}

// ---------------------------------------------------------------- Dateien
static QString sessionPath() { return assets::dir() + "/sitzung.json"; }
void Board::autosave() {
    m_auto.stop();
    QJsonObject o{{"state", toJson(m_s)}, {"cur", m_cur}, {"live", m_live}, {"file", m_file}, {"dirty", m_dirty}, {"ui", QJsonObject::fromVariantMap(m_ui)}};
    QSaveFile f(sessionPath());
    if (!f.open(QIODevice::WriteOnly) || f.write(QJsonDocument(o).toJson(QJsonDocument::Compact)) < 0 || !f.commit())
        emit message(tr("Der Stand konnte nicht gesichert werden: ") + f.errorString());
}
void Board::restore() {
    QFile f(sessionPath());
    if (f.open(QIODevice::ReadOnly)) {
        const QJsonObject o = QJsonDocument::fromJson(f.readAll()).object();
        State s;
        if (fromJson(o["state"].toObject(), &s)) {
            m_s = s;
            m_cur = o["cur"].toString(); m_live = o["live"].toString(); m_file = o["file"].toString(); m_dirty = o["dirty"].toBool();
            m_ui = o["ui"].toObject().toVariantMap();
            assets::clean(m_s.assets());
        } else {
            QFile::remove(sessionPath() + ".kaputt");
            QFile::copy(sessionPath(), sessionPath() + ".kaputt");
            emit message(tr("Der letzte Stand ließ sich nicht lesen. Er liegt noch als sitzung.json.kaputt im Datenordner."));
        }
    }
    emit curChanged();
    emit liveChanged();
    refresh();
}
void Board::reset(const State &s, const QString &file) {
    planCancel();
    m_s = s;
    m_undo.clear(); m_redo.clear(); m_key.clear();
    m_sel.clear(); m_inv.clear(); m_ui.clear();
    m_cur = s.maps.isEmpty() ? QString() : s.maps.first().id;
    m_live.clear();
    m_file = file;
    touch();
    m_dirty = false;
    emit curChanged();
    emit liveChanged();
    emit selChanged();
    emit changed();
}
void Board::newFile() { reset({}, {}); }
bool Board::open(const QString &path) {
    State s;
    const QString err = assets::readFile(path, &s);
    if (!err.isEmpty()) { emit message(err); return false; }
    reset(s, path);
    return true;
}
bool Board::save(const QString &path) {
    const QString err = assets::writeFile(path, m_s);
    if (!err.isEmpty()) { emit message(tr("Nicht gespeichert: ") + err); return false; }
    m_file = path;
    m_dirty = false;
    autosave();
    emit changed();
    emit message(tr("Gespeichert: ") + QFileInfo(path).fileName());
    return true;
}
QString Board::assetUrl(const QString &id) const { const QString p = assets::path(id); return p.isEmpty() ? QString() : QUrl::fromLocalFile(p).toString(); }

static QString picker() { return qEnvironmentVariable("NOCTA_FILES", "nocta-files"); }
void Board::pick(const QString &tag, const QString &title, const QStringList &globs, bool multiple) {
    const QJsonObject o{{"mode", "open"}, {"title", title}, {"multiple", multiple}, {"folder", m_ui.value("dir").toString()}, {"filters", QJsonArray{QJsonObject{{"name", title}, {"globs", QJsonArray::fromStringList(globs)}}}}};
    auto *p = new QProcess(this);
    connect(p, &QProcess::finished, this, [this, p, tag](int code) {
        p->deleteLater();
        QStringList paths;
        for (const auto &v : QJsonDocument::fromJson(p->readAllStandardOutput()).object()["paths"].toArray()) paths << v.toString();
        if (code || paths.isEmpty()) return;
        setUi("dir", QFileInfo(paths.first()).absolutePath());
        emit picked(tag, paths);
    });
    connect(p, &QProcess::errorOccurred, this, [this, p](QProcess::ProcessError e) {
        if (e == QProcess::FailedToStart) { p->deleteLater(); emit message(tr("Die Dateiauswahl ließ sich nicht öffnen. Du kannst Dateien auch ins Fenster ziehen.")); }
    });
    p->start(picker(), {"--pick", QString::fromUtf8(QJsonDocument(o).toJson(QJsonDocument::Compact))});
}
void Board::place(const QString &name, const QString &ext) {
    if (m_placing) return;
    m_placing = true;
    const QString docs = QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation);
    const QJsonObject o{{"mode", "save"}, {"name", name + "." + ext}, {"folder", m_file.isEmpty() ? docs : QFileInfo(m_file).absolutePath()}, {"filters", QJsonArray{QJsonObject{{"name", "*." + ext}, {"globs", QJsonArray{"*." + ext}}}}}};
    auto *p = new QProcess(this);
    connect(p, &QProcess::finished, this, [this, p, ext](int code) {
        p->deleteLater();
        m_placing = false;
        QString path = QJsonDocument::fromJson(p->readAllStandardOutput()).object()["paths"].toArray().first().toString();
        if (code || path.isEmpty()) return;
        if (!path.endsWith("." + ext, Qt::CaseInsensitive)) path += "." + ext;
        emit placed(path);
    });
    connect(p, &QProcess::errorOccurred, this, [this, p, name, ext, docs](QProcess::ProcessError e) {
        if (e != QProcess::FailedToStart) return;
        p->deleteLater();
        m_placing = false;
        QString path = docs + "/" + name + "." + ext; // ohne Dateiauswahl: freier Name in den Dokumenten
        for (int i = 2; QFile::exists(path); ++i) path = docs + "/" + name + " " + QString::number(i) + "." + ext;
        emit placed(path);
    });
    p->start(picker(), {"--pick", QString::fromUtf8(QJsonDocument(o).toJson(QJsonDocument::Compact))});
}

QVariant Board::calc(const QString &text) const {
    QString t = text;
    t.remove(' ').replace("w", "d", Qt::CaseInsensitive);
    static const QRegularExpression whole("\\A[+-]?(\\d*d\\d+|\\d+)([+-](\\d*d\\d+|\\d+))*\\z", QRegularExpression::CaseInsensitiveOption), part("([+-]?)(?:(\\d*)d(\\d+)|(\\d+))", QRegularExpression::CaseInsensitiveOption);
    if (!whole.match(t).hasMatch()) return {};
    qint64 sum = 0;
    for (auto it = part.globalMatch(t); it.hasNext();) {
        const auto m = it.next();
        qint64 v = 0;
        if (!m.captured(3).isEmpty()) {
            const int n = m.captured(2).isEmpty() ? 1 : m.captured(2).toInt(), sides = m.captured(3).toInt();
            if (n > 1000 || sides < 1) return {};
            for (int i = 0; i < n; ++i) v += QRandomGenerator::system()->bounded(sides) + 1;
        } else v = m.captured(4).toLongLong();
        sum += m.captured(1) == "-" ? -v : v;
    }
    return int(qBound(qint64(-1000000), sum, qint64(1000000)));
}

// ---------------------------------------------------------------- Maps
static QString baseName(const QString &path) { return QFileInfo(path).completeBaseName().replace('_', ' ').trimmed(); }

QString Board::addMapAsset(const QString &asset, const QString &name) {
    const QSize s = assets::info(asset).size;
    Map m;
    m.id = newId(); m.name = name; m.img = asset; m.w = s.width(); m.h = s.height();
    m.grid.cell = m.w >= 20 * 70 ? 70 : qMax(8.0, m.w / 20.0);
    m.layers = {Layer{newId(), tr("Nebel"), "fog"}, Layer{newId(), tr("Party"), "items"}, Layer{newId(), tr("Gegner"), "items"}, Layer{newId(), tr("Gegenstände"), "items"}};
    m.layers[0].mask = freshMask(m, 0);
    m_s.maps << m;
    m_cur = m.id;
    emit curChanged();
    return m.id;
}
QString Board::addMap(const QString &path) {
    const QString a = assets::addFile(path);
    if (a.isEmpty() || !assets::info(a).size.isValid()) { emit message(tr("Dieses Bild ließ sich nicht lesen: ") + QFileInfo(path).fileName()); return {}; }
    push();
    planCancel();
    const QString id = addMapAsset(a, baseName(path));
    touch();
    return id;
}
QString Board::addBlank(int cols, int rows) {
    push();
    planCancel();
    addMapAsset({}, tr("Leere Map"));
    Map &m = m_s.maps.last();
    m.grid.cell = 70;
    m.w = qBound(1, cols, 300) * 70; m.h = qBound(1, rows, 300) * 70;
    m.grid.color = "#ffffff"; m.grid.alpha = 0.18;
    m.wallsParty = true;
    m.layers[0].mask = freshMask(m, 0);
    touch();
    return m.id;
}
void Board::renameMap(const QString &id, const QString &name) {
    if (!m_s.map(id) || name.trimmed().isEmpty()) return;
    push();
    m_s.map(id)->name = name.trimmed();
    touch();
}
void Board::removeMap(const QString &id) {
    push();
    planCancel();
    m_s.maps.removeIf([&](const Map &m) { return m.id == id; });
    touch();
}
QVariantMap Board::mapInfo(const Map &m) const {
    const Grid &g = m.grid;
    return {{"id", m.id}, {"name", m.name}, {"img", assetUrl(m.img)}, {"anim", assets::info(m.img).anim}, {"w", m.w}, {"h", m.h}, {"cell", g.cell}, {"ox", g.ox}, {"oy", g.oy}, {"ft", g.ft}, {"alpha", g.alpha}, {"color", g.color}, {"grid", g.on}, {"gridParty", g.party}, {"snap", g.snap}, {"alt", g.alt}, {"wallsParty", m.wallsParty}};
}
QVariantMap Board::map() const { return cm() ? mapInfo(*cm()) : QVariantMap(); }
void Board::setGrid(const QString &key, const QVariant &v) {
    Map *m = cm();
    if (!m) return;
    push("grid" + key);
    m = cm();
    Grid &g = m->grid;
    const double was = g.cell;
    if (key == "cell") g.cell = qBound(4.0, v.toDouble(), 20000.0);
    else if (key == "ox") g.ox = v.toDouble();
    else if (key == "oy") g.oy = v.toDouble();
    else if (key == "ft") g.ft = qBound(0.1, v.toDouble(), 10000.0);
    else if (key == "alpha") g.alpha = qBound(0.0, v.toDouble(), 1.0);
    else if (key == "color") g.color = v.toString();
    else if (key == "grid") g.on = v.toBool();
    else if (key == "gridParty") g.party = v.toBool();
    else if (key == "snap") g.snap = v.toBool();
    else if (key == "alt") g.alt = v.toBool();
    if (g.cell != was)
        for (Token &t : m_s.tokens) if (t.px) t.size *= was / g.cell;
    touch();
}
void Board::measureGrid(double x, double y, double w, double h, int cols) {
    if (!cm() || cols < 1) return;
    const int rows = qMax(1, qRound(h / (w / cols)));
    const double cell = (w / cols + h / rows) / 2;
    if (cell < 4) return;
    setGrid("cell", cell);
    Map *m = cm();
    m->grid.ox = std::fmod(x, cell);
    m->grid.oy = std::fmod(y, cell);
    touch();
}
void Board::setWallsParty(bool on) { if (cm()) { push(); cm()->wallsParty = on; touch(); } }

void Board::addLayer(const QString &kind) {
    if (!cm()) return;
    push();
    Map *m = cm();
    int n = 1;
    for (const Layer &l : std::as_const(m->layers)) n += l.kind == kind;
    Layer l{newId(), (kind == "fog" ? tr("Nebel") : tr("Ebene")) + " " + QString::number(n), kind};
    if (kind == "fog") l.mask = freshMask(*m, 0);
    m_layer = l.id;
    m->layers.prepend(l);
    touch();
}
void Board::setLayerProp(const QString &id, const QString &key, const QVariant &v) {
    if (!cm() || !cm()->layer(id)) return;
    push();
    Map *m = cm();
    Layer *l = m->layer(id);
    if (key == "visible") l->visible = v.toBool();
    else if (key == "name" && !v.toString().trimmed().isEmpty()) l->name = v.toString().trimmed();
    else if (key == "light") { l->light = v.toBool(); if (l->light) light(m); }
    touch();
}
void Board::moveLayer(const QString &id, int by) {
    if (!cm()) return;
    for (int i = 0; i < cm()->layers.size(); ++i)
        if (cm()->layers.at(i).id == id) {
            const int to = qBound(0, i + by, int(cm()->layers.size()) - 1);
            if (to == i) return;
            push();
            cm()->layers.move(i, to);
            return touch();
        }
}
void Board::removeLayer(const QString &id) {
    const Map *m = std::as_const(*this).cm();
    const Layer *l = m ? m->layer(id) : nullptr;
    if (!l) return;
    if (l->kind == "items") {
        int items = 0;
        for (const Layer &x : m->layers) items += x.kind == "items";
        if (items < 2) return emit message(tr("Eine Ebene für Tokens muss bleiben."));
    }
    push();
    Map *w = cm();
    w->pieces.removeIf([&](const Piece &p) { return p.layer == id; });
    w->aoes.removeIf([&](const Aoe &a) { return a.layer == id; });
    w->layers.removeIf([&](const Layer &x) { return x.id == id; });
    touch();
}

// ---------------------------------------------------------------- Nebel
QString Board::fogLayer() const {
    const Map *m = cm();
    if (!m) return {};
    if (const Layer *l = m->layer(m_layer); l && l->kind == "fog") return l->id;
    for (const Layer &l : m->layers) if (l.kind == "fog") return l.id;
    return {};
}
void Board::fogAim(double x, double y) {
    const Map *m = cm();
    if (!m) return;
    const QPoint at = (QPointF(x, y) * m->fogScale()).toPoint();
    const auto covers = [&](const Layer &l) { return l.kind == "fog" && l.visible && l.mask.valid(at) && qGray(l.mask.pixel(at)) > 127; };
    if (const Layer *now = m->layer(fogLayer()); now && covers(*now)) return;
    for (const Layer &l : m->layers) if (covers(l)) return setLayer(l.id);
}
bool Board::fogStart() {
    if (!cm()) return false;
    if (fogLayer().isEmpty()) addLayer("fog");
    else push();
    return true;
}
static void paintMask(Map *m, Layer *l, bool hide, const std::function<void(QPainter &)> &draw) {
    QPainter p(&l->mask);
    p.setRenderHint(QPainter::Antialiasing);
    p.scale(m->fogScale(), m->fogScale());
    p.setPen(Qt::NoPen);
    p.setBrush(hide ? Qt::white : Qt::black);
    draw(p);
}
void Board::fogStroke(double x0, double y0, double x1, double y1, double size, bool square, bool hide) {
    Map *m = cm();
    Layer *l = m ? m->layer(fogLayer()) : nullptr;
    if (!l) return;
    const double r = size / 2;
    paintMask(m, l, hide, [&](QPainter &p) {
        if (!square) {
            p.setPen(QPen(hide ? Qt::white : Qt::black, size, Qt::SolidLine, Qt::RoundCap));
            p.drawLine(QPointF(x0, y0), QPointF(x1 + 0.01, y1));
            return;
        }
        QPolygonF path; // gezogenes Quadrat: Hülle aus Anfang und Ende
        QPainterPath hull;
        hull.addRect(QRectF(x0 - r, y0 - r, size, size));
        hull.addRect(QRectF(x1 - r, y1 - r, size, size));
        const double s = (x1 - x0) * (y1 - y0) >= 0 ? 1 : -1;
        path << QPointF(x0 - r, y0 + s * r) << QPointF(x0 + r, y0 - s * r) << QPointF(x1 + r, y1 - s * r) << QPointF(x1 - r, y1 + s * r);
        hull.setFillRule(Qt::WindingFill);
        p.drawPath(hull);
        p.drawPolygon(path);
    });
    const double k = m->fogScale();
    emit fogPainted(l->id, QRectF(QPointF(qMin(x0, x1) - r, qMin(y0, y1) - r) * k, QPointF(qMax(x0, x1) + r, qMax(y0, y1) + r) * k).toAlignedRect().adjusted(-2, -2, 2, 2));
}
void Board::fogShape(const QVariantList &points, bool hide) {
    QPolygonF poly;
    for (const QVariant &v : points) poly << v.toPointF();
    Map *m = cm();
    Layer *l = m ? m->layer(fogLayer()) : nullptr;
    if (l && poly.size() > 2) paintMask(m, l, hide, [&](QPainter &p) { p.drawPolygon(poly, Qt::WindingFill); });
}
void Board::fogEnd() { touch(); }
void Board::fogFill(const QString &id, bool hide) {
    if (!cm() || !cm()->layer(id)) return;
    push();
    Map *m = cm();
    Layer *l = m->layer(id);
    l->mask = hide ? roomMask(*m, l->room) : freshMask(*m, 0);
    touch();
}
bool Board::fogged(const Map &m, const QPointF &p) const {
    const QPoint q = (p * m.fogScale()).toPoint();
    for (const Layer &l : m.layers)
        if (l.kind == "fog" && l.visible && l.mask.valid(q) && l.mask.constScanLine(q.y())[q.x()] > 127) return true;
    return false;
}

// ---------------------------------------------------------------- Ansicht
MapScene::MapScene(QObject *parent) : QObject(parent) { connect(this, &MapScene::ready, this, &MapScene::rebuild); }
void MapScene::setBoard(Board *b) {
    if (b == m_board) return;
    if (m_board) disconnect(m_board, nullptr, this, nullptr);
    m_board = b;
    if (b) connect(b, &Board::changed, this, &MapScene::rebuild);
    emit ready();
}
void MapScene::rebuild() {
    QVariantList pieces, aoes, fogs, walls, pins, legend;
    const Map *m = m_board ? m_board->state().map(m_id) : nullptr;
    QVariantMap info;
    if (m) {
        const State &s = m_board->state();
        info = m_board->mapInfo(*m);
        QHash<QString, int> z;
        QHash<QString, bool> shown;
        for (int i = 0; i < m->layers.size(); ++i) { z[m->layers[i].id] = int(m->layers.size() - i) * 1000; shown[m->layers[i].id] = m->layers[i].visible; }
        const QString turn = s.combat.round ? s.combat.order.value(s.combat.at).token : QString();
        QSet<QString> known;
        int k = 0;
        for (const Piece &p : m->pieces) {
            ++k;
            const bool hidden = p.hidden || !shown.value(p.layer);
            const Token *t = s.token(p.token);
            if (!t || (m_party && hidden)) continue;
            QVariantMap r = m_board->tokenRow(*t);
            const QSizeF size = m_board->pieceSize(*m, *t);
            r.insert({{"id", p.id}, {"token", p.token}, {"x", p.x}, {"y", p.y}, {"w", size.width()}, {"h", size.height()}, {"hidden", hidden}, {"turn", t->id == turn}, {"z", z.value(p.layer) + qMin(k, 900)}});
            if (m_party && r["flag"] != "party") { // Zahlen der Gegner kennt nur der DM
                for (const char *key : {"hp", "max", "temp"}) r.remove(key);
                r["name"] = "";
                if (r["flag"] != "enemy") r["bar"] = false;
            }
            pieces << r;
            if (!m_board->fogged(*m, {p.x, p.y}))
                for (const Status &st : t->st) if (!known.contains(st.name)) { known << st.name; legend << QVariantMap{{"n", st.name}, {"c", st.color}}; }
        }
        for (const Aoe &a : m->aoes) {
            const bool hidden = a.hidden || !shown.value(a.layer);
            if (m_party && hidden) continue;
            aoes << QVariantMap{{"id", a.id}, {"shape", a.kind}, {"name", a.name}, {"color", a.color}, {"x", a.x}, {"y", a.y}, {"size", a.size}, {"width", a.width}, {"rot", a.rot}, {"hidden", hidden}, {"z", z.value(a.layer)}};
        }
        int n = 0;
        for (const Layer &l : m->layers)
            if (l.kind == "fog") {
                if (m_party && !l.visible) continue;
                fogs << QVariantMap{{"id", l.id}, {"visible", l.visible}, {"n", n++}, {"room", !l.room.isEmpty()}, {"name", l.name}, {"z", z.value(l.id)}, {"cx", l.room.boundingRect().center().x()}, {"cy", l.room.boundingRect().center().y()}};
            }
        if (!m_party || m->wallsParty) {
            for (const Wall &w : m->walls) walls << QVariantMap{{"id", w.id}, {"door", false}, {"x1", w.x1}, {"y1", w.y1}, {"x2", w.x2}, {"y2", w.y2}};
            for (const Door &d : m->doors)
                for (const Wall &w : m->walls)
                    if (w.id == d.wall) { const QLineF l(w.x1, w.y1, w.x2, w.y2); const QPointF a = l.pointAt(d.a), b = l.pointAt(d.b); walls << QVariantMap{{"id", d.id}, {"door", true}, {"open", d.open}, {"x1", a.x()}, {"y1", a.y()}, {"x2", b.x()}, {"y2", b.y()}}; }
        }
        if (!m_party) for (const Pin &p : m->pins) pins << QVariantMap{{"id", p.id}, {"title", p.title}, {"text", p.text}, {"x", p.x}, {"y", p.y}};
    }
    m_info = info;
    m_legend = legend;
    m_pieces.set(pieces);
    m_aoes.set(aoes);
    m_fogs.set(fogs);
    m_walls.set(walls);
    m_pins.set(pins);
    emit changed();
}

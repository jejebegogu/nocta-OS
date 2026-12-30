import QtQuick
import "Model.js" as M
Btn { property string path; property string list; readonly property var en: Doc.e(path); small: true; text: "Use"; dot: { Doc.rev; return en.gone ? "" : M.costOf(en, list) } onHit: M.useEntry(path) }

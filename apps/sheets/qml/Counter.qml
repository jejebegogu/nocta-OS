import QtQuick
import "Model.js" as M
Row {
    id: r
    property string path
    property var max: ""
    spacing: 4
    Icon { name: "minus"; tip: "Less"; onHit: M.inc(r.path, -1, r.max) }
    Txt { width: 24; height: 24; horizontalAlignment: Text.AlignHCenter; font.weight: Font.Bold; text: { Doc.rev; return Doc.open ? M.N(M.at(r.path)) : 0 } }
    Icon { name: "plus"; tip: "More"; onHit: M.inc(r.path, 1, r.max) }
}

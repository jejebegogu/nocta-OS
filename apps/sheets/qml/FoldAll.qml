import QtQuick
import "Model.js" as M
Icon {
    property string list
    property int level: 0
    readonly property bool any: { Doc.srev; return Doc.open && M.ofLevel(list, level).some(M.isOpen) }
    visible: { Doc.srev; return Doc.open && M.ofLevel(list, level).length > 0 }
    name: any ? "down" : "right"; tip: any ? "Collapse all" : "Expand all"
    onHit: M.foldAll(list, level)
}

// Zeile in Resistances, Vulnerabilities, Immunities, Advantages, Disadvantages
import QtQuick
import Nocta.Design
import "Model.js" as M
Entry {
    id: c
    pad: 3; spacing: 0
    readonly property bool bound: { Doc.srev; return !!e.cond }
    readonly property bool counts: { Doc.srev; return M.counts(e) }
    idle: !counts
    HoverHandler { id: hv }
    readonly property real dim: counts || hv.hovered || nm.field.active ? 1 : 0.42
    Name {
        id: nm
        width: parent.width; path: c.path; open: { Doc.srev; return !!c.e.open } placeholder: "Type or text"; field.bold: false; opacity: c.dim
        field.hints: q => M.typeHints(c.path + ".name", q).map(n => ({ n: n }))
        Marks { node: c.key; anchors.verticalCenter: parent.verticalCenter }
        Icon { visible: !c.bound; name: "half"; size: 22; tip: "Applies always. Click to tie it to a spell or switch it by hand"; onHit: M.pickCond(c.path, this) }
        Icon { name: "link"; size: 22; tip: "Add a source: website or another entry"; onHit: Doc.top.linkMenu(c.key, c) }
        Icon { name: "x"; size: 22; danger: true; tip: "Delete"; onHit: M.remove(c.list, c.key) }
    }
    Row {
        visible: c.bound; width: parent.width; height: visible ? 24 : 0
        Switch { id: sw; on: { Doc.srev; return !!c.e.up } onHit: M.toggle(c.path + ".up"); anchors.verticalCenter: parent.verticalCenter }
        Rectangle {
            width: Math.min(wt.implicitWidth + 12, parent.width - sw.width); height: 20; radius: 6; color: wm.containsMouse ? "#1affffff" : "transparent"; anchors.verticalCenter: parent.verticalCenter; opacity: c.dim
            Txt { id: wt; anchors { fill: parent; leftMargin: 6 } font.pixelSize: 12; color: Theme.colorTextSecondary; elide: Text.ElideRight; text: { Doc.rev; if (!c.e.cond) return ""; const n = M.condName(c.e); return n ? "while " + n : "by hand" } }
            MouseArea { id: wm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: M.pickCond(c.path, parent) }
            Tip { on: wm.containsMouse; text: "Change when it applies" }
        }
    }
    Flow {
        visible: c.list === "adv" || c.list === "dis"; width: parent.width; spacing: 3; padding: 3; opacity: c.dim
        Repeater { model: M.ON; Tag { required property string modelData; text: ({ S: "Saves", A: "Checks", B: "Both" })[modelData[0]]; tip: modelData; flatten: true; size: 11.5; on: { Doc.srev; return c.e.on === modelData } onHit: M.put(c.path + ".on", on ? "" : modelData) } }
    }
    Loader { width: parent.width; active: nm.open; visible: active; sourceComponent: Column { spacing: 7; topPadding: 4; bottomPadding: 4; opacity: c.dim
        Field { width: parent.width; label: "Website"; path: c.path + ".link"; placeholder: "https://…"; noNode: true }
        Area { width: parent.width; path: c.path + ".txt"; placeholder: "Text" } } }
}

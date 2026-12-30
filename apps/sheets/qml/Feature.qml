// Eigenschaft mit Überschrift (auf Wunsch ein Link zur Quelle), Text und Kosten; auch für Senses
import QtQuick
import Nocta.Design
import "Model.js" as M
Entry {
    id: c
    readonly property string web: { Doc.rev; return M.url(e.link) }
    readonly property bool editing: { Doc.srev; return M.ui.edit === key }
    readonly property bool open: { Doc.srev; return editing || M.isOpen(e) }
    Row {
        width: parent.width; spacing: 3
        Icon { id: fo; name: c.open ? "down" : "right"; size: 22; tip: c.open ? "Collapse" : "Expand"; anchors.verticalCenter: parent.verticalCenter; onHit: M.fold(c.path) }
        Loader {
            width: parent.width - fo.width - mk.width - pen.width - 9; anchors.verticalCenter: parent.verticalCenter
            sourceComponent: c.web && !c.editing ? asLink : asField
            Component { id: asField; Field { path: c.path + ".name"; placeholder: "Heading"; bold: true; noNode: true; dragName: true } }
            Component { id: asLink; Item { implicitHeight: lt.implicitHeight + 10
                Txt { id: lt; x: 8; y: 5; width: parent.width - 10; text: { Doc.rev; return c.e.name || "Source" } wrapMode: Text.Wrap; color: Theme.colorAccent; font { weight: Font.DemiBold; underline: lm.containsMouse } }
                MouseArea { id: lm; property point from; anchors.fill: parent; hoverEnabled: true; preventStealing: true; cursorShape: Qt.PointingHandCursor
                    onPressed: e => from = Qt.point(e.x, e.y)
                    onPositionChanged: e => { if (!pressed) return; if (Doc.top.dragging) Doc.top.dragMove(this, e); else if (Math.abs(e.y - from.y) + Math.abs(e.x - from.x) > 9) Doc.top.dragStart(c.path + ".name", this, e) }
                    onReleased: e => { if (Doc.top.dragging) Doc.top.dragEnd(true); else store.openUrl(c.web) }
                    onCanceled: Doc.top.dragEnd(false) }
                Tip { on: lm.containsMouse; text: "Open source" } } }
        }
        Marks { id: mk; node: c.key; anchors.verticalCenter: parent.verticalCenter; onInfoChanged: hideWeb() ; Component.onCompleted: hideWeb(); function hideWeb() { children[0].visible = Qt.binding(() => !!info && info.web !== "" && c.editing) } }
        Icon { id: pen; name: "pen"; size: 22; on: c.editing; tip: "Edit heading and website"; anchors.verticalCenter: parent.verticalCenter; onHit: { M.ui.edit = c.editing ? null : c.key; Doc.srev++; if (c.editing) Qt.callLater(() => { if (inner.item) inner.item.website.focusIt() }) } }
    }
    UseBtn { visible: { Doc.srev; return !c.e.gone && c.list !== "senses" && (M.costOf(c.e, c.list) !== "" || !!c.e.fol) } x: 24; path: c.path; list: c.list }
    Loader {
        id: inner
        width: parent.width; active: c.open; visible: active
        sourceComponent: Column {
            property alias website: wf
            spacing: 7
            Row { anchors.right: parent.right; spacing: 3
                Btn { readonly property var to: M.PARTNER[c.list]; visible: !!to; small: true; text: to ? "Move to " + to[1] : ""; onHit: M.moveTo(c.key, to[0]) }
                Icon { name: "link"; tip: "Add a link: website or another entry"; onHit: Doc.top.linkMenu(c.key, c) }
                Icon { name: "x"; danger: true; tip: "Delete"; onHit: M.remove(c.list, c.key) } }
            Field { id: wf; visible: c.editing; width: parent.width; label: "Website"; path: c.path + ".link"; placeholder: "https://…"; noNode: true; onEnter: { M.ui.edit = null; Doc.srev++ } }
            Area { width: parent.width; path: c.path + ".txt"; placeholder: "Text" }
            Labeled { visible: c.list !== "senses"; width: parent.width; label: "Use as"; Costs { width: parent.width; path: c.path + ".act"; current: { Doc.srev; return c.e.gone ? "" : M.costOf(c.e, c.list) } } }
            FollowUp { visible: c.list !== "senses"; width: parent.width; path: c.path }
        }
    }
}

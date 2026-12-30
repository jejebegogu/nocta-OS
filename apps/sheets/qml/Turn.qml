// Zug wie in Baldur's Gate: Action, Bonus action, Reaction, laufende Folgeaktionen und „End turn“
import QtQuick
import Nocta.Design
import Nocta.Sheets
import "Model.js" as M
Item {
    id: t
    readonly property var tones: ({ a: "#4fd37c", b: "#ff9d3f", r: "#b983ff" })
    readonly property var running: { Doc.srev; return Doc.open ? M.fols(M.S()).filter(x => x.f.up).map(x => x.p) : [] }
    Row {
        id: pills
        y: 8; anchors.horizontalCenter: parent.horizontalCenter; spacing: 10
        Repeater { model: ["a", "b", "r"]; Pill {
            id: pill
            required property string modelData
            readonly property int all: { Doc.srev; return Doc.open ? 1 + M.S().turn[modelData + "x"] : 1 }
            readonly property int avail: { Doc.srev; return Doc.open ? M.left(modelData) : 1 }
            Repeater { model: pill.all; Item {
                required property int index
                readonly property bool full: index < pill.avail
                width: 20; height: 40
                Rectangle { anchors.centerIn: parent; width: 26; height: 26; radius: 13; color: t.tones[pill.modelData]; opacity: parent.full && pill.modelData !== "r" ? 0.22 : 0; Behavior on opacity { NumberAnimation { duration: 220 } } }
                CostDot { anchors.centerIn: parent; kind: pill.modelData; full: parent.full; ring: true; size: kind === "r" ? 21 : 18; scale: om.containsMouse ? 1.2 : 1; Behavior on scale { NumberAnimation { duration: Theme.durationHover } } }
                Accessible.role: Accessible.CheckBox; Accessible.name: M.TN[pill.modelData] + (full ? " available" : " used"); Accessible.checked: full
                MouseArea { id: om; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: M.orb(pill.modelData, parent.full ? 1 : -1) }
                Tip { on: om.containsMouse; text: parent.full ? "Mark as used" : "Give it back" } } }
            Txt { text: M.TN[pill.modelData]; visible: t.width > 760; font.weight: Font.DemiBold; height: 40; color: pill.avail < 1 ? Theme.colorTextTertiary : Theme.colorTextPrimary }
            Small { text: "+1"; tone: t.tones[pill.modelData]; tip: "One more this turn, e.g. from a potion"; onHit: M.orbMore(pill.modelData) }
        } }
    }
    Flow {
        id: fl
        y: 56; spacing: 8; width: Math.min(900, t.width * 0.9, all); x: (t.width - width) / 2
        readonly property real all: { let w = 0; for (let i = 0; i < fr.count; i++) { const it = fr.itemAt(i); if (it) w += it.width + 8 } return Math.max(1, w) }
        Repeater { id: fr; model: t.running; Pill {
            id: fo
            required property string modelData
            readonly property var e: Doc.e(modelData)
            readonly property var f: { Doc.srev; return e.fol || ({ k: "", fresh: false }) }
            readonly property color tone: t.tones[f.k || "a"]
            readonly property bool out: { Doc.srev; return Doc.open && f.k !== "" && M.left(f.k) < 1 }
            readonly property string sub: { Doc.rev; return e.fol ? [M.folTxt(modelData), f.fresh ? "from your next turn" : ""].filter(Boolean).join(" · ") : "" }
            edge: tone; leftPad: 16; spacing: 9
            Item { width: Math.min(300, Math.max(fn.implicitWidth, fs.implicitWidth)); height: 40; opacity: fo.out ? 0.5 : 1
                Column { anchors.verticalCenter: parent.verticalCenter; width: parent.width
                    Txt { id: fn; width: parent.width; elide: Text.ElideRight; font { weight: Font.DemiBold; underline: gm.containsMouse } text: { Doc.rev; return fo.e.fol ? M.folName(fo.e) : "" } }
                    Txt { id: fs; width: parent.width; elide: Text.ElideRight; visible: text !== ""; font.pixelSize: 11; color: Theme.colorTextSecondary; text: fo.sub } }
                MouseArea { id: gm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: Doc.goEntry(fo.e.id) }
                Tip { on: gm.containsMouse; text: "Go to this entry" } }
            Small { text: "Use"; dot: fo.f.k; tone: fo.tone; opacity: fo.out ? 0.5 : 1; tip: fo.f.k ? M.TN[fo.f.k] : "Costs nothing"; onHit: M.folUse(fo.modelData) }
            Icon { name: "x"; danger: true; tip: "It has ended"; anchors.verticalCenter: parent.verticalCenter; onHit: M.folToggle(fo.modelData) }
        } }
    }
    Item {
        id: end
        property bool sure
        width: 78; height: 78; x: Math.min(t.width / 2 + 281, t.width - 98); y: t.height - 98
        scale: sure ? 1.1 : em.containsMouse ? 1.06 : 1
        Behavior on scale { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.OutBack } }
        Timer { id: st; interval: 4000; onTriggered: end.sure = false }
        GlassCard { x: -pad; y: -pad; width: 78 + 2 * pad; height: width; radius: 39; tint: end.sure ? "#ffff9d3f" : "#f01c2b35"; shine: end.sure ? 0.4 : 1 }
        Column { anchors.centerIn: parent; spacing: 1
            Glyph { name: "turn"; width: 26; height: 26; anchors.horizontalCenter: parent.horizontalCenter; color: end.sure ? "#2a1600" : Theme.colorTextPrimary; rotation: em.containsMouse ? 90 : 0; Behavior on rotation { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.OutBack } } }
            Txt { text: end.sure ? "You sure?" : "End turn"; font { pixelSize: 11; weight: Font.DemiBold } color: end.sure ? "#2a1600" : Theme.colorTextPrimary } }
        Accessible.role: Accessible.Button; Accessible.name: sure ? "You sure?" : "End turn"
        Accessible.onPressAction: hit()
        function hit() { if (!sure) { sure = true; st.restart() } else { sure = false; M.endTurn() } }
        MouseArea { id: em; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: end.hit() }
    }
}

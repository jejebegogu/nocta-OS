// Concentration oben rechts, mit Herkunft; bei Schaden wackelt sie und nennt den DC
import QtQuick
import Nocta.Design
import "Model.js" as M
Item {
    id: c
    readonly property var conc: { Doc.srev; return Doc.open ? M.S().conc || null : null }
    property bool offer: true
    property int save: 0
    width: conc ? on.width : off.width; height: 44
    function hurt(n) { if (!conc || n <= 0) return; save = Math.max(10, Math.floor(n / 2)); shake.restart(); calm.restart() }
    Timer { id: calm; interval: 2600; onTriggered: c.save = 0 }
    SequentialAnimation {
        id: shake
        ParallelAnimation { NumberAnimation { target: sh; property: "x"; to: -11; duration: 100 } NumberAnimation { target: on; property: "rotation"; to: -2; duration: 100 } }
        ParallelAnimation { NumberAnimation { target: sh; property: "x"; to: 11; duration: 140 } NumberAnimation { target: on; property: "rotation"; to: 2; duration: 140 } }
        ParallelAnimation { NumberAnimation { target: sh; property: "x"; to: -11; duration: 140 } NumberAnimation { target: on; property: "rotation"; to: -2; duration: 140 } }
        ParallelAnimation { NumberAnimation { target: sh; property: "x"; to: 11; duration: 140 } NumberAnimation { target: on; property: "rotation"; to: 2; duration: 140 } }
        ParallelAnimation { NumberAnimation { target: sh; property: "x"; to: 0; duration: 140 } NumberAnimation { target: on; property: "rotation"; to: 0; duration: 140 } }
    }
    Pill {
        id: on
        visible: !!c.conc; height: 44; leftPad: 16
        tint: c.save ? "#ffc4402a" : "#f02a8d82"; edge: c.save ? Theme.colorDanger : Theme.colorAccent
        transform: Translate { id: sh }
        Item { width: Math.min(230, Math.max(s1.implicitWidth, s2.implicitWidth)); height: 44
            Column { anchors.verticalCenter: parent.verticalCenter; width: parent.width
                Txt { id: s1; width: parent.width; elide: Text.ElideRight; font { pixelSize: 11; weight: Font.Medium } opacity: 0.85; text: { Doc.rev; const x = c.conc && M.concSrc(c.conc); return "Concentration" + (x ? " · " + x : "") } }
                Txt { id: s2; width: parent.width; elide: Text.ElideRight; font { weight: Font.DemiBold; underline: gm.containsMouse } text: { Doc.rev; return c.conc ? c.conc.name || "Spell" : "" } } }
            MouseArea { id: gm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: Doc.top.concGo() }
            Tip { on: gm.containsMouse; text: c.conc && M.byId(c.conc.id) ? "Go to this entry" : "Started by hand" } }
        Txt { visible: c.save > 0; text: "CON save DC " + c.save; font.weight: Font.Bold; height: 44 }
        Icon { name: "x"; tip: "End concentration"; anchors.verticalCenter: parent.verticalCenter; onHit: M.endConc() }
    }
    Pill {
        id: off
        visible: !c.conc && c.offer; height: 36; y: 2; leftPad: 14; tint: "#e61c2b35"
        Txt { text: "+ Concentration"; font { pixelSize: 12; weight: Font.Medium } height: 36; rightPadding: 7; color: am.containsMouse ? Theme.colorAccent : Theme.colorTextSecondary }
        MouseArea { id: am; parent: off; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: M.pickConc(off) }
        Tip { on: am.containsMouse; text: "Start concentration on anything" }
    }
}

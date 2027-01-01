// Frage in der Mitte: ask({title, text?, input?, placeholder?, yes, f, no?: {n, f}, danger?})
import QtQuick
import Nocta.Design
Rectangle {
    id: a
    property var o: null
    visible: !!o; anchors.fill: parent; color: Theme.colorOverlay
    function open(x) { o = x; if (x.input !== undefined) { inp.text = x.input; inp.input.forceActiveFocus(); inp.input.selectAll() } else forceActiveFocus() }
    function yes() { const x = o, t = inp.text; o = null; win.calm(); if (x && x.f) x.f(x.input === undefined ? undefined : t.trim()) }
    function close() { o = null; win.calm() }
    Keys.onReturnPressed: yes()
    Keys.onEnterPressed: yes()
    Keys.onEscapePressed: close()
    MouseArea { anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.AllButtons; onClicked: a.close(); onWheel: e => e.accepted = true }
    Card { anchors.centerIn: parent; width: 400; height: c.height + 36
        Column { id: c; x: 18; y: 18; width: parent.width - 36; spacing: 12
            Txt { width: parent.width; wrapMode: Text.Wrap; text: a.o ? a.o.title : ""; font { pixelSize: 17; weight: Font.DemiBold } }
            Txt { visible: text !== ""; width: parent.width; wrapMode: Text.Wrap; color: Theme.colorTextSecondary; text: a.o && a.o.text || "" }
            Field { id: inp; visible: !!a.o && a.o.input !== undefined; width: parent.width; placeholder: a.o && a.o.placeholder || ""; onEnter: a.yes(); input.Keys.onEscapePressed: a.close() }
            Row { anchors.right: parent.right; spacing: 8
                Btn { text: qsTr("Abbrechen"); onHit: a.close() }
                Btn { visible: !!a.o && !!a.o.no; text: a.o && a.o.no ? a.o.no.n : ""; kind: "danger"; onHit: { const f = a.o.no.f; a.o = null; f() } }
                Btn { text: a.o ? a.o.yes : ""; kind: a.o && a.o.danger ? "danger" : "primary"; onHit: a.yes() } } } }
}

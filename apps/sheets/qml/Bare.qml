// Eingabe ohne Rahmen für die Bausteinreihen
import QtQuick
import Nocta.Design
Item {
    id: e
    property string placeholder
    property alias text: t.text
    property alias input: t
    property real room: 120
    signal changed()
    signal enter()
    signal back()
    signal came()
    signal gone()
    implicitWidth: Math.max(62, Math.min(room, Math.max(t.contentWidth, ph.implicitWidth) + 14)); implicitHeight: 22
    TextInput {
        id: t
        x: 5; width: parent.width - 8; height: parent.height; clip: true; verticalAlignment: TextInput.AlignVCenter
        color: Theme.colorTextPrimary; font { family: Theme.fontFamily; pixelSize: 13 } selectByMouse: true; activeFocusOnTab: true; selectionColor: Qt.alpha(Theme.colorAccent, 0.45)
        Accessible.name: e.placeholder
        onTextEdited: e.changed()
        onActiveFocusChanged: activeFocus ? e.came() : e.gone()
        Keys.onReturnPressed: e.enter()
        Keys.onEnterPressed: e.enter()
        Keys.onEscapePressed: { Doc.top.closePop(); focus = false }
        Keys.onPressed: k => {
            if (k.key === Qt.Key_Backspace && text === "") { e.back(); k.accepted = true }
            else if (k.key === Qt.Key_Down && Doc.top.hintMove(1) || k.key === Qt.Key_Up && Doc.top.hintMove(-1)) k.accepted = true
        }
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.RightButton; cursorShape: Qt.IBeamCursor; onClicked: { t.forceActiveFocus(); Doc.top.editMenu(t) } }
        TapHandler { onTapped: e.came() }
    }
    Txt { id: ph; objectName: "ph"; visible: t.text === "" && t.preeditText === ""; text: e.placeholder; color: "#c08fa4a9"; x: 5; width: parent.width - 6; height: parent.height; elide: Text.ElideRight }
}

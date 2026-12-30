// Eingabezeile, die nicht zum Bogen gehört: Suche, Schaden, Dialoge
import QtQuick
import Nocta.Design
Rectangle {
    id: f
    property alias text: t.text
    property alias input: t
    property string placeholder
    property bool center
    property real size: 13
    property bool bold
    property bool bare
    signal edited()
    signal enter(bool ctrl, bool shift)
    signal move(int by)
    signal came()
    signal esc()
    implicitWidth: 100; implicitHeight: Math.round(size * 1.42) + 12; radius: 8
    color: t.activeFocus ? "#b8101920" : bare ? (hh.hovered ? "#0fffffff" : "transparent") : hh.hovered ? "#1fffffff" : "#13ffffff"
    border { width: 1; color: t.activeFocus ? Theme.colorFocusRing : "transparent" }
    HoverHandler { id: hh }
    function focusIt() { t.forceActiveFocus(); t.selectAll() }
    TextInput {
        id: t
        anchors { fill: parent; leftMargin: 8; rightMargin: 8 } clip: true; verticalAlignment: TextInput.AlignVCenter; horizontalAlignment: f.center ? TextInput.AlignHCenter : TextInput.AlignLeft
        color: Theme.colorTextPrimary; selectionColor: Qt.alpha(Theme.colorAccent, 0.45); selectedTextColor: color; selectByMouse: true; activeFocusOnTab: true
        font { family: Theme.fontFamily; pixelSize: f.size; weight: f.bold ? Font.DemiBold : Font.Normal }
        Accessible.name: f.placeholder
        onTextEdited: f.edited()
        onActiveFocusChanged: if (activeFocus) f.came(); else deselect()
        Keys.onPressed: e => {
            if (e.key === Qt.Key_Return || e.key === Qt.Key_Enter) f.enter(!!(e.modifiers & Qt.ControlModifier), !!(e.modifiers & Qt.ShiftModifier))
            else if (e.key === Qt.Key_Down) f.move(1)
            else if (e.key === Qt.Key_Up) f.move(-1)
            else if (e.key === Qt.Key_Escape) { f.esc(); focus = false }
            else return
            e.accepted = true
        }
    }
    Txt { objectName: "ph"; visible: t.text === "" && t.preeditText === ""; text: f.placeholder; color: "#c08fa4a9"; font: t.font; anchors { fill: parent; leftMargin: 8; rightMargin: 8 } horizontalAlignment: f.center ? Text.AlignHCenter : Text.AlignLeft; elide: Text.ElideRight }
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.RightButton; cursorShape: Qt.IBeamCursor; onClicked: { t.forceActiveFocus(); Doc.top.editMenu(t) } }
}

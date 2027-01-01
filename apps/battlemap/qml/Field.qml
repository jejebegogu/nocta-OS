// Eingabezeile: übernimmt mit Enter oder beim Verlassen; enter(text) nur bei Enter
import QtQuick
import Nocta.Design
Item {
    id: f
    property string label
    property string value
    property string placeholder
    property string tip
    property bool center
    property bool keep                // Text nach Enter stehen lassen
    property alias input: t
    property alias text: t.text
    signal done(string text)
    signal enter(string text)
    implicitWidth: 80; implicitHeight: (label ? 16 : 0) + 30
    onValueChanged: if (!t.activeFocus) t.text = value
    Component.onCompleted: t.text = value
    function send() { if (t.text !== f.value) f.done(t.text) }
    Txt { visible: f.label !== ""; text: f.label; font.pixelSize: 11; color: Theme.colorTextTertiary; x: 2; height: 15; width: parent.width; elide: Text.ElideRight }
    Rectangle {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom } height: 30; radius: Theme.radiusSm
        color: t.activeFocus ? "#b8101920" : h.hovered ? "#1fffffff" : "#13ffffff"
        border { width: 1; color: t.activeFocus ? Theme.colorFocusRing : "transparent" }
        HoverHandler { id: h; cursorShape: Qt.IBeamCursor }
        TextInput {
            id: t
            anchors { fill: parent; leftMargin: 8; rightMargin: 8 } verticalAlignment: TextInput.AlignVCenter; clip: true
            horizontalAlignment: f.center ? TextInput.AlignHCenter : TextInput.AlignLeft
            color: Theme.colorTextPrimary; selectionColor: Qt.alpha(Theme.colorAccent, 0.45); selectedTextColor: color; selectByMouse: true
            font { family: Theme.fontFamily; pixelSize: 13 }
            Accessible.name: f.label || f.placeholder
            onActiveFocusChanged: { if (activeFocus) selectAll(); else { f.send(); deselect(); text = Qt.binding(() => f.value); text = f.value } }
            Keys.onReturnPressed: go()
            Keys.onEnterPressed: go()
            Keys.onEscapePressed: { text = f.value; win.calm() }
            function go() { const x = text; f.send(); f.enter(x); win.calm() }
        }
        Txt { visible: t.text === "" && t.preeditText === ""; text: f.placeholder; color: Theme.colorTextTertiary; anchors { fill: parent; leftMargin: 8; rightMargin: 8 } elide: Text.ElideRight; horizontalAlignment: t.horizontalAlignment }
    }
    Tip { on: h.hovered && !t.activeFocus; text: f.tip }
}

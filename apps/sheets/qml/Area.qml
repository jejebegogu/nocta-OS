// Mehrzeiliger Text, wächst mit dem Inhalt
import QtQuick
import Nocta.Design
import "Model.js" as M
Item {
    id: f
    property string path
    property string label
    property string placeholder
    property real least: 52
    property bool mono
    property alias input: t
    readonly property string value: String(Doc.v(path))
    implicitWidth: 100; implicitHeight: box.y + box.height
    onValueChanged: if (t.text !== value) t.text = value
    Component.onCompleted: t.text = value
    Txt { id: lab; visible: f.label !== ""; text: f.label; font.pixelSize: 11; font.weight: Font.Medium; color: "#b4c6ca"; x: 2; height: visible ? 17 : 0 }
    Rectangle {
        id: box
        y: lab.height; width: f.width; height: Math.max(f.least, t.contentHeight + (f.mono ? 28 : 13)); radius: 8
        color: t.activeFocus ? "#b8101920" : hh.hovered ? "#1fffffff" : "#13ffffff"
        border { width: 1; color: t.activeFocus ? Theme.colorFocusRing : "transparent" }
        Behavior on color { ColorAnimation { duration: Theme.durationHover } }
        HoverHandler { id: hh }
        MouseArea { anchors.fill: parent; cursorShape: Qt.IBeamCursor; onClicked: { t.forceActiveFocus(); t.cursorPosition = t.length } }
        TextEdit {
            id: t
            anchors { fill: parent; leftMargin: f.mono ? 14 : 8; rightMargin: f.mono ? 14 : 8; topMargin: f.mono ? 14 : 6; bottomMargin: 6 }
            color: Theme.colorTextPrimary; selectionColor: Qt.alpha(Theme.colorAccent, 0.45); selectedTextColor: color
            font { family: f.mono ? Theme.fontFamilyMono : Theme.fontFamily; pixelSize: 13 }
            wrapMode: TextEdit.Wrap; textFormat: TextEdit.PlainText; selectByMouse: true; activeFocusOnTab: true
            Accessible.name: f.label || f.placeholder
            property bool typed: false
            onTextChanged: if (activeFocus && text !== f.value) M.type(f.path, text)
            onActiveFocusChanged: if (!activeFocus) deselect(); else if (Doc.page) Doc.page.keep(f)
            onCursorRectangleChanged: if (activeFocus && Doc.page) Doc.page.keepLine(t, cursorRectangle)
            Keys.onEscapePressed: focus = false
            Keys.onPressed: e => { if (e.matches(StandardKey.Paste) && f.mono && Doc.top.pastePicture()) e.accepted = true }
            Keys.onTabPressed: nextItemInFocusChain(true).forceActiveFocus()
            Keys.onBacktabPressed: nextItemInFocusChain(false).forceActiveFocus()
            Txt { objectName: "ph"; visible: t.text === "" && t.preeditText === ""; text: f.placeholder; color: "#c08fa4a9"; font: t.font; width: parent.width; wrapMode: Text.Wrap; lineHeight: f.mono ? 1.4 : 1 }
        }
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.RightButton; cursorShape: Qt.IBeamCursor; onClicked: { t.forceActiveFocus(); Doc.top.editMenu(t) } }
        Node { node: { Doc.srev; return Doc.open && f.path !== "text" ? M.nodeOf(f.path) : "" } path: f.path; near: hh.hovered || t.activeFocus; linkable: !/\.#/.test(f.path) }
    }
}

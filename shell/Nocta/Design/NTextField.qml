// Einzeiliges Textfeld auf eingelassenem Glas; committed(text) bei Enter oder Fokusverlust,
// wenn sich der Text geändert hat.
import QtQuick
import QtQuick.Templates as T

T.TextField {
    id: f
    property string committedText: ""
    signal committed(string text)
    text: committedText
    onCommittedTextChanged: if (!activeFocus) text = committedText
    onEditingFinished: if (text !== committedText) committed(text)
    implicitWidth: 220; implicitHeight: 30
    leftPadding: 12; rightPadding: 12
    verticalAlignment: TextInput.AlignVCenter
    color: Theme.colorTextPrimary
    selectionColor: Theme.colorAccentSubtle
    placeholderTextColor: Theme.colorTextTertiary
    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    selectByMouse: true
    // Templates zeichnen den Platzhalter nicht selbst
    Text {
        x: f.leftPadding; y: f.topPadding
        width: f.width - f.leftPadding - f.rightPadding; height: f.height - f.topPadding - f.bottomPadding
        verticalAlignment: Text.AlignVCenter; elide: Text.ElideRight
        text: f.placeholderText; color: f.placeholderTextColor; font: f.font
        visible: f.text === "" && f.preeditText === ""
    }
    background: Rectangle {
        radius: Theme.radiusMd
        color: f.activeFocus ? Theme.colorSurfaceSunken : Qt.rgba(1, 1, 1, f.hovered ? 0.09 : 0.06)
        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        border.width: f.activeFocus ? 2 : 1
        border.color: f.activeFocus ? Theme.colorFocusRing : Theme.colorEdgeLightSoft
        opacity: f.enabled ? 1 : 0.45
    }
}

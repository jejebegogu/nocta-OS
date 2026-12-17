// Beschriftetes Eingabefeld mit Hinweis- bzw. Fehlerzeile darunter.
import QtQuick
import Nocta.Design

Column {
    id: fld
    property string label
    property string hint
    property string error
    property alias text: input.text
    property alias placeholder: input.placeholderText
    property alias password: input.passwordMode
    property alias input: input
    spacing: Theme.spacingXs
    Text { text: fld.label; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold }
    NTextField {
        id: input
        property bool passwordMode: false
        width: fld.width
        implicitHeight: 34
        echoMode: passwordMode ? TextInput.Password : TextInput.Normal
    }
    Text {
        width: fld.width; wrapMode: Text.Wrap
        text: fld.error !== "" ? fld.error : fld.hint
        visible: text !== ""
        color: fld.error !== "" ? Theme.colorDanger : Theme.colorTextTertiary
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
    }
}

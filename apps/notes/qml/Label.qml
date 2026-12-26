import QtQuick
import Nocta.Design

Text {
    property bool dim: false
    color: dim ? Theme.colorTextTertiary : Theme.colorTextPrimary
    font.family: Theme.fontFamily
    font.pixelSize: dim ? Theme.fontSizeCaption + 1 : Theme.fontSizeBody
    elide: Text.ElideRight
}

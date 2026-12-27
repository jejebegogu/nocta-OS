// Name unter dem Symbol: zwei Zeilen, dann „…“. Mit open klappt er ganz aus und liegt über den
// Nachbarn; die Kachel zeichnet dafür ihren Hintergrund bis nameBottom (D-195).
import QtQuick
import Nocta.Design

Text {
    property bool open: false
    property bool strong: false
    horizontalAlignment: Text.AlignHCenter
    textFormat: Text.PlainText
    wrapMode: Text.WrapAnywhere; elide: open ? Text.ElideNone : Text.ElideRight
    maximumLineCount: open ? 99 : 2
    color: Theme.colorTextPrimary
    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: strong ? Font.DemiBold : Font.Medium
}

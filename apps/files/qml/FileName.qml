// Name unter dem Symbol: zwei Zeilen, dann „…“. Mit open klappt er ganz aus und liegt über den
// Nachbarn; die Kachel zeichnet dafür ihren Hintergrund bis nameBottom (D-195).
import QtQuick
import Nocta.Design

Text {
    property bool open: false
    property bool strong: false
    property bool row: false             // Liste: eine Zeile, gekürzt in der Mitte, damit Datum und Endung stehen bleiben
    horizontalAlignment: row ? Text.AlignLeft : Text.AlignHCenter
    textFormat: Text.PlainText
    wrapMode: row ? Text.NoWrap : Text.WrapAnywhere; elide: row ? Text.ElideMiddle : open ? Text.ElideNone : Text.ElideRight
    maximumLineCount: row ? 1 : open ? 99 : 2
    color: Theme.colorTextPrimary
    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: strong ? Font.DemiBold : Font.Medium
}

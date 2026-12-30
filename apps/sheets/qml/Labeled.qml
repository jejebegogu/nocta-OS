import QtQuick
import Nocta.Design
Column {
    property string label
    spacing: 3
    Txt { text: parent.label; font.pixelSize: 11; font.weight: Font.Medium; color: "#b4c6ca"; x: 2 }
}

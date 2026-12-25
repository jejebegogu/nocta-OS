// Regler für ein Scrolltempo (Compositor, scroll.rs): 25 bis 300 %, gespeichert beim Loslassen
import QtQuick
import Nocta.Design

Row {
    id: r
    property real speed: 1
    property string name
    signal picked(real v)
    spacing: 12
    NSlider {
        id: sl
        anchors.verticalCenter: parent.verticalCenter
        implicitWidth: 160
        from: 0.25; to: 3; stepSize: 0.05
        value: r.speed
        onPressedChanged: if (!pressed) r.picked(Math.round(value * 100) / 100)
        Accessible.name: r.name
    }
    Text { anchors.verticalCenter: parent.verticalCenter; width: 44; horizontalAlignment: Text.AlignRight; text: Math.round(sl.value * 100) + " %"; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
}

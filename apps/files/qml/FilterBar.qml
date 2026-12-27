// Aktive Filter über dem Raster (D-201): was gerade gilt, wie viel verborgen ist, und mit einem Klick
// alles wieder zeigen.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

Rectangle {
    id: bar
    required property var view
    Layout.fillWidth: true; Layout.preferredHeight: view.filtered ? 38 : 0
    Behavior on Layout.preferredHeight { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    visible: Layout.preferredHeight > 0; clip: true
    color: Qt.rgba(Theme.colorAccent.r, Theme.colorAccent.g, Theme.colorAccent.b, 0.10)
    Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.colorDivider }
    NGlyph { id: g; x: Theme.spacingMd; anchors.verticalCenter: parent.verticalCenter; width: 16; height: 16; name: "filter"; color: Theme.colorAccent }
    Text {
        anchors { left: g.right; leftMargin: 8; right: all.left; rightMargin: 12; verticalCenter: parent.verticalCenter }
        elide: Text.ElideRight; textFormat: Text.PlainText
        text: qsTr("%1 von %2 sichtbar").arg(bar.view.count).arg(bar.view.total) + " · "
            + [bar.view.text ? qsTr("Name enthält „%1“").arg(bar.view.text) : "", bar.view.type ? bar.view.typeLabel() : "",
               bar.view.age ? qsTr("Neu oder geändert: %1").arg(bar.view.ageLabel()) : ""].filter(t => t).join(" · ")
        color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.Medium
    }
    Rectangle {
        id: all
        anchors { right: parent.right; rightMargin: Theme.spacingMd; verticalCenter: parent.verticalCenter }
        width: at.implicitWidth + 24; height: 26; radius: 13
        color: am.containsMouse ? Theme.colorAccentHover : Theme.colorAccent
        Text { id: at; anchors.centerIn: parent; text: qsTr("Alles zeigen"); color: Theme.colorTextOnAccent; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.DemiBold }
        MouseArea { id: am; anchors.fill: parent; hoverEnabled: true; onClicked: bar.view.clearFilter() }
        Accessible.role: Accessible.Button; Accessible.name: at.text
    }
}

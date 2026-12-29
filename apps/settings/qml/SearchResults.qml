// Suchergebnisse der Einstellungen (D-097): je Treffer Titel, darunter Seite und Untertitel.
// Klick oder Enter springt hin; die Auswahl wandert mit den Pfeiltasten im Suchfeld.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

Flickable {
    id: f
    property string query
    property var results: []
    property int selected: 0
    signal chosen(int index)
    clip: true
    contentHeight: col.implicitHeight + 2 * Theme.spacingXl
    onSelectedChanged: {
        const it = rep.itemAt(selected)
        if (!it) return
        const y = it.y + Theme.spacingXl
        if (y < contentY) contentY = y - Theme.spacingSm
        else if (y + it.height > contentY + height) contentY = y + it.height - height + Theme.spacingSm
    }

    ColumnLayout {
        id: col
        x: Theme.spacingXl; y: Theme.spacingXl
        width: f.width - 2 * Theme.spacingXl
        spacing: Theme.spacingSm

        Text {
            text: f.results.length ? qsTr("Suchergebnisse") : qsTr("Nichts gefunden")
            color: Theme.colorTextPrimary
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeHeadline; font.weight: Font.DemiBold
        }
        Text {
            visible: !f.results.length
            Layout.fillWidth: true; wrapMode: Text.Wrap
            text: qsTr("Zu „") + f.query.trim() + qsTr("“ gibt es keine Einstellung. Versuch ein anderes Wort, z. B. „WLAN“, „Lautstärke“ oder „Maus“.")
            color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
        }

        Repeater {
            id: rep
            model: f.results
            delegate: Rectangle {
                id: hit
                required property var modelData
                required property int index
                readonly property bool sel: index === f.selected
                readonly property bool hov: ma.containsMouse
                Layout.fillWidth: true
                implicitHeight: texts.implicitHeight + 2 * Theme.spacingSm + 4
                radius: Theme.radiusMd
                color: sel ? Theme.colorStateSelected : hov ? Theme.colorSheen : Qt.rgba(1, 1, 1, 0.03)
                border.width: 1; border.color: sel ? Theme.colorEdgeLight : Theme.colorEdgeLightSoft
                Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                // Treffer gleiten gestaffelt ein
                opacity: 0
                transform: Translate { id: shift; y: 6 }
                Component.onCompleted: appear.start()
                SequentialAnimation {
                    id: appear
                    PauseAnimation { duration: Math.min(hit.index, 8) * 18 * Theme.motionFactor }
                    ParallelAnimation {
                        NumberAnimation { target: hit; property: "opacity"; to: 1; duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
                        NumberAnimation { target: shift; property: "y"; to: 0; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
                    }
                }
                Rectangle { // Glyph wie in der Seitenleiste: Seite = gefüllt, Zeile = dezent
                    id: chip
                    x: Theme.spacingMd; anchors.verticalCenter: parent.verticalCenter
                    width: 24; height: 24; radius: Theme.radiusSm
                    color: hit.modelData.isPage ? Theme.colorAccent : Qt.rgba(1, 1, 1, 0.07)
                    NGlyph {
                        anchors.centerIn: parent; width: 16; height: 16
                        name: hit.modelData.isPage ? "gear" : "search"
                        color: hit.modelData.isPage ? Theme.colorTextOnAccent : Theme.colorTextSecondary
                    }
                }
                Column {
                    id: texts
                    anchors.left: chip.right; anchors.leftMargin: Theme.spacingMd
                    anchors.right: parent.right; anchors.rightMargin: Theme.spacingMd
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 2
                    Text {
                        width: parent.width; elide: Text.ElideRight
                        text: hit.modelData.title; color: Theme.colorTextPrimary
                        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
                    }
                    Text {
                        width: parent.width; elide: Text.ElideRight
                        text: hit.modelData.isPage ? (hit.modelData.where || qsTr("Seite")) : hit.modelData.where + (hit.modelData.sub && hit.modelData.sub !== qsTr(hit.modelData.page) ? " · " + hit.modelData.sub : "")
                        color: Theme.colorTextTertiary
                        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                    }
                }
                MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: f.chosen(hit.index) }
            }
        }
    }
}

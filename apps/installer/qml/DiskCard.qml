// Eine Festplatte zur Auswahl: Name, Größe, Belegungsbalken mit den vorhandenen Partitionen.
// Die Platte mit dem laufenden System ist gesperrt (das Backend lehnt sie ohnehin ab).
import QtQuick
import Nocta.Design

Rectangle {
    id: card
    property var disk: ({})
    property bool selected: false
    signal picked()
    readonly property bool locked: !!disk.system
    readonly property var parts: disk.partitions || []
    readonly property var palette: [Theme.colorAccent, Theme.colorGlowCoral, Theme.colorGlowSun, Theme.colorInfo, Theme.colorGlowLagoon]
    function size(b) {
        const gb = b / 1e9
        return gb >= 1000 ? (gb / 1000).toLocaleString(Qt.locale(), "f", 1) + qsTr(" TB")
             : gb >= 10 ? Math.round(gb) + qsTr(" GB") : gb.toLocaleString(Qt.locale(), "f", 1) + qsTr(" GB")
    }
    function partName(p) { return p.label || p.fstype || p.path.replace("/dev/", "") }

    implicitHeight: col.implicitHeight + 2 * Theme.spacingLg
    radius: Theme.radiusLg
    color: selected ? Qt.rgba(0.16, 0.62, 0.56, 0.16) : ma.containsMouse && !locked ? Qt.rgba(1, 1, 1, 0.07) : Qt.rgba(0, 0, 0, 0.14)
    border.width: selected ? 2 : 1
    border.color: selected ? Theme.colorAccent : Theme.colorEdgeLightSoft
    opacity: locked ? 0.55 : 1
    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    Behavior on border.color { ColorAnimation { duration: Theme.durationFast } }

    Column {
        id: col
        x: Theme.spacingLg; y: Theme.spacingLg; width: parent.width - 2 * Theme.spacingLg
        spacing: Theme.spacingSm
        Row {
            width: parent.width; spacing: Theme.spacingMd
            NGlyph { name: "drive"; width: 22; height: 22; color: card.selected ? Theme.colorAccent : Theme.colorTextSecondary; anchors.verticalCenter: parent.verticalCenter }
            Column {
                width: parent.width - 22 - sizeT.width - 2 * Theme.spacingMd
                Text { width: parent.width; elide: Text.ElideRight; text: card.disk.model || card.disk.path; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg; font.weight: Font.DemiBold }
                Text {
                    text: card.disk.path + (card.disk.removable ? qsTr(" · Wechseldatenträger") : "")
                          + (card.locked ? qsTr(" · Hier läuft Nocta gerade, nicht wählbar") : "")
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                }
            }
            Text { id: sizeT; text: card.size(card.disk.size || 0); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg; anchors.verticalCenter: parent.verticalCenter }
        }
        // Belegungsbalken
        Rectangle {
            width: parent.width; height: 8; radius: 4; color: Theme.colorSurfaceSunken; clip: true
            Row {
                Repeater {
                    model: card.parts
                    delegate: Rectangle {
                        required property var modelData
                        required property int index
                        width: Math.max(3, (card.width - 2 * Theme.spacingLg) * modelData.size / Math.max(1, card.disk.size))
                        height: 8
                        color: card.palette[index % card.palette.length]
                        opacity: 0.85
                        Rectangle { anchors.right: parent.right; width: 1; height: parent.height; color: Theme.colorBackground; opacity: 0.6 }
                    }
                }
            }
        }
        // Legende
        Flow {
            width: parent.width; spacing: Theme.spacingLg
            Repeater {
                model: card.parts
                delegate: Row {
                    required property var modelData
                    required property int index
                    spacing: Theme.spacingXs
                    Rectangle { width: 8; height: 8; radius: 4; anchors.verticalCenter: parent.verticalCenter; color: card.palette[index % card.palette.length] }
                    Text {
                        text: card.partName(modelData) + (modelData.label && modelData.fstype ? " (" + modelData.fstype + ")" : "") + " · " + card.size(modelData.size)
                        color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                    }
                }
            }
            Text {
                visible: card.parts.length === 0
                text: qsTr("Leer, keine Partitionen")
                color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
            }
        }
    }
    MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; enabled: !card.locked; cursorShape: Qt.PointingHandCursor; onClicked: card.picked() }
}

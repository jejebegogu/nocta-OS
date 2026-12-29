// Eine Einstellungszeile: optional App-Icon links (`icon`: absoluter Pfad oder Name im Icon-Theme, der braucht den
// Bildlieferanten „appicon“ der App, apps/shared/iconprovider.h), Titel, optional Untertitel, rechts ein Steuerelement.
import QtQuick
import QtQuick.Layouts

Item {
    id: r
    property string title
    property string subtitle: ""
    property bool divider: true
    property string icon: ""
    default property alias control: slot.data
    Layout.fillWidth: true
    implicitHeight: Math.max(48, texts.implicitHeight + 20)
    Image {
        id: ic
        visible: r.icon !== "" && status === Image.Ready && implicitWidth > 1
        anchors.left: parent.left; anchors.leftMargin: Theme.spacingLg
        anchors.verticalCenter: parent.verticalCenter
        width: 24; height: 24; sourceSize: Qt.size(48, 48)
        source: r.icon === "" ? "" : r.icon.startsWith("/") ? "file://" + r.icon : "image://appicon/" + r.icon
        smooth: true; mipmap: true
    }
    // Ohne passendes Icon eine Monogramm-Kachel (Farbe fest aus dem Titel wie im Dock),
    // damit alle App-Zeilen bündig bleiben
    Rectangle {
        id: mono
        visible: r.icon !== "" && !ic.visible
        anchors.fill: ic; radius: 6
        readonly property int hash: { let h = 0; for (let i = 0; i < r.title.length; i++) h = (h * 31 + r.title.charCodeAt(i)) >>> 0; return h; }
        readonly property color base: [Theme.colorGlowLagoon, Theme.colorGlowCoral, Theme.colorGlowSun, Theme.colorInfo][Math.abs(hash | 0) % 4]
        gradient: Gradient {
            GradientStop { position: 0; color: Qt.lighter(mono.base, 1.18) }
            GradientStop { position: 1; color: Qt.darker(mono.base, 1.18) }
        }
        border.width: 1; border.color: Theme.colorEdgeLightSoft
        Text {
            anchors.centerIn: parent; text: r.title.charAt(0).toUpperCase(); color: Theme.colorTextPrimary
            font.family: Theme.fontFamily; font.pixelSize: 12; font.weight: Font.DemiBold
        }
    }
    ColumnLayout {
        id: texts
        anchors.left: r.icon !== "" ? ic.right : parent.left; anchors.leftMargin: r.icon !== "" ? 12 : Theme.spacingLg
        anchors.right: slot.left; anchors.rightMargin: Theme.spacingLg
        anchors.verticalCenter: parent.verticalCenter
        spacing: 2
        Text {
            text: r.title; color: Theme.colorTextPrimary; elide: Text.ElideRight; Layout.fillWidth: true
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.Medium
        }
        Text {
            visible: r.subtitle !== ""; text: r.subtitle; color: Theme.colorTextTertiary
            wrapMode: Text.Wrap; Layout.fillWidth: true
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
        }
    }
    Item {
        id: slot
        anchors.right: parent.right; anchors.rightMargin: Theme.spacingLg
        anchors.verticalCenter: parent.verticalCenter
        width: childrenRect.width; height: childrenRect.height
    }
    Rectangle {
        visible: r.divider
        anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
        anchors.leftMargin: Theme.spacingLg
        height: 1; color: Theme.colorBorder
    }
}

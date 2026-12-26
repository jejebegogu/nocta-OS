// Touchpad (Compositor, touchpad.rs, scroll.rs): Scrollrichtung invertieren, beide Richtungen als bewegte
// Abbildung und ein Testfeld, das die echten Scroll-Ereignisse zeigt.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

NGroup {
    id: page
    property bool inverted: false
    property bool active: false
    signal picked(bool on)
    property bool gestures: false // Gesten mit mehreren Fingern, ab Werk aus
    signal gesturesPicked(bool on)
    property bool tap: true // Tippen klickt
    signal tapPicked(bool on)
    title: qsTr("Touchpad")

    NRow {
        title: qsTr("Tippen zum Klicken")
        subtitle: qsTr("Einmal tippen klickt, mit zwei Fingern ist es ein Rechtsklick.")
        NSwitch {
            objectName: "tapSwitch"
            checked: page.tap
            onToggled: page.tapPicked(checked)
            Accessible.name: qsTr("Tippen zum Klicken")
        }
    }

    NRow {
        title: qsTr("Touchpad-Gesten")
        subtitle: qsTr("Drei Finger zur Seite wechseln das Fenster, drei Finger hoch zeigen alle Fenster. Mit zwei Fingern zoomst du in Apps, die das können.")
        NSwitch {
            objectName: "gesturesSwitch"
            checked: page.gestures
            onToggled: page.gesturesPicked(checked)
            Accessible.name: qsTr("Touchpad-Gesten")
        }
    }

    NRow {
        title: qsTr("Scrollrichtung invertieren")
        subtitle: qsTr("Dreht um, wohin die Seite beim Wischen mit zwei Fingern wandert. Das Mausrad bleibt, wie es ist.")
        NSwitch {
            checked: page.inverted
            onToggled: page.picked(checked)
            Accessible.name: qsTr("Scrollrichtung invertieren")
        }
    }

    // Abbildung: links das Touchpad mit zwei Fingern, rechts die Seite. In beiden Karten wischen
    // die Finger gleich, nur die Seite wandert anders.
    Item {
        id: demo
        Layout.fillWidth: true
        implicitHeight: cards.implicitHeight + 2 * Theme.spacingLg
        // 0 … 1: Finger unten … oben. Ohne Animationen steht das Bild in der Mitte, die Pfeile bleiben.
        property real swipe: 0.5
        property real touch: 1
        readonly property bool moving: page.active && Theme.motionFactor > 0
        onMovingChanged: if (!moving) { swipe = 0.5; touch = 1 }
        SequentialAnimation {
            running: demo.moving; loops: Animation.Infinite
            PropertyAction { target: demo; property: "swipe"; value: 0 }
            NumberAnimation { target: demo; property: "touch"; from: 0; to: 1; duration: Theme.durationNormal }
            NumberAnimation { target: demo; property: "swipe"; from: 0; to: 1; duration: Theme.durationSlow * 4; easing.type: Easing.InOutCubic }
            PauseAnimation { duration: Theme.durationSlow }
            NumberAnimation { target: demo; property: "touch"; to: 0; duration: Theme.durationNormal }
            PauseAnimation { duration: Theme.durationSlow * 2 }
        }
        RowLayout {
            id: cards
            x: Theme.spacingLg; y: Theme.spacingLg
            width: parent.width - 2 * Theme.spacingLg
            spacing: Theme.spacingMd
            Repeater {
                model: [{ on: false, name: qsTr("Normal"), text: qsTr("Finger hoch, Seite runter") },
                        { on: true, name: qsTr("Invertiert"), text: qsTr("Finger hoch, Seite hoch") }]
                delegate: Rectangle {
                    id: card
                    required property var modelData
                    readonly property bool sel: page.inverted === modelData.on
                    Layout.fillWidth: true; Layout.preferredWidth: 1
                    implicitHeight: pic.height + texts.height + 3 * Theme.spacingMd
                    radius: Theme.radiusMd
                    color: sel ? Theme.colorAccentSubtle : ma.containsMouse ? Theme.colorStateHover : "transparent"
                    border.width: 1; border.color: sel ? Theme.colorAccent : Theme.colorBorder
                    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                    Row {
                        id: pic
                        anchors.horizontalCenter: parent.horizontalCenter; y: Theme.spacingMd
                        spacing: Theme.spacingXs
                        ScrollArrow { up: true; color: Theme.colorTextPrimary; anchors.verticalCenter: parent.verticalCenter }
                        Rectangle { // Touchpad
                            width: 60; height: 76; radius: Theme.radiusSm
                            color: Theme.colorSurfaceSunken
                            border.width: 1; border.color: Theme.colorBorderStrong
                            Repeater {
                                model: 2
                                Rectangle { // Finger
                                    required property int index
                                    width: 14; height: 14; radius: 7
                                    x: 14 + index * 18; y: 50 - 38 * demo.swipe - index * 4 + 2
                                    color: Theme.colorTextPrimary
                                    opacity: 0.2 + 0.8 * demo.touch
                                }
                            }
                        }
                        Item { width: Theme.spacingSm; height: 1 }
                        Rectangle { // Seite in einem Fenster
                            width: 60; height: 76; radius: Theme.radiusSm
                            color: Theme.colorSurfaceSunken
                            border.width: 1; border.color: Theme.colorBorderStrong
                            Item {
                                anchors.fill: parent; anchors.margins: 2
                                clip: true
                                Column {
                                    x: 7; spacing: 6
                                    y: -44 + (card.modelData.on ? 19 - 38 * demo.swipe : 38 * demo.swipe - 19)
                                    Repeater {
                                        model: 11
                                        Rectangle {
                                            required property int index
                                            width: index % 4 === 3 ? 26 : 42; height: 8; radius: 3
                                            color: index === 5 ? Theme.colorAccent : Theme.colorTextTertiary
                                            opacity: index === 5 ? 1 : 0.5
                                        }
                                    }
                                }
                            }
                        }
                        ScrollArrow { up: card.modelData.on; color: Theme.colorAccent; anchors.verticalCenter: parent.verticalCenter }
                    }
                    Column {
                        id: texts
                        anchors.top: pic.bottom; anchors.topMargin: Theme.spacingMd
                        x: Theme.spacingSm; width: parent.width - 2 * Theme.spacingSm
                        spacing: 2
                        Text {
                            width: parent.width; horizontalAlignment: Text.AlignHCenter
                            text: card.modelData.name; color: Theme.colorTextPrimary
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
                        }
                        Text {
                            width: parent.width; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.Wrap
                            text: card.modelData.text; color: Theme.colorTextSecondary
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                        }
                    }
                    MouseArea {
                        id: ma
                        anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                        onClicked: if (!card.sel) page.picked(card.modelData.on)
                    }
                }
            }
        }
        Rectangle {
            anchors.bottom: parent.bottom; x: Theme.spacingLg
            width: parent.width - Theme.spacingLg; height: 1; color: Theme.colorBorder
        }
    }

    // Testfeld: endlose Seite. Nimmt alles Scrollen an, damit die Einstellungen darunter stehen bleiben.
    Item {
        Layout.fillWidth: true
        implicitHeight: 176 + 2 * Theme.spacingLg
        Rectangle {
            id: field
            objectName: "scrollTest"
            x: Theme.spacingLg; y: Theme.spacingLg
            width: parent.width - 2 * Theme.spacingLg; height: 176
            radius: Theme.radiusMd
            color: Theme.colorSurfaceSunken
            border.width: 1; border.color: area.containsMouse ? Theme.colorAccent : Theme.colorBorderStrong
            property real offset: 0
            property int dir: 0 // Seite wandert: -1 hoch, 1 runter, 0 steht
            readonly property int step: 44
            Item {
                anchors.fill: parent; anchors.margins: 1
                clip: true
                Repeater {
                    model: 6
                    Item {
                        required property int index
                        readonly property int first: Math.floor(field.offset / field.step)
                        readonly property int nr: first + index
                        width: parent.width; height: field.step
                        y: nr * field.step - field.offset
                        Rectangle {
                            x: Theme.spacingMd; anchors.verticalCenter: parent.verticalCenter
                            width: 28; height: 28; radius: Theme.radiusSm
                            color: [Theme.colorGlowLagoon, Theme.colorGlowCoral, Theme.colorGlowSun][((parent.nr % 3) + 3) % 3]
                        }
                        Text {
                            x: Theme.spacingMd + 40; anchors.verticalCenter: parent.verticalCenter
                            text: qsTr("Zeile ") + (((parent.nr % 100) + 100) % 100 + 1); color: Theme.colorTextSecondary
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                        }
                    }
                }
            }
            Column {
                anchors.right: parent.right; anchors.rightMargin: Theme.spacingLg; anchors.verticalCenter: parent.verticalCenter
                width: Math.min(200, parent.width - 140)
                spacing: Theme.spacingSm
                ScrollArrow {
                    anchors.horizontalCenter: parent.horizontalCenter
                    visible: field.dir !== 0; up: field.dir < 0; color: Theme.colorAccent
                }
                Text {
                    width: parent.width; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.Wrap
                    text: field.dir < 0 ? qsTr("Seite wandert hoch") : field.dir > 0 ? qsTr("Seite wandert runter") : qsTr("Testfeld: hier mit zwei Fingern wischen")
                    color: field.dir ? Theme.colorTextPrimary : Theme.colorTextSecondary
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.Medium
                }
            }
            MouseArea {
                id: area
                anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.NoButton
                onWheel: (w) => {
                    w.accepted = true
                    // Touchpad: Pixel; Mausrad: 120 je Raste
                    const d = w.pixelDelta.y !== 0 ? w.pixelDelta.y : w.angleDelta.y / 120 * field.step
                    if (d === 0) return
                    field.offset -= d
                    field.dir = d < 0 ? -1 : 1
                    rest.restart()
                }
            }
            Timer { id: rest; interval: 1200; onTriggered: field.dir = 0 }
        }
    }

    component ScrollArrow: Canvas {
        property bool up: true
        property color color
        width: 16; height: 52
        rotation: up ? 0 : 180
        onColorChanged: requestPaint()
        onPaint: {
            const c = getContext("2d"); c.reset()
            c.strokeStyle = color; c.lineWidth = 2.5; c.lineCap = "round"; c.lineJoin = "round"
            c.moveTo(8, 48); c.lineTo(8, 4); c.moveTo(3, 10); c.lineTo(8, 4); c.lineTo(13, 10); c.stroke()
        }
    }
}

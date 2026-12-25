// Installieren-Knopf des App-Centers: verwandelt sich beim Installieren in einen Fortschrittsbalken
// mit dem echten Fortschritt, wird am Ende zu einem Haken, der kurz hochspringt, und danach zu
// „Öffnen“ (schwebt beim Darüberfahren) und einem Drei-Punkte-Knopf für das App-Menü.
import QtQuick
import Nocta.Design

Item {
    id: b
    property bool working: false        // Installation bzw. Entfernen läuft
    property bool installed: false      // App ist installiert (Wahrheit aus der Quelle)
    property real progress: -1          // 0..1, < 0 = unbekannt
    property string stage: ""           // z. B. „Wird geladen“
    property bool canOpen: true         // installiert, aber ohne Desktop-Eintrag: nur „Installiert“
    property bool busyElsewhere: false  // andere Transaktion läuft: Knopf gedimmt
    property string installLabel: qsTr("Installieren")
    property bool hasMenu: true         // Drei-Punkte-Knopf (ohne Einträge ausgeblendet)
    signal install()
    signal open()
    signal menu(Item anchor)

    // Ablauf: idle → working → done (Haken, kurz) → installed
    property bool armed: false
    property bool justDone: false
    readonly property string phase: working ? "working" : justDone ? "done" : installed ? "installed" : "idle"
    function settle() { if (armed && !working && installed) { armed = false; justDone = true; doneTimer.restart(); jump.restart() } else if (!working) armed = false }
    onWorkingChanged: if (working) armed = true; else Qt.callLater(settle)
    onInstalledChanged: Qt.callLater(settle)
    Timer { id: doneTimer; interval: 1150; onTriggered: b.justDone = false }

    readonly property real idleW: label.implicitWidth + 36
    implicitHeight: 34
    implicitWidth: phase === "working" ? 176 : phase === "done" ? 34 : phase === "installed" ? openPill.width + (b.hasMenu ? 8 + 34 : 0) : idleW
    Behavior on implicitWidth { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }

    // Der verwandelbare Körper: Pille → Balken → Kreis
    Rectangle {
        id: morph
        anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
        height: 34
        width: b.phase === "working" ? 176 : b.phase === "done" ? 34 : b.idleW
        radius: height / 2
        visible: opacity > 0
        opacity: b.phase === "installed" ? 0 : (b.busyElsewhere && b.phase === "idle" ? 0.4 : 1)
        scale: im.pressed ? 0.95 : (b.phase === "idle" && im.containsMouse ? 1.03 : 1)
        color: b.phase === "working" ? Theme.colorSurfaceSunken : (b.phase === "idle" && im.containsMouse ? Theme.colorAccentHover : Theme.colorAccent)
        border.width: b.phase === "working" ? 1 : 0; border.color: Theme.colorBorder
        Behavior on width { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
        Behavior on color { ColorAnimation { duration: Theme.durationFast; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Behavior on opacity { NumberAnimation { duration: Theme.durationFast; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Behavior on scale { NumberAnimation { duration: Theme.durationPress; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
        transform: Translate { id: hop; y: 0 }

        // echter Fortschritt; unbekannt: Lichtstreifen läuft hin und her
        Item {
            anchors.fill: parent; anchors.margins: 3
            visible: b.phase === "working"
            clip: true
            Rectangle {
                id: fill
                height: parent.height; radius: height / 2
                width: b.progress < 0 ? parent.width * 0.32 : Math.max(height, parent.width * Math.min(1, b.progress))
                gradient: Gradient {
                    orientation: Gradient.Horizontal
                    GradientStop { position: 0; color: Qt.darker(Theme.colorAccent, 1.15) }
                    GradientStop { position: 1; color: Theme.colorAccent }
                }
                Behavior on width { enabled: b.progress >= 0; NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                SequentialAnimation on x {
                    running: b.phase === "working" && b.progress < 0 && Theme.motionFactor > 0; loops: Animation.Infinite
                    NumberAnimation { from: 0; to: 176 * 0.62; duration: 800 * Theme.motionFactor; easing.type: Easing.InOutSine }
                    NumberAnimation { from: 176 * 0.62; to: 0; duration: 800 * Theme.motionFactor; easing.type: Easing.InOutSine }
                }
                onVisibleChanged: x = 0
            }
        }
        Text {
            id: label
            anchors.centerIn: parent
            text: b.installLabel
            opacity: b.phase === "idle" ? 1 : 0
            color: Theme.colorTextOnAccent; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
            Behavior on opacity { NumberAnimation { duration: Theme.durationHover } }
        }
        Text { // Fortschritt als Text über dem Balken
            anchors.centerIn: parent
            opacity: b.phase === "working" ? 1 : 0
            text: (b.stage || qsTr("Bitte warten")) + (b.progress >= 0 ? "  " + Math.round(b.progress * 100) + " %" : " …")
            color: Theme.colorTextPrimary; style: Text.Raised; styleColor: Qt.rgba(0, 0, 0, 0.35)
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.DemiBold
            Behavior on opacity { NumberAnimation { duration: Theme.durationHover } }
        }
        NGlyph {
            id: tick
            anchors.centerIn: parent; width: 20; height: 20
            name: "check"; color: Theme.colorTextOnAccent
            opacity: b.phase === "done" ? 1 : 0
            scale: 0
        }
        MouseArea {
            id: im; anchors.fill: parent; hoverEnabled: true
            enabled: b.phase === "idle" && !b.busyElsewhere
            cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
            onClicked: b.install()
        }
    }

    // Haken springt: Kreis hüpft hoch, Haken federt über
    SequentialAnimation {
        id: jump
        ParallelAnimation {
            NumberAnimation { target: hop; property: "y"; from: 0; to: -7; duration: 140 * Theme.motionFactor; easing.type: Easing.OutQuad }
            NumberAnimation { target: tick; property: "scale"; from: 0; to: 1.3; duration: 180 * Theme.motionFactor; easing.type: Easing.OutBack }
        }
        ParallelAnimation {
            NumberAnimation { target: hop; property: "y"; to: 0; duration: 260 * Theme.motionFactor; easing.type: Easing.OutBounce }
            NumberAnimation { target: tick; property: "scale"; to: 1; duration: 240 * Theme.motionFactor; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
        }
    }

    // Installiert: „Öffnen“ und Drei-Punkte-Menü
    Row {
        id: done
        anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
        spacing: 8
        visible: opacity > 0
        opacity: b.phase === "installed" ? 1 : 0
        scale: b.phase === "installed" ? 1 : 0.9
        Behavior on opacity { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Behavior on scale { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }

        Item {
            id: openPill
            width: ot.implicitWidth + 36; height: 34
            readonly property bool hov: om.containsMouse && b.canOpen
            // weicher Schatten erst beim Schweben
            Rectangle {
                anchors.fill: body; anchors.topMargin: 5; anchors.leftMargin: 2; anchors.rightMargin: 2; anchors.bottomMargin: -3
                radius: body.radius; color: Theme.colorBelly
                opacity: openPill.hov ? 1 : 0
                Behavior on opacity { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
            }
            Rectangle {
                id: body
                width: parent.width; height: parent.height; radius: height / 2
                y: openPill.hov ? -2 : 0
                scale: om.pressed ? 0.94 : 1
                color: Qt.rgba(1, 1, 1, b.canOpen ? 0.08 : 0.04)
                border.width: 1; border.color: openPill.hov ? Theme.colorEdgeLight : Theme.colorBorder
                Behavior on y { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                Behavior on scale { NumberAnimation { duration: Theme.durationPress; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                // Füllung wächst von links (DESIGN.md: gerichtete Füllungen). Eine eigene Pille mit
                // gleichem Radius statt eines großen Kreises: clip schneidet nur rechteckig zu, der
                // Kreis füllte sonst die Ecken außerhalb der Rundung (eckiger Rand beim Überfahren).
                Rectangle {
                    height: parent.height; radius: body.radius
                    width: openPill.hov ? parent.width : parent.height
                    color: Theme.colorAccentSubtle
                    opacity: openPill.hov ? 1 : 0
                    Behavior on width { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    Behavior on opacity { NumberAnimation { duration: Theme.durationNormal } }
                }
                Text {
                    id: ot; anchors.centerIn: parent
                    text: b.canOpen ? qsTr("Öffnen") : qsTr("Installiert")
                    color: openPill.hov ? Theme.colorAccent : (b.canOpen ? Theme.colorTextPrimary : Theme.colorTextSecondary)
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
                    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                }
            }
            MouseArea { id: om; anchors.fill: parent; hoverEnabled: true; enabled: b.canOpen; cursorShape: Qt.PointingHandCursor; onClicked: b.open() }
        }
        Rectangle {
            id: more
            visible: b.hasMenu
            width: 34; height: 34; radius: 17
            color: mm.containsMouse || mm.pressed ? Theme.colorStateHover : "transparent"
            border.width: 1; border.color: mm.containsMouse ? Theme.colorBorder : "transparent"
            scale: mm.pressed ? 0.9 : 1
            Behavior on color { ColorAnimation { duration: Theme.durationHover } }
            Behavior on scale { NumberAnimation { duration: Theme.durationPress; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
            NGlyph { anchors.centerIn: parent; width: 18; height: 18; name: "more"; color: mm.containsMouse ? Theme.colorTextPrimary : Theme.colorTextSecondary }
            Accessible.role: Accessible.Button; Accessible.name: qsTr("Weitere Aktionen")
            MouseArea { id: mm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: b.menu(more) }
        }
    }
}

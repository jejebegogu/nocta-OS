// Animationen: Tempo für alles, „Bewegung reduzieren“ (alles aus) und einzelne Bereiche aus.
// Gespeichert über nocta-ctl in ~/.config/nocta/motion; Compositor, Shell und Nocta-Apps lesen
// die Datei und übernehmen Änderungen sofort (nocta-design::motion, apps/shared/motion.h).
import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Nocta.Design

ColumnLayout {
    id: page
    readonly property var m: win.st.motion || null
    readonly property bool allOff: !!page.m && page.m.all_off
    spacing: 16

    // Vorschau: eine Perle gleitet hin und her, mit dem eingestellten Tempo
    Rectangle {
        Layout.fillWidth: true; Layout.preferredHeight: 96
        radius: Theme.radiusXl; color: Theme.colorSurfaceRaised
        border.width: 1; border.color: Theme.colorEdgeLight
        clip: true
        Rectangle { // Spur
            id: track
            anchors.verticalCenter: parent.verticalCenter
            x: 32; width: parent.width - 64; height: 4; radius: 2; color: Theme.colorSurfaceSunken
        }
        Rectangle {
            id: bead
            property bool atEnd: false
            width: 32; height: 32; radius: 16
            anchors.verticalCenter: parent.verticalCenter
            x: atEnd ? track.x + track.width - width : track.x
            color: Theme.colorAccent
            border.width: 1; border.color: Theme.colorEdgeLight
            Behavior on x { NumberAnimation { duration: Theme.durationOpen * 2; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
            Rectangle { anchors.fill: parent; anchors.margins: 6; radius: width / 2; color: Qt.rgba(1, 1, 1, 0.35) }
        }
        Timer { interval: 1400; running: page.visible && win.visible; repeat: true; triggeredOnStart: true; onTriggered: bead.atEnd = !bead.atEnd }
        Text {
            anchors.right: parent.right; anchors.top: parent.top; anchors.margins: Theme.spacingMd
            text: page.allOff ? qsTr("Bewegung aus") : qsTr("Vorschau")
            color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold
            font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
        }
    }

    NGroup {
        title: qsTr("Tempo")
        Layout.fillWidth: true
        NRow {
            visible: !page.m
            title: qsTr("Nicht verfügbar")
            subtitle: qsTr("nocta-ctl antwortet nicht.")
            divider: false
        }
        NRow {
            visible: !!page.m
            title: qsTr("Geschwindigkeit")
            subtitle: page.allOff ? qsTr("Gilt wieder, sobald Bewegung an ist.") : qsTr("Für alle Animationen in Nocta: Fenster, Dock, Apps.")
            Row {
                spacing: 12
                opacity: page.allOff ? 0.45 : 1
                Text { anchors.verticalCenter: parent.verticalCenter; text: qsTr("Langsamer"); color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
                NSlider {
                    id: speed
                    anchors.verticalCenter: parent.verticalCenter
                    implicitWidth: 200
                    from: 0.5; to: 3; stepSize: 0.25; snapMode: T.Slider.SnapAlways
                    enabled: !page.allOff
                    value: page.m ? page.m.speed : 1
                    onPressedChanged: if (!pressed) ctl.set("motion_speed", value.toString())
                    Accessible.name: qsTr("Tempo der Animationen")
                }
                Text { anchors.verticalCenter: parent.verticalCenter; text: qsTr("Schneller"); color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
                Text {
                    anchors.verticalCenter: parent.verticalCenter; width: 44; horizontalAlignment: Text.AlignRight
                    text: speed.value.toFixed(2).replace(/\.?0+$/, "").replace(".", Qt.locale().decimalPoint) + "×"
                    color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
                }
            }
        }
        NRow {
            visible: !!page.m
            title: qsTr("Bewegung reduzieren")
            subtitle: qsTr("Schaltet alle Animationen aus. Zustände wechseln dann sofort.")
            divider: false
            NSwitch { checked: page.allOff; onToggled: ctl.set("motion_all", checked ? "off" : "on") }
        }
    }

    NGroup {
        title: qsTr("Einzelne Animationen")
        visible: !!page.m
        Layout.fillWidth: true
        Repeater {
            model: page.m ? page.m.areas : []
            delegate: NRow {
                required property var modelData
                required property int index
                title: modelData.name
                divider: index < page.m.areas.length - 1
                opacity: page.allOff ? 0.45 : 1
                NSwitch {
                    enabled: !page.allOff
                    checked: page.m.off.indexOf(modelData.key) < 0
                    onToggled: { ctl.run(["set", "motion_area", modelData.key, checked ? "on" : "off"]); ctl.refresh() }
                }
            }
        }
    }
}

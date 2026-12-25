// Aufgabenverwaltung: Auslastung oben, Prozessliste darunter. Beenden nur nach Bestätigung
// (SIGTERM, danach optional „Sofort beenden“ mit SIGKILL).
import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Nocta.Design

Window {
    id: win
    width: 900; height: 640
    minimumWidth: 620; minimumHeight: 440
    visible: true
    title: qsTr("Aufgabenverwaltung")
    color: "transparent"

    property var all: []
    property var cpuHist: []
    property var memHist: []
    property string sortKey: "cpu"
    property bool sortDesc: true
    property int selPid: -1
    property var confirm: null       // {pid, name, stage: "ask" | "wait" | "stuck"}
    property string message: ""

    function gb(b) { return (b / 1073741824).toLocaleString(Qt.locale(), "f", 1) + qsTr(" GB") }
    function mb(b) { return b >= 1073741824 ? gb(b) : (b / 1048576).toLocaleString(Qt.locale(), "f", b < 10485760 ? 1 : 0) + qsTr(" MB") }
    function pct(v) { return (v * 100).toLocaleString(Qt.locale(), "f", v < 0.1 && v > 0 ? 1 : 0) + " %" }

    readonly property var rows: {
        const q = search.text.toLowerCase()
        let r = all.filter(p => (allUsers.checked || p.own) && !p.kernel && (!q || p.name.toLowerCase().includes(q) || String(p.pid) === q))
        const k = sortKey, d = sortDesc ? -1 : 1
        r.sort((a, b) => (k === "name" ? a.name.localeCompare(b.name) : a[k] - b[k]) * d || a.pid - b.pid)
        return r
    }
    readonly property var selected: rows.find(p => p.pid === selPid) || null

    function tick() {
        all = procs.refresh()
        cpuHist = cpuHist.concat([procs.cpu]).slice(-60)
        memHist = memHist.concat([procs.memTotal ? procs.memUsed / procs.memTotal : 0]).slice(-60)
        if (confirm && confirm.stage === "wait" && !procs.alive(confirm.pid)) { confirm = null; selPid = -1 }
    }
    Component.onCompleted: tick()
    Timer { interval: 1000; running: true; repeat: true; onTriggered: win.tick() }
    Timer { id: stuckTimer; interval: 3000; onTriggered: if (win.confirm && win.confirm.stage === "wait" && procs.alive(win.confirm.pid)) win.confirm = Object.assign({}, win.confirm, { stage: "stuck" }) }
    Timer { id: msgTimer; interval: 4000; onTriggered: win.message = "" }

    function ask() { if (selected) confirm = { pid: selected.pid, name: selected.name, stage: "ask" } }
    function doStop(force) {
        const err = procs.stop(confirm.pid, force)
        if (err) { message = err; msgTimer.restart(); confirm = null; return }
        confirm = Object.assign({}, confirm, { stage: "wait" }); stuckTimer.restart()
    }

    Shortcut { sequence: "Ctrl+F"; onActivated: search.forceActiveFocus() }
    Shortcut { sequence: "Ctrl+Q"; onActivated: Qt.quit() }
    Shortcut { sequence: "Delete"; enabled: !win.confirm; onActivated: win.ask() }
    Shortcut { sequences: ["Return", "Enter"]; enabled: !!win.confirm && win.confirm.stage !== "wait"; onActivated: win.doStop(win.confirm.stage === "stuck") }
    Shortcut { sequence: "Escape"; enabled: !!win.confirm; onActivated: win.confirm = null }

    ColumnLayout {
        anchors.fill: parent; anchors.margins: Theme.spacingXl
        spacing: Theme.spacingLg

        // Auslastung
        RowLayout {
            Layout.fillWidth: true; spacing: Theme.spacingLg
            Repeater {
                model: 2 // fest: ein wechselndes Modell baut die Karten während des Layouts neu (Absturz in Qt 6.4)
                delegate: Rectangle {
                    required property int index
                    readonly property var modelData: index === 0
                        ? { title: qsTr("Prozessor"), value: win.pct(procs.cpu), sub: procs.cores + qsTr(" Threads"), hist: win.cpuHist, col: Theme.colorAccent }
                        : { title: qsTr("Arbeitsspeicher"), value: win.gb(procs.memUsed), sub: qsTr("von ") + win.gb(procs.memTotal), hist: win.memHist, col: Theme.colorGlowCoral }
                    Layout.fillWidth: true; Layout.preferredHeight: 132; radius: Theme.radiusLg
                    color: Qt.rgba(0, 0, 0, 0.16); border.width: 1; border.color: Theme.colorEdgeLightSoft
                    clip: true
                    Column {
                        x: Theme.spacingLg; y: Theme.spacingMd; spacing: 2
                        Text { text: modelData.title; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold; font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6 }
                        Row {
                            spacing: 8
                            Text { text: modelData.value; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeHeadline; font.weight: Font.DemiBold }
                            Text { anchors.baseline: parent.children[0].baseline; text: modelData.sub; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                        }
                    }
                    Graph { anchors.left: parent.left; anchors.right: parent.right; anchors.bottom: parent.bottom; height: 62; values: modelData.hist; color: modelData.col }
                }
            }
        }

        // Werkzeugleiste
        RowLayout {
            Layout.fillWidth: true; spacing: Theme.spacingMd
            Rectangle {
                Layout.preferredWidth: 240; Layout.preferredHeight: 30; radius: 15
                color: Theme.colorSurfaceSunken; opacity: 0.9
                border.width: search.activeFocus ? 1.5 : 1; border.color: search.activeFocus ? Theme.colorFocusRing : Theme.colorBorder
                NGlyph { id: sg; x: 10; anchors.verticalCenter: parent.verticalCenter; width: 14; height: 14; name: "search"; color: Theme.colorTextTertiary }
                TextInput {
                    id: search
                    anchors.left: sg.right; anchors.leftMargin: 8; anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
                    color: Theme.colorTextPrimary; clip: true; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                    Accessible.name: qsTr("Prozesse suchen")
                    Keys.onEscapePressed: text = ""
                    Text { visible: !parent.text; text: qsTr("Prozess suchen"); color: Theme.colorTextTertiary; font: parent.font }
                }
            }
            Text { text: win.rows.length + qsTr(" Prozesse"); color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
            Item { Layout.fillWidth: true }
            Text { text: qsTr("Alle Benutzer"); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
            NSwitch { id: allUsers; Accessible.name: qsTr("Prozesse aller Benutzer anzeigen") }
            Rectangle { // Beenden
                Layout.preferredWidth: stopText.implicitWidth + 28; Layout.preferredHeight: 30; radius: 15
                enabled: !!win.selected
                opacity: enabled ? 1 : 0.4
                color: sm.containsMouse && enabled ? Qt.rgba(1, 0.6, 0.5, 0.28) : Qt.rgba(1, 0.6, 0.5, 0.16)
                Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                border.width: 1; border.color: Qt.rgba(1, 0.6, 0.5, 0.45)
                Accessible.role: Accessible.Button; Accessible.name: qsTr("Prozess beenden")
                Text { id: stopText; anchors.centerIn: parent; text: qsTr("Beenden"); color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                MouseArea { id: sm; anchors.fill: parent; hoverEnabled: true; onClicked: win.ask() }
            }
        }

        // Liste
        Rectangle {
            Layout.fillWidth: true; Layout.fillHeight: true; radius: Theme.radiusLg
            color: Qt.rgba(0, 0, 0, 0.16); border.width: 1; border.color: Theme.colorEdgeLightSoft
            clip: true
            readonly property var cols: [ { k: "name", t: qsTr("Name"), w: -1 }, { k: "cpu", t: qsTr("Prozessor"), w: 150 }, { k: "mem", t: qsTr("Speicher"), w: 110 }, { k: "pid", t: qsTr("PID"), w: 80 } ]
            Row { // Kopf
                id: head
                x: Theme.spacingLg; width: parent.width - 2 * Theme.spacingLg; height: 34
                Repeater {
                    model: parent.parent.cols
                    delegate: Item {
                        required property var modelData
                        width: modelData.w > 0 ? modelData.w : head.width - 340; height: 34
                        Row {
                            anchors.verticalCenter: parent.verticalCenter; anchors.right: modelData.w > 0 ? parent.right : undefined; spacing: 4
                            Text { text: modelData.t; color: win.sortKey === modelData.k ? Theme.colorTextPrimary : Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.DemiBold }
                            NGlyph { visible: win.sortKey === modelData.k; width: 12; height: 12; anchors.verticalCenter: parent.verticalCenter; name: "up"; rotation: win.sortDesc ? 180 : 0; color: Theme.colorAccent }
                        }
                        MouseArea { anchors.fill: parent; onClicked: { if (win.sortKey === modelData.k) win.sortDesc = !win.sortDesc; else { win.sortKey = modelData.k; win.sortDesc = modelData.k !== "name" && modelData.k !== "pid" } } }
                    }
                }
            }
            Rectangle { y: 34; width: parent.width; height: 1; color: Theme.colorDivider }
            ListView {
                id: list
                y: 35; width: parent.width; height: parent.height - 35
                clip: true; model: win.rows; focus: true
                Accessible.role: Accessible.List; Accessible.name: qsTr("Prozesse")
                Keys.onUpPressed: { const i = win.rows.findIndex(p => p.pid === win.selPid); if (i > 0) { win.selPid = win.rows[i - 1].pid; positionViewAtIndex(i - 1, ListView.Contain) } }
                Keys.onDownPressed: { const i = win.rows.findIndex(p => p.pid === win.selPid); if (i < win.rows.length - 1) { win.selPid = win.rows[i + 1].pid; positionViewAtIndex(i + 1, ListView.Contain) } }
                delegate: Rectangle {
                    required property var modelData
                    readonly property bool sel: modelData.pid === win.selPid
                    width: list.width; height: 34
                    color: sel ? Theme.colorStateSelected : (rm.containsMouse ? Theme.colorStateHover : "transparent")
                    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    Row {
                        x: Theme.spacingLg; width: parent.width - 2 * Theme.spacingLg; height: parent.height
                        Item {
                            width: parent.width - 340; height: parent.height
                            Rectangle {
                                id: chip; width: 22; height: 22; radius: 6; anchors.verticalCenter: parent.verticalCenter
                                color: pic.visible ? "transparent" : (modelData.own ? Qt.rgba(0.37, 0.91, 0.82, 0.18) : Qt.rgba(1, 1, 1, 0.07))
                                // Echtes App-Icon, sonst der Anfangsbuchstabe
                                Image {
                                    id: pic; anchors.fill: parent; sourceSize: Qt.size(44, 44); smooth: true; mipmap: true
                                    source: "image://appicon/" + modelData.name
                                    visible: status === Image.Ready && implicitWidth > 1
                                }
                                Text { visible: !pic.visible; anchors.centerIn: parent; text: modelData.name.charAt(0).toUpperCase(); color: modelData.own ? Theme.colorAccent : Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: 11; font.weight: Font.Bold }
                            }
                            Text {
                                anchors.left: chip.right; anchors.leftMargin: 10; anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
                                text: modelData.name + (modelData.own ? "" : "  ·  " + modelData.user); elide: Text.ElideRight
                                color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: sel ? Font.DemiBold : Font.Medium
                                Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            }
                        }
                        Item {
                            width: 150; height: parent.height
                            Rectangle { // Balken
                                anchors.right: cpuT.left; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter
                                width: 60; height: 4; radius: 2; color: Qt.rgba(1, 1, 1, 0.06)
                                Rectangle {
                                    width: Math.min(1, modelData.cpu) * parent.width; height: 4; radius: 2; color: modelData.cpu > 0.5 ? Theme.colorWarning : Theme.colorAccent
                                    Behavior on width { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                                }
                            }
                            Text { id: cpuT; anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; width: 52; horizontalAlignment: Text.AlignRight; text: win.pct(modelData.cpu); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                        }
                        Text { width: 110; height: parent.height; verticalAlignment: Text.AlignVCenter; horizontalAlignment: Text.AlignRight; text: win.mb(modelData.mem); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                        Text { width: 80; height: parent.height; verticalAlignment: Text.AlignVCenter; horizontalAlignment: Text.AlignRight; text: modelData.pid; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                    }
                    MouseArea { id: rm; anchors.fill: parent; hoverEnabled: true; onClicked: { list.forceActiveFocus(); win.selPid = modelData.pid } onDoubleClicked: win.ask() }
                }
            }
        }
        Text { visible: win.message !== ""; text: win.message; color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
    }

    // Bestätigung
    Rectangle {
        id: scrim
        anchors.fill: parent; visible: opacity > 0; color: Qt.rgba(0, 0, 0, 0.35)
        opacity: win.confirm ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: win.confirm ? Theme.durationHover : Theme.durationClose; easing.type: Easing.BezierSpline; easing.bezierCurve: win.confirm ? Theme.easeOut : Theme.easeAccelerate } }
        MouseArea { anchors.fill: parent }
        Rectangle {
            scale: win.confirm ? 1 : 0.94
            Behavior on scale { NumberAnimation { duration: win.confirm ? Theme.durationOpen : Theme.durationClose; easing.type: Easing.BezierSpline; easing.bezierCurve: win.confirm ? Theme.easeSpring : Theme.easeAccelerate } }
            anchors.centerIn: parent; width: 380; height: dc.implicitHeight + 40; radius: Theme.radiusXl
            color: "#F21E2B35"; border.width: 1; border.color: Theme.colorEdgeLight
            Rectangle { z: -1; anchors.fill: parent; anchors.margins: -6; anchors.topMargin: 4; radius: parent.radius + 6; color: Qt.rgba(0, 0, 0, 0.3) }
            ColumnLayout {
                id: dc; x: 20; y: 20; width: parent.width - 40; spacing: 10
                Text {
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: !win.confirm ? "" : win.confirm.stage === "stuck" ? qsTr("„") + win.confirm.name + qsTr("“ reagiert nicht") : qsTr("„%1“ beenden?").arg(win.confirm.name)
                    color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold
                }
                Text {
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: !win.confirm ? "" : win.confirm.stage === "ask" ? qsTr("Nicht gespeicherte Daten in diesem Programm können verloren gehen.")
                        : win.confirm.stage === "wait" ? qsTr("Warte auf das Programm …")
                        : qsTr("Sofort beenden erzwingt das Ende ohne Rückfrage an das Programm.")
                    color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                }
                RowLayout {
                    Layout.fillWidth: true; Layout.topMargin: 8; spacing: 8
                    Item { Layout.fillWidth: true }
                    component DlgButton: Rectangle {
                        id: btn
                        property string label
                        property bool danger: false
                        signal activated()
                        width: bt.implicitWidth + 32; height: 32; radius: 16
                        color: danger ? (bm.containsMouse ? "#FFB3A0" : Theme.colorDanger) : (bm.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.06))
                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        border.width: danger ? 0 : 1; border.color: Theme.colorBorder
                        Accessible.role: Accessible.Button; Accessible.name: label
                        Text { id: bt; anchors.centerIn: parent; text: btn.label; color: btn.danger ? Theme.colorTextOnDanger : Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                        MouseArea { id: bm; anchors.fill: parent; hoverEnabled: true; onClicked: btn.activated() }
                    }
                    DlgButton { label: qsTr("Abbrechen"); onActivated: win.confirm = null }
                    DlgButton {
                        visible: !!win.confirm && win.confirm.stage !== "wait"
                        danger: true
                        label: win.confirm && win.confirm.stage === "stuck" ? qsTr("Sofort beenden") : qsTr("Beenden")
                        onActivated: win.doStop(win.confirm.stage === "stuck")
                    }
                }
            }
        }
    }
}

// Seite „Boot-Manager“ (D-110): Vorschau des Menüs vor dem Systemstart (Anklicken wählt das
// Standard-System), darunter die Einstellungen aus nocta-sysconf (EFI-Variablen).
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    spacing: Theme.spacingLg

    readonly property var byKey: {
        const m = {};
        for (const s of sysconf.settings) if (s.key.startsWith("boot.")) m[s.key] = s;
        return m;
    }
    function val(key, fallback) { const s = byKey[key]; return s ? s.value : fallback }
    readonly property bool supported: !!byKey["boot.graphical"] && byKey["boot.graphical"].supported === true
    readonly property bool failed: supported && byKey["boot.graphical"].failed === true
    readonly property bool graphical: String(val("boot.graphical", "true")) === "true"
    readonly property string mode: val("boot.mode", "timer")
    readonly property string def: val("boot.default", "")
    readonly property string next: val("boot.next", "none")
    // Kacheln: nur Betriebssysteme, weder „Zuletzt gestartet“ noch der sichere Modus
    readonly property var systems: (byKey["boot.default"] ? byKey["boot.default"].choices : [])
        .filter(c => c.value !== "@last" && !c.value.startsWith("nocta-"))
    // Andere Systeme lassen sich ausblenden; Nocta und Windows bleiben immer im Menü
    readonly property var others: (byKey["boot.hidden"] && byKey["boot.hidden"].systems) || []
    readonly property var hiddenIds: String(val("boot.hidden", "")).split(",").filter(i => i !== "")
    property string hideError: ""
    function show(id, on) {
        const l = hiddenIds.filter(i => i !== id);
        if (!on) l.push(id);
        sysconf.set("boot.hidden", l.join(","));
    }
    Connections {
        target: sysconf
        function onFinished(key, code, message) {
            if (key === "boot.hidden") page.hideError = code === 0 ? "" : code === 126 ? message : qsTr("Konnte nicht angewendet werden: ") + message;
        }
    }
    function label(key, id) {
        const c = (byKey[key] ? byKey[key].choices : []).find(c => c.value === id);
        return c ? c.label : id;
    }
    readonly property string status: mode === "timer" ? (def === "@last" ? qsTr("Zuletzt gestartetes System") : label("boot.default", def)) + qsTr(" startet in ") + val("boot.timeout", 5) + " s"
                                   : mode === "wait" ? qsTr("Wartet auf deine Auswahl") : qsTr("Wird übersprungen, eine Taste beim Einschalten zeigt das Menü")

    component Note: Rectangle {
        property alias text: t.text
        property color tint: Theme.colorAccent
        default property alias extra: row.data
        Layout.fillWidth: true; radius: Theme.radiusLg
        implicitHeight: row.implicitHeight + 2 * Theme.spacingLg
        color: Qt.rgba(tint.r, tint.g, tint.b, 0.14); border.width: 1; border.color: tint
        RowLayout {
            id: row
            x: Theme.spacingLg; y: Theme.spacingLg; width: parent.width - 2 * Theme.spacingLg; spacing: Theme.spacingLg
            Text {
                id: t
                Layout.fillWidth: true; wrapMode: Text.Wrap; color: Theme.colorTextPrimary
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
            }
        }
    }

    Text {
        visible: sysconf.available && !page.supported
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: qsTr("Dieses System wurde nicht über UEFI gestartet. Der Boot-Manager lässt sich hier nicht einstellen.")
        color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }
    Note {
        visible: page.failed
        tint: Theme.colorDanger
        text: qsTr("Beim letzten Start kam der grafische Boot-Manager nicht hoch, deshalb hat das schlichte Menü übernommen.")
        TextButton { text: qsTr("Nochmal versuchen"); enabled: sysconf.busy.indexOf("boot.graphical") < 0; onClicked: sysconf.set("boot.graphical", "true") }
    }
    Note {
        visible: page.supported && page.next !== "none"
        text: qsTr("Beim nächsten Start kommt einmalig ") + page.label("boot.next", page.next) + "."
        TextButton { text: qsTr("Jetzt neu starten"); primary: true; onClicked: snapshots.reboot() }
    }

    // Vorschau
    Rectangle {
        visible: page.supported
        Layout.fillWidth: true
        implicitHeight: 250; radius: Theme.radiusLg; clip: true
        color: Theme.colorBelly
        border.width: 1; border.color: Theme.colorEdgeLightSoft
        opacity: page.graphical ? 1 : 0.45
        Behavior on opacity { NumberAnimation { duration: Theme.durationNormal } }
        Canvas { // Leuchten wie im echten Menü
            anchors.fill: parent; anchors.margins: 1
            onPaint: {
                const c = getContext("2d"); c.reset();
                c.beginPath(); c.roundedRect(0, 0, width, height, Theme.radiusLg - 1, Theme.radiusLg - 1); c.clip();
                for (const [x, y, r, col] of [[0.22, 0.28, 0.42, Theme.colorGlowLagoon], [0.86, 0.45, 0.36, Theme.colorGlowCoral], [0.42, 0.95, 0.30, Theme.colorGlowSun]]) {
                    const g = c.createRadialGradient(x * width, y * height, 0, x * width, y * height, r * width);
                    g.addColorStop(0, Qt.rgba(col.r, col.g, col.b, 0.5)); g.addColorStop(1, Qt.rgba(col.r, col.g, col.b, 0));
                    c.fillStyle = g; c.fillRect(0, 0, width, height);
                }
            }
        }
        ColumnLayout {
            anchors.centerIn: parent; spacing: Theme.spacingLg
            Text {
                Layout.alignment: Qt.AlignHCenter
                text: qsTr("Womit legen wir los?"); color: Theme.colorTextPrimary
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeHeadline; font.weight: Font.Light
            }
            Row {
                Layout.alignment: Qt.AlignHCenter; spacing: Theme.spacingMd
                Repeater {
                    model: page.systems
                    delegate: Rectangle {
                        id: card
                        required property var modelData
                        readonly property bool sel: page.def === modelData.value
                        readonly property bool win: modelData.value.startsWith("auto-windows")
                        width: 112; height: 112; radius: Theme.radiusLg
                        y: sel ? -3 : 0
                        color: Qt.rgba(1, 1, 1, sel ? 0.14 : ma.containsMouse ? 0.11 : 0.06)
                        border.width: sel || activeFocus ? 2 : 1
                        border.color: sel ? Theme.colorAccent : activeFocus ? Theme.colorFocusRing : Theme.colorEdgeLightSoft
                        activeFocusOnTab: true
                        function pick() { if (!sel && page.graphical) sysconf.set("boot.default", modelData.value) }
                        Keys.onReturnPressed: pick()
                        Keys.onSpacePressed: pick()
                        Behavior on y { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                        Rectangle {
                            id: chip
                            anchors.horizontalCenter: parent.horizontalCenter; y: 18; width: 44; height: 44; radius: Theme.radiusMd
                            color: Qt.rgba(0, 0, 0, 0.35); border.width: 1; border.color: Theme.colorEdgeLightSoft
                            Canvas {
                                anchors.centerIn: parent; width: 26; height: 26
                                onPaint: {
                                    const c = getContext("2d"); c.reset(); c.fillStyle = card.win ? Theme.colorInfo : Theme.colorAccent;
                                    if (card.win) for (const [x, y] of [[2, 2], [13.7, 2], [2, 13.7], [13.7, 13.7]]) c.fillRect(x, y, 10.3, 10.3);
                                    else if (card.modelData.value === "nocta.conf") {
                                        c.beginPath(); c.arc(12, 14, 10, 0, Math.PI * 2); c.fill();
                                        c.globalCompositeOperation = "destination-out"; c.beginPath(); c.arc(17, 9.5, 8.5, 0, Math.PI * 2); c.fill();
                                    } else { c.beginPath(); c.arc(13, 13, 9, 0, Math.PI * 2); c.fill(); }
                                }
                            }
                        }
                        Text {
                            anchors.horizontalCenter: parent.horizontalCenter; y: 76; width: parent.width - 12
                            horizontalAlignment: Text.AlignHCenter; elide: Text.ElideRight
                            text: card.modelData.label; color: Theme.colorTextPrimary
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
                        }
                        MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; onClicked: card.pick() }
                    }
                }
            }
            Text {
                Layout.alignment: Qt.AlignHCenter
                text: page.graphical ? page.status : qsTr("Ausgeschaltet, es kommt das schlichte Textmenü")
                color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
            }
        }
    }

    SysGroup {
        visible: page.supported
        Layout.fillWidth: true
        group: qsTr("Boot-Manager"); title: ""
        // Ein Countdown ohne Timer wäre eine Einstellung ohne Wirkung
        hidden: (page.mode === "timer" ? [] : ["boot.timeout"]).concat(page.graphical ? [] : ["boot.animations"], ["boot.hidden"])
    }
    NGroup {
        visible: page.supported && page.graphical && page.others.length > 0
        Layout.fillWidth: true
        title: qsTr("Im Menü anzeigen")
        Repeater {
            model: page.others
            delegate: NRow {
                id: other
                required property var modelData
                required property int index
                readonly property bool busy: sysconf.busy.indexOf("boot.hidden") >= 0
                title: modelData.label
                subtitle: busy ? qsTr("Wird angewendet …") : page.hideError !== "" ? page.hideError
                    : page.hiddenIds.indexOf(modelData.value) >= 0 ? qsTr("Ausgeblendet. Auf der Platte bleibt alles, wie es ist.") : ""
                divider: index < page.others.length - 1
                NSwitch {
                    enabled: !other.busy
                    checked: page.hiddenIds.indexOf(other.modelData.value) < 0
                    onToggled: page.show(other.modelData.value, checked)
                }
            }
        }
    }
}

// Apps: Standard-Apps je Dateiart und Autostart-Programme (D-081). Daten aus
// `nocta-ctl apps defaults` (mimeapps.list) und `nocta-ctl autostart` (XDG-Autostart);
// nocta-session startet die aktiven Einträge beim Anmelden.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    property bool active: false
    property var defs: null
    property var auto: null
    property string error: ""
    spacing: 16
    function refresh() {
        ctl.runAsync("apps-defaults", ["apps", "defaults"]);
        ctl.runAsync("autostart", ["autostart"]);
    }
    onActiveChanged: if (active) refresh()
    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "apps-defaults") page.defs = r && r.ok ? r : null;
            else if (tag === "autostart") page.auto = r && r.ok ? r : null;
            else if (tag.startsWith("apps-set:") || tag.startsWith("auto-set:")) {
                page.error = r && r.ok ? "" : ((r && r.error) || qsTr("Konnte nicht gespeichert werden"));
                page.refresh();
            }
        }
    }

    // Erklärung oben: worum es auf der Seite geht
    Text {
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: qsTr("Lege fest, welche App eine Datei öffnet, wenn du sie doppelt anklickst, und welche Apps nach dem Anmelden von selbst starten.")
        color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    Text {
        text: qsTr("Öffnen mit")
        color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold
        font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
        leftPadding: Theme.spacingXs
    }
    Text {
        visible: !page.defs
        text: qsTr("Wird geladen …")
        color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }
    // Je Dateiart eine Kachel: Symbol der Art, Name, darunter die gewählte App
    GridLayout {
        id: grid
        visible: !!page.defs
        Layout.fillWidth: true
        columns: width > 760 ? 3 : 2
        columnSpacing: Theme.spacingMd; rowSpacing: Theme.spacingMd
        readonly property var glyphs: ({ browser: "globe", mail: "user", video: "video", music: "audio", image: "image", pdf: "doc", text: "keyboard", archive: "drive", files: "home" })
        Repeater {
            model: page.defs ? page.defs.categories : []
            Rectangle {
                id: card
                required property var modelData
                required property int index
                readonly property var cur: modelData.apps.find(a => a.id === modelData.current) || null
                readonly property bool none: modelData.apps.length === 0
                Layout.fillWidth: true; Layout.preferredWidth: 1
                implicitHeight: 104
                radius: Theme.radiusLg
                color: hov.hovered ? Qt.rgba(1, 1, 1, 0.07) : Qt.rgba(0, 0, 0, 0.16)
                border.width: 1; border.color: hov.hovered ? Theme.colorEdgeLight : Theme.colorEdgeLightSoft
                Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                HoverHandler { id: hov }
                Rectangle { // Art-Symbol in einer Akzentkachel
                    id: kind
                    x: Theme.spacingMd; y: Theme.spacingMd
                    width: 32; height: 32; radius: Theme.radiusMd
                    color: card.none ? Qt.rgba(1, 1, 1, 0.06) : Theme.colorAccentSubtle
                    NGlyph { anchors.centerIn: parent; width: 18; height: 18; name: grid.glyphs[card.modelData.id] || "doc"; color: card.none ? Theme.colorTextTertiary : Theme.colorAccent }
                }
                Text {
                    anchors.left: kind.right; anchors.leftMargin: 10; anchors.right: parent.right; anchors.rightMargin: Theme.spacingMd
                    anchors.verticalCenter: kind.verticalCenter
                    text: card.modelData.name; elide: Text.ElideRight
                    color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
                }
                // Gewählte App bzw. Auswahl
                NSelect {
                    visible: !card.none
                    anchors.left: parent.left; anchors.right: parent.right; anchors.bottom: parent.bottom; anchors.margins: Theme.spacingMd
                    implicitWidth: 0
                    model: {
                        const m = card.modelData.apps.map(a => ({ value: a.id, label: a.name }));
                        const cur = card.modelData.current;
                        if (!cur) m.unshift({ value: "", label: qsTr("Automatisch (erste passende App)") });
                        else if (!m.some(a => a.value === cur)) m.unshift({ value: cur, label: cur.replace(/\.desktop$/, "") });
                        return m;
                    }
                    current: card.modelData.current
                    onPicked: (v) => ctl.runAsync("apps-set:" + card.modelData.id, ["apps", "default", card.modelData.id, v])
                }
                // Keine passende App: Weg ins App-Center statt einer leeren Zeile
                Rectangle {
                    visible: card.none
                    anchors.left: parent.left; anchors.bottom: parent.bottom; anchors.margins: Theme.spacingMd
                    width: ac.implicitWidth + 28; height: 30; radius: 15
                    color: am.containsMouse ? Theme.colorAccentSubtle : Qt.rgba(1, 1, 1, 0.06)
                    border.width: 1; border.color: am.containsMouse ? Theme.colorEdgeLight : Theme.colorBorder
                    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    Text { id: ac; anchors.centerIn: parent; text: qsTr("Keine App · im App-Center suchen"); color: am.containsMouse ? Theme.colorAccent : Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.DemiBold }
                    MouseArea { id: am; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: ctl.launch("nocta-store") }
                }
            }
        }
    }

    NGroup {
        title: qsTr("Beim Anmelden starten")
        Layout.fillWidth: true
        NRow {
            visible: !!page.auto && page.auto.entries.length === 0
            title: qsTr("Noch keine Apps")
            subtitle: qsTr("Wähle unten eine App, die nach dem Anmelden von selbst startet.")
        }
        Repeater {
            model: page.auto ? page.auto.entries : []
            NRow {
                id: autoRow
                required property var modelData
                title: modelData.name
                icon: modelData.icon || modelData.id.replace(/\.desktop$/, "")
                subtitle: modelData.system ? qsTr("Vom System eingerichtet · lässt sich nur abschalten") : (modelData.enabled ? qsTr("Startet nach dem Anmelden") : qsTr("Ausgeschaltet"))
                RowLayout {
                    spacing: 10
                    NSwitch {
                        checked: autoRow.modelData.enabled
                        onToggled: ctl.runAsync("auto-set:" + autoRow.modelData.id, ["autostart", checked ? "on" : "off", autoRow.modelData.id])
                    }
                    // Eigene Einträge lassen sich entfernen; Systemeinträge nur abschalten
                    Rectangle {
                        visible: !autoRow.modelData.system
                        width: 30; height: 30; radius: 15
                        color: rm.containsMouse ? Theme.colorStateHover : "transparent"
                        NGlyph { anchors.centerIn: parent; name: "trash"; width: 16; height: 16; color: Theme.colorDanger }
                        MouseArea {
                            id: rm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                            onClicked: ctl.runAsync("auto-set:" + autoRow.modelData.id, ["autostart", "remove", autoRow.modelData.id])
                        }
                    }
                }
            }
        }
        NRow {
            title: qsTr("App hinzufügen")
            divider: false
            subtitle: page.error
            NSelect {
                model: [{ value: "", label: qsTr("+ App hinzufügen …") }].concat(page.defs ? page.defs.all.filter(a => !page.auto || !page.auto.entries.some(e => e.id === a.id)).map(a => ({ value: a.id, label: a.name })) : [])
                current: ""
                onPicked: (v) => { if (v) ctl.runAsync("auto-set:" + v, ["autostart", "add", v]) }
            }
        }
    }
}

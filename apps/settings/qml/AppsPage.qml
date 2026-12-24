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
                page.error = r && r.ok ? "" : ((r && r.error) || "Konnte nicht gespeichert werden");
                page.refresh();
            }
        }
    }

    NGroup {
        title: "Standard-Apps"
        Layout.fillWidth: true
        NRow {
            visible: !page.defs
            title: "Wird geladen …"
            divider: false
        }
        Repeater {
            model: page.defs ? page.defs.categories : []
            NRow {
                id: catRow
                required property var modelData
                required property int index
                title: modelData.name
                subtitle: modelData.apps.length === 0 ? "Keine passende App installiert" : ""
                divider: index < page.defs.categories.length - 1
                NSelect {
                    visible: catRow.modelData.apps.length > 0
                    // Aktuelle Wahl immer sichtbar, auch ohne Eintrag in der Liste
                    model: {
                        const m = catRow.modelData.apps.map(a => ({ value: a.id, label: a.name }));
                        const cur = catRow.modelData.current;
                        if (!cur) m.unshift({ value: "", label: "Nicht festgelegt" });
                        else if (!m.some(a => a.value === cur)) m.unshift({ value: cur, label: cur.replace(/\.desktop$/, "") });
                        return m;
                    }
                    current: catRow.modelData.current
                    onPicked: (v) => ctl.runAsync("apps-set:" + catRow.modelData.id, ["apps", "default", catRow.modelData.id, v])
                }
            }
        }
    }

    NGroup {
        title: "Beim Anmelden starten"
        Layout.fillWidth: true
        NRow {
            visible: !!page.auto && page.auto.entries.length === 0
            title: "Noch keine Programme"
            subtitle: "Unten eine App wählen, die nach dem Anmelden von selbst startet."
        }
        Repeater {
            model: page.auto ? page.auto.entries : []
            NRow {
                id: autoRow
                required property var modelData
                title: modelData.name
                subtitle: modelData.system ? "Vom System eingerichtet" : ""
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
            title: "App hinzufügen"
            divider: false
            subtitle: page.error
            NSelect {
                model: [{ value: "", label: "App wählen …" }].concat(page.defs ? page.defs.all.filter(a => !page.auto || !page.auto.entries.some(e => e.id === a.id)).map(a => ({ value: a.id, label: a.name })) : [])
                current: ""
                onPicked: (v) => { if (v) ctl.runAsync("auto-set:" + v, ["autostart", "add", v]) }
            }
        }
    }
}

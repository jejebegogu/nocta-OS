// Tastenkürzel (D-085): Nocta-Kürzel umbelegen und eigene anlegen (App öffnen, Befehl,
// Bildschirmfoto, Einstellung, Nocta-Funktion). Aufnahme per Tastendruck, auch als Folge
// (Strg halten und mehrere Tasten tippen). Daten: `nocta-ctl shortcuts` / `shortcuts save`;
// erkannt werden die Kürzel im Compositor.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    property bool active: false
    property var sc: null
    property var apps: []
    property string error: ""
    // Aufnahme: "" (keine), "builtin:<id>" oder "new"
    property string recording: ""
    property var recorded: []
    // Entwurf eines neuen Kürzels
    property bool adding: false
    property string newAction: "app"
    spacing: 16

    readonly property var actionNames: ({
        "app": qsTr("App öffnen"), "command": qsTr("Befehl ausführen"), "screenshot": qsTr("Bildschirmfoto"),
        "screenshot-area": qsTr("Bildschirmfoto eines Bereichs"), "setting": qsTr("Einstellung ändern"), "builtin": qsTr("Nocta-Funktion")
    })

    function refresh() {
        ctl.runAsync("shortcuts", ["shortcuts"]);
        ctl.runAsync("shortcuts-apps", ["apps", "defaults"]);
    }
    onActiveChanged: if (active) refresh()
    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "shortcuts") page.sc = r && r.ok ? r : null;
            else if (tag === "shortcuts-apps") page.apps = r && r.ok ? r.all : [];
            else if (tag === "shortcuts-save") {
                page.error = r && r.ok ? "" : ((r && r.error) || qsTr("Nicht gespeichert"));
                page.refresh();
            }
        }
    }

    // Aktuelle Datei aus dem gelesenen Zustand, verändert durch `change(obj)`, dann speichern
    function save(change) {
        const builtin = {};
        for (const b of page.sc.builtin) if (b.changed) builtin[b.id] = b.keys;
        const custom = page.sc.custom.map(c => ({ keys: c.keys, action: c.action, arg: c.arg }));
        const obj = { custom: custom, builtin: builtin };
        change(obj);
        ctl.runAsync("shortcuts-save", ["shortcuts", "save"], JSON.stringify(obj));
    }

    KeyNames { id: names }
    // Folge kompakt: gleiche Modifikatoren nur beim ersten Schritt zeigen
    function seqChips(keys) {
        const out = [];
        let prevMods = "";
        for (let i = 0; i < keys.length; i++) {
            const parts = keys[i].split("+");
            const mods = parts.slice(0, -1).join("+");
            const c = names.chips(keys[i]);
            out.push(...(mods === prevMods && i > 0 ? c.slice(-1) : c));
            prevMods = mods;
        }
        return out;
    }
    function describe(c) {
        if (c.action === "app") { const a = page.apps.find(x => x.id === c.arg); return qsTr("Öffnet ") + (a ? a.name : c.arg); }
        if (c.action === "command") return qsTr("Führt aus: ") + c.arg;
        if (c.action === "setting") return qsTr("Stellt ein: ") + c.arg;
        if (c.action === "builtin") { const b = page.sc.builtin.find(x => x.id === c.arg); return b ? b.name : c.arg; }
        return page.actionNames[c.action] || c.action;
    }

    function startRecording(what) { page.recorded = []; page.recording = what; catcher.forceActiveFocus() }

    // Fängt Tasten während der Aufnahme (Escape bricht ab)
    Item {
        id: catcher
        width: 0; height: 0
        focus: page.recording !== ""
        Keys.onPressed: (e) => {
            if (page.recording === "") return;
            e.accepted = true;
            if (e.key === Qt.Key_Escape && e.modifiers === Qt.NoModifier) { page.recording = ""; return; }
            const s = names.stepOf(e);
            if (s) page.recorded = page.recorded.concat([s]);
        }
    }

    // Aufnahmeleiste unter einer Zeile
    component Recorder: RowLayout {
        id: rec
        property string what
        signal done(var keys)
        visible: page.recording === what
        Layout.fillWidth: true
        Layout.leftMargin: 16; Layout.rightMargin: 16; Layout.bottomMargin: 12
        spacing: 10
        Rectangle {
            Layout.fillWidth: true; implicitHeight: 34; radius: Theme.radiusMd
            color: Qt.rgba(1, 1, 1, 0.05); border.width: 1; border.color: Theme.colorFocusRing
            KeyChips { anchors.verticalCenter: parent.verticalCenter; x: 10; keys: page.seqChips(page.recorded); live: true }
        }
        ActButton { text: qsTr("Neu"); enabled: page.recorded.length > 0; onClicked: { page.recorded = []; catcher.forceActiveFocus() } }
        ActButton { text: qsTr("Abbrechen"); onClicked: page.recording = "" }
        ActButton { primary: true; text: qsTr("Übernehmen"); enabled: page.recorded.length > 0; onClicked: { const k = page.recorded; page.recording = ""; rec.done(k) } }
    }

    Text {
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: qsTr("Ein Kürzel kann auch eine Folge sein: Strg halten und mehrere Tasten nacheinander tippen, zwischen zwei Tasten höchstens zwei Sekunden. Escape bricht die Aufnahme ab.")
        color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
    }
    Text {
        visible: page.error !== ""
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: page.error; color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    NGroup {
        title: qsTr("Eigene Kürzel")
        Layout.fillWidth: true
        Repeater {
            model: page.sc ? page.sc.custom : []
            NRow {
                id: cRow
                required property var modelData
                required property int index
                title: page.describe(modelData)
                subtitle: modelData.hint || ""
                RowLayout {
                    spacing: 10
                    KeyChips { keys: page.seqChips(cRow.modelData.keys) }
                    Rectangle {
                        width: 30; height: 30; radius: 15
                        color: rm.containsMouse ? Theme.colorStateHover : "transparent"
                        NGlyph { anchors.centerIn: parent; name: "trash"; width: 16; height: 16; color: Theme.colorDanger }
                        MouseArea { id: rm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                            onClicked: page.save(o => o.custom.splice(cRow.index, 1)) }
                    }
                }
            }
        }
        NRow {
            visible: !page.adding
            title: qsTr("Kürzel hinzufügen")
            subtitle: qsTr("App öffnen, Befehl ausführen, Bildschirmfoto, Einstellung ändern …")
            divider: false
            ActButton { primary: true; text: qsTr("Hinzufügen"); onClicked: { page.adding = true; page.newAction = "app"; argField.text = ""; page.startRecording("new") } }
        }
        // Entwurf: Tasten, Aktion, Ziel
        ColumnLayout {
            visible: page.adding
            Layout.fillWidth: true
            Layout.margins: 16
            spacing: 10
            RowLayout {
                spacing: 10
                Text { text: qsTr("Tasten"); Layout.preferredWidth: 80; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                KeyChips { keys: page.seqChips(page.recorded); live: page.recording === "new" }
                Item { Layout.fillWidth: true }
                ActButton { text: page.recording === "new" ? qsTr("Fertig") : qsTr("Neu aufnehmen")
                      onClicked: page.recording === "new" ? page.recording = "" : page.startRecording("new") }
            }
            RowLayout {
                spacing: 10
                Text { text: qsTr("Aktion"); Layout.preferredWidth: 80; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                NSelect {
                    model: Object.keys(page.actionNames).map(k => ({ value: k, label: page.actionNames[k] }))
                    current: page.newAction
                    onPicked: (v) => { page.newAction = v; argField.text = "" }
                }
            }
            RowLayout {
                visible: ["app", "command", "setting", "builtin"].includes(page.newAction)
                spacing: 10
                Text { text: page.newAction === "app" ? qsTr("App") : page.newAction === "builtin" ? qsTr("Funktion") : page.newAction === "setting" ? qsTr("Einstellung") : qsTr("Befehl")
                       Layout.preferredWidth: 80; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                NSelect {
                    id: appSel
                    visible: page.newAction === "app" || page.newAction === "builtin"
                    model: page.newAction === "app" ? [{ value: "", label: qsTr("App wählen …") }].concat(page.apps.map(a => ({ value: a.id, label: a.name })))
                         : page.sc ? page.sc.builtin.map(b => ({ value: b.id, label: b.name })) : []
                    current: argField.text
                    onPicked: (v) => argField.text = v
                }
                NTextField {
                    id: argField
                    visible: page.newAction === "command" || page.newAction === "setting"
                    Layout.fillWidth: true
                    onActiveFocusChanged: if (activeFocus && page.recording === "new") page.recording = ""
                    placeholderText: page.newAction === "setting" ? qsTr("z. B. dnd on, grain 40, wifi off") : qsTr("z. B. nocta-terminal -e htop")
                }
            }
            RowLayout {
                Item { Layout.fillWidth: true }
                ActButton { text: qsTr("Abbrechen"); onClicked: { page.adding = false; page.recording = "" } }
                ActButton {
                    primary: true; text: qsTr("Speichern")
                    enabled: page.recorded.length > 0 && page.recording === ""
                             && (["screenshot", "screenshot-area"].includes(page.newAction) || argField.text.trim() !== "")
                    onClicked: {
                        const entry = { keys: page.recorded, action: page.newAction, arg: argField.text.trim() };
                        page.adding = false;
                        page.save(o => o.custom.push(entry));
                    }
                }
            }
        }
    }

    NGroup {
        title: qsTr("Nocta-Kürzel")
        Layout.fillWidth: true
        Repeater {
            model: page.sc ? page.sc.builtin : []
            ColumnLayout {
                id: bItem
                required property var modelData
                required property int index
                Layout.fillWidth: true
                spacing: 0
                NRow {
                    title: bItem.modelData.name
                    subtitle: bItem.modelData.hint || ""
                    divider: bItem.index < page.sc.builtin.length - 1 && page.recording !== "builtin:" + bItem.modelData.id
                    RowLayout {
                        spacing: 8
                        KeyChips { keys: page.seqChips(bItem.modelData.keys) }
                        ActButton { text: qsTr("Ändern"); onClicked: page.startRecording("builtin:" + bItem.modelData.id) }
                        ActButton {
                            visible: bItem.modelData.changed
                            text: qsTr("Vorgabe")
                            onClicked: page.save(o => delete o.builtin[bItem.modelData.id])
                        }
                        ActButton {
                            visible: bItem.modelData.keys.length > 0
                            text: qsTr("Aus"); danger: true
                            onClicked: page.save(o => o.builtin[bItem.modelData.id] = [])
                        }
                    }
                }
                Recorder {
                    what: "builtin:" + bItem.modelData.id
                    onDone: (keys) => page.save(o => o.builtin[bItem.modelData.id] = keys)
                }
            }
        }
    }
}

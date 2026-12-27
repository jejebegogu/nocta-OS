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

    // Anzeige eines Schritts: „ctrl+shift+s“ → ["Strg", "Umschalt", "S"]
    function chips(step) {
        const names = { "super": qsTr("Super"), "ctrl": qsTr("Strg"), "alt": qsTr("Alt"), "shift": qsTr("Umschalt"), "return": Qt.locale().name.startsWith("de") ? "Eingabe" : "Enter", "space": qsTr("Leertaste"),
                        "period": ".", "comma": ",", "minus": "-", "plus": "+", "escape": qsTr("Esc"), "backspace": qsTr("Rücktaste"), "delete": qsTr("Entf"),
                        "left": "←", "right": "→", "up": "↑", "down": "↓", "tab": qsTr("Tab"), "prior": qsTr("Bild↑"), "next": qsTr("Bild↓") };
        return step.split("+").map(p => names[p] || (p.length === 1 ? p.toUpperCase() : p.charAt(0).toUpperCase() + p.slice(1)));
    }
    // Folge kompakt: gleiche Modifikatoren nur beim ersten Schritt zeigen
    function seqChips(keys) {
        const out = [];
        let prevMods = "";
        for (let i = 0; i < keys.length; i++) {
            const parts = keys[i].split("+");
            const mods = parts.slice(0, -1).join("+");
            const c = page.chips(keys[i]);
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

    // Qt-Taste → Name wie im Compositor (xkb-Keysym, klein)
    function keyName(e) {
        const k = e.key;
        if (k >= Qt.Key_A && k <= Qt.Key_Z) return String.fromCharCode(97 + k - Qt.Key_A);
        if (k >= Qt.Key_0 && k <= Qt.Key_9) return String.fromCharCode(48 + k - Qt.Key_0);
        if (k >= Qt.Key_F1 && k <= Qt.Key_F24) return "f" + (k - Qt.Key_F1 + 1);
        const m = {};
        m[Qt.Key_Space] = "space"; m[Qt.Key_Return] = "return"; m[Qt.Key_Enter] = "return"; m[Qt.Key_Tab] = "tab";
        m[Qt.Key_Backspace] = "backspace"; m[Qt.Key_Delete] = "delete"; m[Qt.Key_Insert] = "insert"; m[Qt.Key_Home] = "home";
        m[Qt.Key_End] = "end"; m[Qt.Key_PageUp] = "prior"; m[Qt.Key_PageDown] = "next"; m[Qt.Key_Left] = "left";
        m[Qt.Key_Right] = "right"; m[Qt.Key_Up] = "up"; m[Qt.Key_Down] = "down"; m[Qt.Key_Period] = "period";
        m[Qt.Key_Comma] = "comma"; m[Qt.Key_Minus] = "minus"; m[Qt.Key_Plus] = "plus"; m[Qt.Key_NumberSign] = "numbersign";
        m[Qt.Key_Print] = "print"; m[Qt.Key_Pause] = "pause";
        return m[k] || "";
    }
    function stepOf(e) {
        const name = page.keyName(e);
        if (!name) return "";
        let s = "";
        if (e.modifiers & Qt.MetaModifier) s += "super+";
        if (e.modifiers & Qt.ControlModifier) s += "ctrl+";
        if (e.modifiers & Qt.AltModifier) s += "alt+";
        if (e.modifiers & Qt.ShiftModifier) s += "shift+";
        return s + name;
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
            const s = page.stepOf(e);
            if (s) page.recorded = page.recorded.concat([s]);
        }
    }

    component Act: Rectangle {
        id: act
        property string text
        property bool primary: false
        property bool danger: false
        signal clicked()
        implicitWidth: t.implicitWidth + 2 * Theme.spacingLg; implicitHeight: 30; radius: Theme.radiusMd
        opacity: enabled ? 1 : 0.45
        color: primary ? (m.containsMouse ? Theme.colorAccentHover : Theme.colorAccent)
             : (m.pressed ? Theme.colorStatePressed : m.containsMouse ? Qt.rgba(1, 1, 1, 0.12) : Qt.rgba(1, 1, 1, 0.07))
        border.width: primary ? 0 : 1; border.color: Theme.colorEdgeLightSoft
        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Text {
            id: t; anchors.centerIn: parent; text: act.text
            color: act.primary ? Theme.colorTextOnAccent : act.danger ? Theme.colorDanger : Theme.colorTextPrimary
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
        }
        MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; enabled: act.enabled; cursorShape: Qt.PointingHandCursor; onClicked: act.clicked() }
    }
    component Chips: Row {
        property var keys: []
        property bool live: false
        spacing: 4
        Repeater {
            model: parent.keys
            Rectangle {
                required property string modelData
                implicitWidth: Math.max(24, kt.implicitWidth + 14); implicitHeight: 24; radius: Theme.radiusSm
                color: Qt.rgba(1, 1, 1, 0.08); border.width: 1; border.color: Theme.colorEdgeLightSoft
                Text { id: kt; anchors.centerIn: parent; text: parent.modelData; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold }
            }
        }
        Text {
            visible: parent.keys.length === 0
            text: parent.live ? qsTr("Tasten drücken …") : qsTr("Aus")
            color: parent.live ? Theme.colorAccent : Theme.colorTextTertiary
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
            anchors.verticalCenter: parent.verticalCenter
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
            Chips { anchors.verticalCenter: parent.verticalCenter; x: 10; keys: page.seqChips(page.recorded); live: true }
        }
        Act { text: qsTr("Neu"); enabled: page.recorded.length > 0; onClicked: { page.recorded = []; catcher.forceActiveFocus() } }
        Act { text: qsTr("Abbrechen"); onClicked: page.recording = "" }
        Act { primary: true; text: qsTr("Übernehmen"); enabled: page.recorded.length > 0; onClicked: { const k = page.recorded; page.recording = ""; rec.done(k) } }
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
                    Chips { keys: page.seqChips(cRow.modelData.keys) }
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
            Act { primary: true; text: qsTr("Hinzufügen"); onClicked: { page.adding = true; page.newAction = "app"; argField.text = ""; page.startRecording("new") } }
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
                Chips { keys: page.seqChips(page.recorded); live: page.recording === "new" }
                Item { Layout.fillWidth: true }
                Act { text: page.recording === "new" ? qsTr("Fertig") : qsTr("Neu aufnehmen")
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
                Act { text: qsTr("Abbrechen"); onClicked: { page.adding = false; page.recording = "" } }
                Act {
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
                        Chips { keys: page.seqChips(bItem.modelData.keys) }
                        Act { text: qsTr("Ändern"); onClicked: page.startRecording("builtin:" + bItem.modelData.id) }
                        Act {
                            visible: bItem.modelData.changed
                            text: qsTr("Vorgabe")
                            onClicked: page.save(o => delete o.builtin[bItem.modelData.id])
                        }
                        Act {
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

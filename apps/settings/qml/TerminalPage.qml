// Terminal (D-197): Tab-Leiste, Schrift, Tastenkürzel im Nocta-Terminal und Aliase der Shell.
// Daten: `nocta-ctl terminal`; das Terminal übernimmt Änderungen, sobald man in sein Fenster zurückkehrt.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    property bool active: false
    property var d: null
    property string keyError: ""
    // Aktion, zu deren Taste der Fehler gehört (er steht dann in ihrer Zeile)
    property string keyErrorId: ""
    property string aliasError: ""
    // Aktion, für die gerade eine Taste aufgenommen wird
    property string recording: ""
    // Alias in Arbeit: null (keiner), "" (neuer) oder der bisherige Name
    property var editing: null
    // `....` und länger stehen eingeklappt, sonst besteht die Liste nur aus Punkten
    property bool allDots: false
    readonly property var aliases: d && d.aliases || []
    readonly property int dots: aliases.filter(a => page.isDots(a.name)).length
    spacing: 16

    function isDots(name) { return /^\.{4,}$/.test(name) }
    function refresh() { ctl.runAsync("terminal", ["terminal"]) }
    onActiveChanged: { page.recording = ""; if (active) refresh() }
    // Im Editor geänderte Aliase erscheinen, sobald man zurückkommt
    Connections {
        target: Qt.application
        function onStateChanged() { if (page.active && Qt.application.state === Qt.ApplicationActive) page.refresh() }
    }
    Connections {
        target: ctl
        function onDone(tag, r) {
            const err = r && r.ok ? "" : ((r && r.error) || qsTr("Nicht gespeichert"));
            if (tag === "terminal") page.d = r && r.ok ? r : null;
            else if (tag === "terminal-set") { page.keyError = err; page.refresh() }
            else if (tag === "terminal-alias") { page.aliasError = err; if (!err) page.editing = null; page.refresh() }
            else if (tag === "terminal-nano") {
                page.aliasError = err;
                // nano liegt in jedem Nocta-Abbild (image/packages.txt)
                if (!err && !ctl.launchWith("nocta-terminal", ["--title", r.path.split("/").pop(), "-e", "nano", r.path]))
                    page.aliasError = qsTr("Konnte das Terminal nicht starten (nocta-terminal fehlt?)");
            }
            else if (tag === "terminal-file") {
                page.aliasError = err;
                if (!err && !(ctl.installed("featherpad") ? ctl.launchWith("featherpad", [r.path]) : ctl.launchWith("xdg-open", [r.path])))
                    page.aliasError = qsTr("Konnte den Texteditor nicht starten");
                page.refresh();
            }
        }
    }
    function set(args) { page.keyErrorId = args[0] === "key" ? args[1] : ""; ctl.runAsync("terminal-set", ["terminal"].concat(args)) }
    function record(id) { page.keyError = ""; page.keyErrorId = id; page.recording = id; catcher.forceActiveFocus() }
    function edit(name, command) {
        page.aliasError = ""; page.editing = name; nameField.text = name; commandField.text = command;
        (name ? commandField : nameField).forceActiveFocus();
    }
    function openAliasFile() { ctl.runAsync("terminal-file", ["terminal", "alias", "file"]) }
    function saveAlias() {
        ctl.runAsync("terminal-alias", ["terminal", "alias", "set"],
                     JSON.stringify({ name: nameField.text, command: commandField.text, old: page.editing }));
    }

    KeyNames { id: names }
    // Nimmt genau eine Taste auf; Escape bricht ab
    Item {
        id: catcher
        width: 0; height: 0
        Keys.onPressed: (e) => {
            if (page.recording === "") return;
            e.accepted = true;
            if (e.key === Qt.Key_Escape && e.modifiers === Qt.NoModifier) { page.recording = ""; return }
            const s = names.stepOf(e);
            if (!s) return;
            const id = page.recording;
            page.recording = "";
            page.set(["key", id, s]);
        }
        onActiveFocusChanged: if (!activeFocus) page.recording = ""
    }

    component Err: Text {
        visible: text !== ""
        Layout.fillWidth: true; wrapMode: Text.Wrap
        color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    NGroup {
        visible: !!page.d
        title: qsTr("Darstellung")
        Layout.fillWidth: true
        NRow {
            title: qsTr("Tab-Leiste ausgeklappt öffnen")
            subtitle: qsTr("Gilt für neue Fenster. Ein- und ausklappen geht jederzeit am Knopf „Tabs“.")
            NSwitch { checked: !!page.d && page.d.tabs_open; onToggled: page.set(["set", "tabs", checked ? "open" : "folded"]) }
        }
        NRow {
            title: qsTr("Schriftgröße")
            subtitle: qsTr("Einzelne Fenster ändern sie mit Strg+Plus und Strg+Minus.")
            divider: false
            NStepper { from: 8; to: 40; value: page.d ? Math.round(page.d.font) : 15; onCommitted: (v) => page.set(["set", "font", String(v)]) }
        }
    }

    NGroup {
        visible: !!page.d && !page.d.alias_error
        title: qsTr("Aliase")
        Layout.fillWidth: true
        NRow {
            title: qsTr("Alias-Datei")
            subtitle: qsTr("Ein Alias ist ein kurzer Name für einen längeren Befehl. Änderungen gelten in neuen Tabs.")
            divider: false
        }
        // Speicherort: ein Klick öffnet die Datei, mit Ziehen lässt sich der Pfad markieren
        Item {
            Layout.fillWidth: true
            implicitHeight: aliasPath.implicitHeight + aliasButtons.implicitHeight + 2 * Theme.spacingMd
            TextEdit {
                id: aliasPath
                anchors.left: parent.left; anchors.right: parent.right; anchors.top: parent.top
                anchors.leftMargin: Theme.spacingLg; anchors.rightMargin: Theme.spacingLg
                text: page.d && page.d.alias_file || ""
                readOnly: true; selectByMouse: true; wrapMode: TextEdit.WrapAnywhere
                color: pathHover.hovered ? Theme.colorAccentHover : Theme.colorAccent
                selectionColor: Theme.colorAccent; selectedTextColor: Theme.colorTextOnAccent
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.underline: pathHover.hovered
                HoverHandler { id: pathHover; cursorShape: Qt.PointingHandCursor }
                TapHandler { onTapped: page.openAliasFile() }
            }
            Flow {
                id: aliasButtons
                anchors.left: aliasPath.left; anchors.right: aliasPath.right
                anchors.top: aliasPath.bottom; anchors.topMargin: Theme.spacingMd
                spacing: 8
                ActButton {
                    text: copied.running ? qsTr("Kopiert") : qsTr("Pfad kopieren")
                    onClicked: { aliasPath.selectAll(); aliasPath.copy(); aliasPath.deselect(); copied.restart() }
                    Timer { id: copied; interval: 1500 }
                }
                ActButton { text: qsTr("Datei öffnen"); onClicked: page.openAliasFile() }
                ActButton { text: qsTr("Im Terminal öffnen"); onClicked: ctl.runAsync("terminal-nano", ["terminal", "alias", "file"]) }
            }
            Rectangle {
                anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                anchors.leftMargin: Theme.spacingLg
                height: 1; color: Theme.colorBorder
            }
        }
        Repeater {
            model: page.aliases.filter(a => page.allDots || !page.isDots(a.name))
            NRow {
                id: aRow
                required property var modelData
                title: modelData.name
                subtitle: modelData.command + (modelData.file ? "\n" + qsTr("Steht in %1").arg(modelData.file) : "")
                RowLayout {
                    spacing: 8
                    ActButton { text: qsTr("Ändern"); onClicked: page.edit(aRow.modelData.name, aRow.modelData.command) }
                    ActButton { text: qsTr("Entfernen"); danger: true; onClicked: ctl.runAsync("terminal-alias", ["terminal", "alias", "remove", aRow.modelData.name]) }
                }
            }
        }
        NRow {
            visible: page.dots > 0
            title: qsTr("Punkte-Aliase: %1 weitere").arg(page.dots)
            subtitle: qsTr("Jeder Punkt mehr geht einen Ordner höher.")
            ActButton { text: page.allDots ? qsTr("Ausblenden") : qsTr("Anzeigen"); onClicked: page.allDots = !page.allDots }
        }
        NRow {
            visible: page.editing === null
            title: qsTr("Alias hinzufügen")
            subtitle: qsTr("z. B. „update“ für „sudo apt update && sudo apt upgrade“")
            divider: false
            ActButton { primary: true; text: qsTr("Hinzufügen"); onClicked: page.edit("", "") }
        }
        RowLayout {
            visible: page.editing !== null
            Layout.fillWidth: true
            Layout.margins: 16
            spacing: 10
            NTextField { id: nameField; Layout.preferredWidth: 130; placeholderText: qsTr("Name"); onAccepted: commandField.forceActiveFocus() }
            NTextField { id: commandField; Layout.fillWidth: true; placeholderText: qsTr("Befehl"); onAccepted: page.saveAlias() }
            ActButton { text: qsTr("Abbrechen"); onClicked: { page.editing = null; page.aliasError = "" } }
            ActButton { primary: true; text: qsTr("Speichern"); enabled: nameField.text.trim() !== "" && commandField.text.trim() !== ""; onClicked: page.saveAlias() }
        }
    }
    Err { text: page.aliasError || (page.d && page.d.alias_error) || "" }

    NGroup {
        visible: !!page.d
        title: qsTr("Tastenkürzel im Terminal")
        Layout.fillWidth: true
        Repeater {
            model: page.d ? page.d.keys : []
            NRow {
                id: kRow
                required property var modelData
                required property int index
                readonly property bool live: page.recording === modelData.id
                title: modelData.name
                subtitle: (page.keyErrorId === modelData.id && page.keyError) || modelData.hint || ""
                divider: index < page.d.keys.length - 1
                RowLayout {
                    spacing: 8
                    Repeater {
                        model: kRow.live ? [] : kRow.modelData.keys
                        KeyChips { required property string modelData; keys: names.chips(modelData); Layout.rightMargin: 4 }
                    }
                    KeyChips { visible: kRow.live || kRow.modelData.keys.length === 0; live: kRow.live }
                    ActButton { text: kRow.live ? qsTr("Abbrechen") : qsTr("Ändern"); onClicked: kRow.live ? page.recording = "" : page.record(kRow.modelData.id) }
                    ActButton { visible: kRow.modelData.changed && !kRow.live; text: qsTr("Vorgabe"); onClicked: page.set(["key", kRow.modelData.id, "default"]) }
                    ActButton { visible: kRow.modelData.keys.length > 0 && !kRow.live; text: qsTr("Aus"); danger: true; onClicked: page.set(["key", kRow.modelData.id, "off"]) }
                }
            }
        }
    }
    Err { text: page.keyErrorId === "" ? page.keyError : "" }
}

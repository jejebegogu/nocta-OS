// Vorlage, Abstand, Papierfarbe, Struktur und Größe mit Vorschau
import QtQuick
import Nocta.Design
import Nocta.Notes

Column {
    id: f
    property var value: ({ kind: "lined", spacing: 8, paper: "#ffffff", texture: false, textureStrength: 0.5, margin: false, w: 210, h: 297, infinite: false })
    property bool sizes: true
    property var colorSheet
    spacing: Theme.spacingMd
    readonly property bool narrow: width < 480 // Handy
    readonly property real first: narrow ? width : 92 // Beschriftung: daneben oder darüber
    function put(o) { value = Object.assign({}, value, o) }
    readonly property var kinds: [
        { value: "blank", label: qsTr("Blanko"), gap: 8 }, { value: "lined", label: qsTr("Liniert"), gap: 8 }, { value: "grid", label: qsTr("Kariert"), gap: 5 },
        { value: "dots", label: qsTr("Punktiert"), gap: 5 }, { value: "college", label: qsTr("US-Notizbuch"), gap: 7.1, paper: "#ffffff" }, { value: "legal", label: qsTr("Legal Pad"), gap: 8.7, paper: "#fdf3a7" },
        { value: "cornell", label: qsTr("Cornell"), gap: 8 }, { value: "script", label: qsTr("Schönschrift"), gap: 5 }, { value: "music", label: qsTr("Noten"), gap: 8 },
        { value: "iso", label: qsTr("Isometrisch"), gap: 6 }, { value: "vocab", label: qsTr("Vokabeln"), gap: 14 }]
    readonly property var papers: ["#ffffff", "#fdf6e3", "#fff3cf", "#fdf3a7", "#e9ecee", "#c9ced2", "#2b343b", "#11181d"]

    Flow {
        width: parent.width; spacing: 10
        Repeater {
            model: f.kinds
            delegate: Column {
                id: k
                required property var modelData
                readonly property bool on: f.value.kind === modelData.value
                visible: !(f.value.infinite && modelData.value === "vocab")
                spacing: 4
                Rectangle {
                    width: 76; height: 84; radius: Theme.radiusSm; color: "transparent"
                    border.width: k.on ? 2 : 1; border.color: k.on ? Theme.colorAccent : Theme.colorEdgeLightSoft
                    y: km.containsMouse ? -2 : 0
                    PaperPreview {
                        anchors.fill: parent; anchors.margins: 3; zoom: modelData.value === "vocab" || modelData.value === "cornell" || modelData.value === "college" || modelData.value === "legal" || modelData.value === "music" ? 0 : 1.9
                        paper: Object.assign({}, f.value, { kind: k.modelData.value, spacing: k.on ? f.value.spacing : k.modelData.gap, paper: k.modelData.paper && !k.on ? k.modelData.paper : f.value.paper, infinite: false, w: 210, h: 232, margin: false })
                    }
                    MouseArea { id: km; anchors.fill: parent; hoverEnabled: true; onClicked: f.put(Object.assign({ kind: k.modelData.value, spacing: k.modelData.gap }, k.modelData.paper ? { paper: k.modelData.paper } : {})) }
                    Accessible.role: Accessible.RadioButton; Accessible.name: k.modelData.label
                }
                Label { width: 76; horizontalAlignment: Text.AlignHCenter; text: k.modelData.label; dim: !k.on; font.pixelSize: Theme.fontSizeCaption }
            }
        }
    }
    Row {
        visible: f.value.kind !== "blank"; spacing: 12; height: 34
        Label { width: 92; text: qsTr("Abstand"); anchors.verticalCenter: parent.verticalCenter }
        NSlider { width: Math.min(210, f.width - 194); from: 2; to: f.value.kind === "vocab" ? 30 : 20; stepSize: 0.5; value: f.value.spacing; onMoved: f.put({ spacing: value }); anchors.verticalCenter: parent.verticalCenter }
        NTextField {
            width: 78; horizontalAlignment: TextInput.AlignHCenter; leftPadding: 4; rightPadding: 4; anchors.verticalCenter: parent.verticalCenter
            Accessible.name: qsTr("Abstand in Millimetern")
            function shown() { return Number(f.value.spacing).toLocaleString(Qt.locale(), "f", 1) + " mm" }
            committedText: shown()
            onCommitted: (t) => { const v = parseFloat(t.replace(",", ".")); if (!isNaN(v)) f.put({ spacing: Math.max(1, Math.min(60, v)) }); text = shown(); focus = false }
        }
    }
    Flow {
        width: parent.width; spacing: 8
        Label { width: f.first; height: f.narrow ? implicitHeight : 32; verticalAlignment: Text.AlignVCenter; text: qsTr("Papier") }
        Repeater {
            model: f.papers
            delegate: Rectangle {
                required property var modelData
                width: 30; height: 30; radius: 15; color: modelData
                border.width: f.value.paper === modelData ? 3 : 1; border.color: f.value.paper === modelData ? Theme.colorAccent : Theme.colorEdgeLight
                MouseArea { anchors.fill: parent; onClicked: f.put({ paper: modelData }) }
            }
        }
        IconButton { icon: "plus"; iconSize: 18; width: 32; height: 32; tip: qsTr("Eigene Papierfarbe"); onClicked: f.colorSheet.start(f.value.paper, (c) => f.put({ paper: c })) }
    }
    Flow {
        width: parent.width; spacing: 12
        Label { width: f.first; height: f.narrow ? implicitHeight : 34; verticalAlignment: Text.AlignVCenter; text: qsTr("Papierstruktur") }
        Chips { width: line + 1
            model: [{ value: "", label: qsTr("Aus") }, { value: "fibre", label: qsTr("Papier") }, { value: "fabric", label: qsTr("Textil") }]
            current: !f.value.texture ? "" : f.value.fabric ? "fabric" : "fibre"
            onPicked: (v) => f.put({ texture: v !== "", fabric: v === "fabric", textureStrength: f.value.textureStrength || 0.5 }) }
        NSlider { enabled: !!f.value.texture; opacity: enabled ? 1 : 0.4; width: 160; height: 34; from: 0.1; to: 1; value: f.value.textureStrength || 0.5; onMoved: f.put({ textureStrength: value }); Accessible.name: qsTr("Stärke der Papierstruktur") }
    }
    Row {
        visible: ["lined", "grid", "dots", "blank"].includes(f.value.kind) && !f.value.infinite; spacing: 12; height: 30
        Label { width: 92; text: qsTr("Rand links"); anchors.verticalCenter: parent.verticalCenter }
        NSwitch { checked: !!f.value.margin; onToggled: f.put({ margin: checked }); anchors.verticalCenter: parent.verticalCenter }
    }
    Row {
        visible: f.sizes && f.value.kind !== "vocab"; spacing: 12; height: 30
        Label { width: 92; text: qsTr("Unendlich"); anchors.verticalCenter: parent.verticalCenter }
        NSwitch { checked: !!f.value.infinite; onToggled: f.put({ infinite: checked }); anchors.verticalCenter: parent.verticalCenter }
        Label { visible: !f.narrow; dim: true; text: qsTr("Ein Blatt ohne Rand in alle Richtungen"); anchors.verticalCenter: parent.verticalCenter }
    }
    Chips {
        visible: f.sizes && !f.value.infinite; width: parent.width
        model: [{ value: "210x297", label: "A4" }, { value: "297x210", label: qsTr("A4 quer") }, { value: "148x210", label: "A5" }, { value: "216x279", label: "Letter" }, { value: "256x160", label: qsTr("Bildschirm") }]
        current: f.value.w + "x" + f.value.h
        onPicked: (v) => { const p = v.split("x").map(Number); f.put({ w: p[0], h: p[1] }) }
    }
}

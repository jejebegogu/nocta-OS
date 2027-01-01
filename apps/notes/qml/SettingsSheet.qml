import QtQuick
import Nocta.Design

Sheet {
    id: s
    property var app
    title: qsTr("Einstellungen")
    cardWidth: 580
    component Line: Item {
        property string title
        property string sub: ""
        default property alias control: slot.data
        id: line
        readonly property bool stacked: width < 480 && slot.width > 90 // Handy: Regler unter den Text
        width: parent.width; height: stacked ? t.implicitHeight + slot.height + 24 : Math.max(44, t.implicitHeight + 14)
        Column { id: t; y: line.stacked ? 6 : (line.height - height) / 2; width: line.stacked ? line.width : line.width - slot.width - 14; spacing: 2
            Label { width: parent.width; text: line.title }
            Label { width: parent.width; dim: true; visible: text !== ""; text: line.sub; wrapMode: Text.Wrap } }
        Item { id: slot; width: childrenRect.width; height: childrenRect.height; x: line.stacked ? 0 : line.width - width; y: line.stacked ? t.implicitHeight + 14 : (line.height - height) / 2 }
    }
    component Head: Label { font.weight: Font.DemiBold; color: Theme.colorAccent; topPadding: 6 }

    Head { text: qsTr("Hand und Finger") }
    Line { title: qsTr("Handballen-Schutz"); sub: qsTr("Zügig wischen schiebt das Blatt auch gleich nach dem Schreiben. Streng lässt sich davon schwerer überzeugen.")
        Chips { width: 236; model: [{ value: 0, label: qsTr("Aus") }, { value: 1, label: qsTr("Normal") }, { value: 2, label: qsTr("Streng") }]; current: s.app.cfg.palm; onPicked: (v) => s.app.set({ palm: v }) } }
    Line { title: qsTr("Mit dem Finger schreiben"); sub: qsTr("Dann bewegen zwei Finger das Blatt.")
        NSwitch { checked: s.app.cfg.finger; onToggled: s.app.set({ finger: checked }) } }

    Line { title: qsTr("Scrollleiste"); sub: qsTr("Am besten dort, wo deine Hand nicht liegt. Du kannst sie auch am Griff hinüberziehen.")
        Chips { width: 180; model: [{ value: "left", label: qsTr("Links") }, { value: "right", label: qsTr("Rechts") }]; current: s.app.cfg.rail; onPicked: (v) => s.app.set({ rail: v }) } }

    Head { text: qsTr("Schreibgefühl") }
    Line { title: qsTr("Stabilisierung"); sub: qsTr("Mehr glättet Zittern stärker, weniger folgt dem Stift direkter.")
        NSlider { width: 220; value: s.app.cfg.stabilize; onMoved: s.app.set({ stabilize: value }) } }
    Line { title: qsTr("Druck"); sub: qsTr("Links reicht leichter Druck, rechts musst du fester aufdrücken.")
        NSlider { width: 220; from: 0.4; to: 2; value: s.app.cfg.gain; onMoved: s.app.set({ gain: value }) } }
    Line { title: qsTr("Halten macht Linien gerade und Formen sauber")
        NSwitch { checked: s.app.cfg.straighten; onToggled: s.app.set({ straighten: checked }) } }
    Line { title: qsTr("Rechnen und würfeln"); sub: qsTr("Nach = steht das Ergebnis da, <198-8=> wird ersetzt. Bei Gleichungen mit x wird die Lösung angeboten.")
        NSwitch { checked: s.app.cfg.math; onToggled: s.app.set({ math: checked }) } }
    Line { title: qsTr("Schreibgeräusch"); sub: qsTr("Ändert sich mit Tempo und Druck. Ganz links ist es aus.")
        NSlider { width: 220; value: s.app.cfg.sound; onMoved: s.app.set({ sound: value < 0.02 ? 0 : value }) } }
    Line { title: device.android ? qsTr("Stifttaste antippen") : qsTr("Obere Stifttaste"); sub: device.android ? qsTr("Ganz kurz gehalten macht sie den Stift zum Radierer, bis du ihn abhebst.") : qsTr("Die untere Taste ganz kurz halten: Der Stift radiert, bis du ihn abhebst.")
        Chips { width: 300; model: [{ value: "wheel", label: qsTr("Waffenrad") }, { value: "lasso", label: qsTr("Lasso") }, { value: "undo", label: qsTr("Rückgängig") }, { value: "swap", label: qsTr("Letztes Werkzeug") }]; current: s.app.cfg.button; onPicked: (v) => s.app.set({ button: v }) } }

    Head { text: qsTr("Radierer") }
    Line { title: qsTr("Größe"); sub: qsTr("Gilt auch für die Taste am Stift.")
        Row { spacing: 10
            NSlider { width: 170; from: 0; to: 1; value: Math.sqrt((s.app.cfg.eraser.size - 0.5) / 19.5); Accessible.name: qsTr("Größe des Radierers")
                onMoved: s.app.setPart("eraser", { size: Math.round((0.5 + value * value * 19.5) * 10) / 10 }) }
            Label { width: 56; horizontalAlignment: Text.AlignRight; anchors.verticalCenter: parent.verticalCenter; text: Number(s.app.cfg.eraser.size).toLocaleString(Qt.locale(), "f", 1) + " mm" } } }
    Line { title: qsTr("Was er wegnimmt"); sub: ({ exact: qsTr("Nur was unter dem Kreis liegt."), part: qsTr("Das Stück bis zur nächsten Kreuzung."), whole: qsTr("Jeden Strich, den er berührt.") })[s.app.cfg.eraser.mode]
        Chips { width: Math.min(line + 1, s.width - 64); model: s.app.eraserModes; current: s.app.cfg.eraser.mode; onPicked: (v) => s.app.setPart("eraser", { mode: v }) } }

    Head { text: qsTr("Waffenrad") }
    Line { title: qsTr("Plätze"); sub: qsTr("Belegen: Stift wählen, dann das Rad-Symbol in der Zeile darunter antippen.")
        NStepper { from: 3; to: 12; value: s.app.cfg.wheel.length; onCommitted: (n) => s.app.resizeWheel(n) } }

    Head { text: qsTr("Werkzeugleiste") }
    Line { title: qsTr("Position")
        Chips { width: 330; model: [{ value: "top", label: qsTr("Oben") }, { value: "bottom", label: qsTr("Unten") }, { value: "left", label: qsTr("Links") }, { value: "right", label: qsTr("Rechts") }]; current: s.app.cfg.bar.position; onPicked: (v) => s.app.setPart("bar", { position: v }) } }
    Repeater {
        model: s.app.cfg.bar.order
        delegate: Rectangle {
            id: r
            required property var modelData
            required property int index
            readonly property bool off: s.app.cfg.bar.hidden.includes(modelData)
            width: parent.width; height: 42; radius: Theme.radiusMd; color: Qt.rgba(1, 1, 1, 0.04)
            Icon { x: 12; anchors.verticalCenter: parent.verticalCenter; name: r.modelData; opacity: r.off ? 0.4 : 1 }
            Label { x: 46; anchors.verticalCenter: parent.verticalCenter; text: s.app.toolName(r.modelData); dim: r.off }
            Row {
                anchors { right: parent.right; rightMargin: 12; verticalCenter: parent.verticalCenter } spacing: 4
                IconButton { icon: "up"; iconSize: 16; width: 32; height: 32; enabled: r.index > 0; tip: qsTr("Nach vorn"); onClicked: s.app.moveTool(r.index, -1) }
                IconButton { icon: "down"; iconSize: 16; width: 32; height: 32; enabled: r.index < s.app.cfg.bar.order.length - 1; tip: qsTr("Nach hinten"); onClicked: s.app.moveTool(r.index, 1) }
                NSwitch { anchors.verticalCenter: parent.verticalCenter; checked: !r.off; onToggled: s.app.showTool(r.modelData, checked) }
            }
        }
    }
    buttons: [ TextButton { label: qsTr("Fertig"); main: true; onClicked: s.close() } ]
}

// Zweite Zeile: bleibt stehen, solange ein Stift gewählt ist. Farben, Dicken und der stufenlose
// Regler mit Millimeterangabe; der Magnet lässt ihn alle 0,1 mm einrasten.
import QtQuick
import Nocta.Design

Item {
    id: bar
    property var app            // Main: cfg und Setzer
    property var colorSheet
    signal toWheel()
    signal pickFont()
    // Text: zeigt das bearbeitete oder ausgewählte Feld, sonst die Vorgabe
    property var editStyle: ({})
    readonly property bool typing: tool === "text" || tool === "note" || editStyle.size > 0
    readonly property bool onNote: editStyle.size > 0 ? !!editStyle.note : tool === "note"
    readonly property var text: editStyle.size > 0 ? editStyle : app.cfg.text
    implicitHeight: 48
    readonly property string tool: app.cfg.tool
    readonly property bool isPen: app.isPen(tool)
    readonly property var pen: isPen ? app.cfg.pens[tool] : null
    readonly property bool sized: isPen || tool === "eraser"
    readonly property real size: isPen && pen ? pen.width : app.cfg.eraser.size
    readonly property real most: tool === "eraser" ? 20 : tool === "highlighter" ? 15 : 5
    readonly property real least: tool === "eraser" ? 0.5 : tool === "highlighter" ? 1 : 0.1
    function setSize(v) {
        v = Math.max(least, Math.min(most, v))
        v = app.cfg.snap ? Math.round(v * 10) / 10 : Math.round(v * 100) / 100
        if (isPen) app.setPen(tool, { width: v }); else app.setPart("eraser", { size: v })
    }
    // Regler läuft unten feiner: dort liegen die Schreibdicken
    function toPos(v) { return Math.sqrt(Math.max(0, v - least) / (most - least)) }
    function fromPos(p) { return least + p * p * (most - least) }

    Flickable {
        id: flick
        anchors.fill: parent; anchors.leftMargin: 10; anchors.rightMargin: 10
        contentWidth: row.implicitWidth; contentHeight: height; clip: true
        flickableDirection: Flickable.HorizontalFlick; boundsBehavior: Flickable.StopAtBounds
        Row {
            id: row
            height: parent.height; spacing: 8
            x: Math.max(0, (flick.width - implicitWidth) / 2)

            // Farben
            Repeater {
                model: bar.isPen ? bar.pen.colors : []
                delegate: Item {
                    id: dot
                    required property var modelData
                    required property int index
                    readonly property bool on: bar.pen && bar.pen.color === modelData
                    width: 34; height: row.height
                    Rectangle {
                        anchors.centerIn: parent; width: 32; height: 32; radius: 16; color: "transparent"
                        border.width: 2; border.color: Theme.colorAccent
                        opacity: dot.on ? 1 : 0; scale: dot.on ? 1 : 0.6
                        Behavior on opacity { NumberAnimation { duration: Theme.durationHover } }
                        Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                    }
                    Rectangle {
                        anchors.centerIn: parent; width: 24; height: 24; radius: 12; color: dot.modelData
                        border.width: 1; border.color: Theme.colorEdgeLight
                        scale: dm.pressed ? 0.85 : dm.containsMouse ? 1.1 : 1
                        Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                    }
                    Accessible.role: Accessible.RadioButton; Accessible.name: modelData
                    MouseArea {
                        id: dm; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.RightButton
                        onClicked: (m) => {
                            if (m.button === Qt.RightButton) return edit.show(dot, "color", dot.index)
                            if (dot.on) edit.show(dot, "color", dot.index) // zweites Tippen: ändern oder entfernen
                            else bar.app.setPen(bar.tool, { color: dot.modelData })
                        }
                        onPressAndHold: edit.show(dot, "color", dot.index)
                    }
                }
            }
            IconButton {
                visible: bar.isPen; icon: "plus"; iconSize: 18; tip: qsTr("Farbe hinzufügen"); anchors.verticalCenter: parent.verticalCenter
                onClicked: { const t = bar.tool; bar.colorSheet.start(bar.pen.color, (c) => bar.app.addColor(t, c), true) }
            }
            Rectangle { visible: bar.isPen; width: 1; height: 26; color: Theme.colorDivider; anchors.verticalCenter: parent.verticalCenter }

            // Dicken
            Repeater {
                model: bar.isPen ? bar.pen.widths : bar.tool === "eraser" ? bar.app.cfg.eraser.sizes : []
                delegate: Item {
                    id: wd
                    required property var modelData
                    required property int index
                    readonly property bool on: Math.abs(bar.size - modelData) < 0.001
                    width: 44; height: row.height
                    Rectangle {
                        anchors.fill: parent; anchors.margins: 3; radius: Theme.radiusMd
                        color: wd.on ? Theme.colorStateSelected : wm.containsMouse ? Theme.colorStateHover : "transparent"
                        border.width: wd.on ? 1 : 0; border.color: Theme.colorAccent
                        Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                    }
                    Rectangle {
                        anchors.horizontalCenter: parent.horizontalCenter; y: 15 - height / 2
                        width: 26; height: Math.max(1.5, Math.min(14, wd.modelData * (bar.tool === "eraser" ? 1.4 : bar.tool === "highlighter" ? 2 : 5))); radius: height / 2
                        color: bar.isPen ? bar.pen.color : Theme.colorTextSecondary; border.width: height > 4 ? 1 : 0; border.color: Theme.colorEdgeLightSoft
                    }
                    Label { dim: true; anchors.horizontalCenter: parent.horizontalCenter; y: 25; font.pixelSize: Theme.fontSizeCaption; text: Number(wd.modelData).toLocaleString(Qt.locale(), "f", wd.modelData * 10 % 1 ? 2 : 1) }
                    MouseArea {
                        id: wm; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.RightButton
                        onClicked: (m) => { if (m.button === Qt.RightButton || wd.on) edit.show(wd, "width", wd.index); else bar.setSize(wd.modelData) }
                        onPressAndHold: edit.show(wd, "width", wd.index)
                    }
                }
            }
            IconButton {
                visible: bar.sized; icon: "plus"; iconSize: 18; tip: qsTr("Diese Dicke speichern"); anchors.verticalCenter: parent.verticalCenter
                onClicked: bar.app.addWidth(bar.tool, bar.size)
            }
            NSlider {
                id: slide
                visible: bar.sized; width: 170; anchors.verticalCenter: parent.verticalCenter
                from: 0; to: 1; value: bar.toPos(bar.size)
                Accessible.name: qsTr("Dicke")
                onMoved: bar.setSize(bar.fromPos(value))
                Connections { target: bar; function onSizeChanged() { if (!slide.pressed) slide.value = bar.toPos(bar.size) } }
            }
            NTextField {
                id: mm
                visible: bar.sized; width: 74; anchors.verticalCenter: parent.verticalCenter
                horizontalAlignment: TextInput.AlignHCenter; leftPadding: 4; rightPadding: 4
                Accessible.name: qsTr("Dicke in Millimetern")
                inputMethodHints: Qt.ImhFormattedNumbersOnly
                function shown() { return Number(bar.size).toLocaleString(Qt.locale(), "f", Math.abs(bar.size * 10 - Math.round(bar.size * 10)) > 0.001 ? 2 : 1) + " mm" }
                committedText: shown()
                onActiveFocusChanged: if (activeFocus) { text = shown().replace(" mm", ""); selectAll() } else text = shown()
                onCommitted: (t) => { const v = parseFloat(t.replace(",", ".")); if (!isNaN(v)) bar.setSize(v); text = shown(); focus = false }
            }
            IconButton {
                visible: bar.sized; icon: "magnet"; iconSize: 19; checked: bar.app.cfg.snap; anchors.verticalCenter: parent.verticalCenter
                tip: qsTr("Alle 0,1 mm einrasten")
                onClicked: { bar.app.set({ snap: !bar.app.cfg.snap }); if (bar.app.cfg.snap) bar.setSize(bar.size) }
            }
            IconButton { visible: bar.isPen; icon: "wheel"; iconSize: 20; tip: qsTr("Diesen Stift ins Waffenrad legen"); anchors.verticalCenter: parent.verticalCenter; onClicked: bar.toWheel() }

            // Radierer
            Chips {
                visible: bar.tool === "eraser"; width: implicitWidth; anchors.verticalCenter: parent.verticalCenter
                model: [{ value: false, label: qsTr("Genau") }, { value: true, label: qsTr("Ganzer Strich") }]
                current: bar.app.cfg.eraser.whole
                onPicked: (v) => bar.app.setPart("eraser", { whole: v })
            }
            Row {
                visible: bar.tool === "eraser"; spacing: 8; height: parent.height
                NSwitch { id: only; anchors.verticalCenter: parent.verticalCenter; checked: bar.app.cfg.eraser.markerOnly; onToggled: bar.app.setPart("eraser", { markerOnly: checked }); Accessible.name: qsTr("Nur Textmarker radieren") }
                Label { text: qsTr("Nur Textmarker radieren"); anchors.verticalCenter: parent.verticalCenter }
            }
            // Tippen und Haftnotizen
            Repeater {
                model: bar.typing && bar.onNote ? bar.app.noteColors : []
                delegate: Rectangle {
                    required property var modelData
                    readonly property bool on: (bar.editStyle.size > 0 ? bar.editStyle.fill : bar.app.cfg.note.fill) === modelData
                    width: 28; height: 28; radius: 6; color: modelData; anchors.verticalCenter: parent.verticalCenter
                    border.width: on ? 3 : 1; border.color: on ? Theme.colorAccent : Theme.colorEdgeLight
                    Accessible.role: Accessible.RadioButton; Accessible.name: qsTr("Farbe des Zettels")
                    MouseArea { anchors.fill: parent; onClicked: bar.app.setText({ fill: modelData }) }
                }
            }
            Rectangle { visible: bar.typing && bar.onNote; width: 1; height: 26; color: Theme.colorDivider; anchors.verticalCenter: parent.verticalCenter }
            TextButton { visible: bar.typing; anchors.verticalCenter: parent.verticalCenter; label: bar.text.family || qsTr("Standardschrift"); family: bar.text.family || Theme.fontFamily; onClicked: bar.pickFont() }
            NStepper {
                visible: bar.typing; anchors.verticalCenter: parent.verticalCenter; from: 6; to: 144; value: Math.round(bar.text.size || 14)
                Accessible.name: qsTr("Schriftgröße")
                onCommitted: (n) => bar.app.setText({ size: n })
            }
            IconButton { visible: bar.typing; icon: "bold"; iconSize: 18; checked: !!bar.text.bold; tip: qsTr("Fett"); anchors.verticalCenter: parent.verticalCenter; onClicked: bar.app.setText({ bold: !bar.text.bold }) }
            IconButton { visible: bar.typing; icon: "italic"; iconSize: 18; checked: !!bar.text.italic; tip: qsTr("Kursiv"); anchors.verticalCenter: parent.verticalCenter; onClicked: bar.app.setText({ italic: !bar.text.italic }) }
            Repeater {
                model: bar.typing ? bar.app.cfg.text.colors : []
                delegate: Rectangle {
                    required property var modelData
                    required property int index
                    readonly property bool on: bar.text.color === modelData
                    width: 26; height: 26; radius: 13; color: modelData; anchors.verticalCenter: parent.verticalCenter
                    border.width: on ? 3 : 1; border.color: on ? Theme.colorAccent : Theme.colorEdgeLight
                    Accessible.role: Accessible.RadioButton; Accessible.name: modelData
                    MouseArea { anchors.fill: parent; anchors.margins: -4; acceptedButtons: Qt.LeftButton | Qt.RightButton
                        onClicked: (m) => { if (m.button === Qt.RightButton) { const l = bar.app.cfg.text.colors.slice(); if (l.length > 1) { l.splice(index, 1); bar.app.setPart("text", { colors: l }) } } else bar.app.setText({ color: modelData }) } }
                }
            }
            IconButton { visible: bar.typing; icon: "plus"; iconSize: 18; tip: qsTr("Farbe hinzufügen"); anchors.verticalCenter: parent.verticalCenter
                onClicked: bar.colorSheet.start(bar.text.color, (c) => { const l = bar.app.cfg.text.colors; if (!l.includes(c)) bar.app.setPart("text", { colors: l.concat([c]) }); bar.app.setText({ color: c }); bar.app.noteColor(c) }, true) }
            IconButton { visible: bar.typing && !bar.onNote; icon: "onlines"; iconSize: 20; checked: !!bar.text.aligned; tip: qsTr("Auf den Linien schreiben"); anchors.verticalCenter: parent.verticalCenter; onClicked: bar.app.setText({ aligned: !bar.text.aligned }) }
            IconButton { visible: bar.typing && !bar.onNote; icon: "frame"; iconSize: 20; checked: !!bar.text.frame; tip: qsTr("Textfeld mit Rahmen"); anchors.verticalCenter: parent.verticalCenter; onClicked: bar.app.setText({ frame: !bar.text.frame }) }
            // Lasso
            Chips {
                visible: bar.tool === "lasso" && !bar.typing; anchors.verticalCenter: parent.verticalCenter
                model: [{ value: false, label: qsTr("Freihand"), icon: "lasso" }, { value: true, label: qsTr("Rechteck"), icon: "lassorect" }]
                current: bar.app.cfg.lasso.rect
                onPicked: (v) => bar.app.setPart("lasso", { rect: v })
            }
            // Laser
            Chips {
                visible: bar.tool === "laser"; anchors.verticalCenter: parent.verticalCenter
                model: [{ value: false, label: qsTr("Punkt") }, { value: true, label: qsTr("Zeichnen") }]
                current: bar.app.cfg.laser.trail
                onPicked: (v) => bar.app.setPart("laser", { trail: v })
            }
            Repeater {
                model: bar.tool === "laser" ? ["#ff463c", "#3cff7a", "#4aa8ff", "#ff5ce1"] : []
                delegate: Rectangle {
                    required property var modelData
                    width: 26; height: 26; radius: 13; color: modelData; anchors.verticalCenter: parent.verticalCenter
                    border.width: bar.app.cfg.laser.color === modelData ? 3 : 1; border.color: bar.app.cfg.laser.color === modelData ? "#ffffff" : Theme.colorEdgeLight
                    MouseArea { anchors.fill: parent; anchors.margins: -5; onClicked: bar.app.setPart("laser", { color: modelData }) }
                }
            }
            Label { visible: bar.tool === "laser" && bar.app.cfg.laser.trail; text: qsTr("Verschwindet nach"); anchors.verticalCenter: parent.verticalCenter }
            NSlider { visible: bar.tool === "laser" && bar.app.cfg.laser.trail; width: 130; from: 0.5; to: 8; stepSize: 0.5; value: bar.app.cfg.laser.seconds; onMoved: bar.app.setPart("laser", { seconds: value }); anchors.verticalCenter: parent.verticalCenter }
            Label { visible: bar.tool === "laser" && bar.app.cfg.laser.trail; width: 34; text: Number(bar.app.cfg.laser.seconds).toLocaleString(Qt.locale(), "f", 1) + " s"; anchors.verticalCenter: parent.verticalCenter }
            Label { visible: bar.tool === "image" && !bar.typing; dim: true; text: qsTr("Antippen, dann halten und ziehen"); anchors.verticalCenter: parent.verticalCenter }
            Label { visible: bar.tool === "hand"; dim: true; text: qsTr("Blatt mit Stift oder Maus schieben"); anchors.verticalCenter: parent.verticalCenter }
        }
    }

    // Kleines Menü an einer gespeicherten Farbe oder Dicke
    Rectangle {
        id: edit
        property string kind
        property int at: -1
        property bool below: true
        function show(item, k, i) { kind = k; at = i; const p = item.mapToItem(bar, item.width / 2, 0); x = Math.max(4, Math.min(bar.width - width - 4, p.x - width / 2)); below = bar.mapToItem(null, 0, 0).y < bar.Window.height / 2; visible = true; grow.restart() }
        visible: false; z: 50
        y: below ? bar.height + 2 : -height - 2
        width: er.implicitWidth + 12; height: 44; radius: Theme.radiusMd
        color: "#F41E2B35"; border.width: 1; border.color: Theme.colorEdgeLight
        NumberAnimation { id: grow; target: edit; property: "scale"; from: 0.9; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
        Row {
            id: er; anchors.centerIn: parent
            IconButton { icon: "gel"; visible: edit.kind === "color"; tip: qsTr("Farbe ändern"); onClicked: { edit.visible = false; const t = bar.tool, i = edit.at; bar.colorSheet.start(bar.pen.colors[i], (c) => bar.app.replaceColor(t, i, c)) } }
            IconButton { icon: "check"; visible: edit.kind === "width"; tip: qsTr("Mit der jetzigen Dicke überschreiben"); onClicked: { edit.visible = false; bar.app.replaceWidth(bar.tool, edit.at, bar.size) } }
            IconButton { icon: "trash"; tip: qsTr("Entfernen"); onClicked: { edit.visible = false; if (edit.kind === "color") bar.app.removeColor(bar.tool, edit.at); else bar.app.removeWidth(bar.tool, edit.at) } }
            IconButton { icon: "close"; iconSize: 18; tip: qsTr("Schließen"); onClicked: edit.visible = false }
        }
    }
    onToolChanged: edit.visible = false
    property alias menu: edit
}

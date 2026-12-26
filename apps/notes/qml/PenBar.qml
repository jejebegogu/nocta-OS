// Zweite Zeile: bleibt stehen, solange ein Stift gewählt ist. Farben, Dicken und der stufenlose
// Regler mit Millimeterangabe; der Magnet lässt ihn alle 0,1 mm einrasten.
import QtQuick
import Nocta.Design

Item {
    id: bar
    property var app            // Main: cfg und Setzer
    property var colorSheet
    property var canvas
    signal toWheel()
    signal pickFont()
    signal suck(var done) // Pipette; done bekommt die Farbe
    // Text: zeigt das bearbeitete oder ausgewählte Feld, sonst die Vorgabe
    property var editStyle: ({})
    readonly property bool typing: tool === "text" || tool === "note" || editStyle.size > 0
    readonly property bool onNote: editStyle.size > 0 ? !!editStyle.note : tool === "note"
    readonly property var text: editStyle.size > 0 ? editStyle : app.cfg.text
    property bool upright: false   // am Seitenrand: alles untereinander
    property bool toRight: true    // Menüs klappen zum Blatt hin auf
    property bool below: true
    property bool tight: false     // schmales Fenster (hochkant): Regler kürzer, damit alles sichtbar bleibt
    readonly property real column: 104
    readonly property real wish: upright ? row.implicitHeight : row.implicitWidth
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
    function addTextColor(c) { const l = app.cfg.text.colors; if (!l.includes(c)) app.setPart("text", { colors: l.concat([c]) }); app.setText({ color: c }); app.noteColor(c) }
    // Regler läuft unten feiner: dort liegen die Schreibdicken
    function toPos(v) { return Math.sqrt(Math.max(0, v - least) / (most - least)) }
    readonly property real pos: toPos(size)
    function fromPos(p) { return least + p * p * (most - least) }

    component Split: Rectangle { width: bar.upright ? 60 : 1; height: bar.upright ? 1 : 26; color: Theme.colorDivider }
    component Swatch: Item { // Farbpunkt; zweites Tippen, Halten oder Rechtsklick öffnet das Menü
        id: sw
        property color tone
        property bool on: false
        signal hit()
        signal more()
        width: bar.upright ? 40 : 34; height: bar.upright ? 36 : 44
        Rectangle {
            anchors.centerIn: parent; width: 32; height: 32; radius: 16; color: "transparent"
            border.width: 2; border.color: Theme.colorAccent
            opacity: sw.on ? 1 : 0; scale: sw.on ? 1 : 0.6
            Behavior on opacity { NumberAnimation { duration: Theme.durationHover } }
            Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
        }
        Rectangle {
            anchors.centerIn: parent; width: 24; height: 24; radius: 12; color: sw.tone
            border.width: 1; border.color: Qt.rgba(1, 1, 1, 0.45)
            scale: dm.pressed ? 0.85 : dm.containsMouse ? 1.1 : 1
            Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
        }
        Accessible.role: Accessible.RadioButton; Accessible.name: tone
        MouseArea { id: dm; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.RightButton
            onClicked: (m) => { if (m.button === Qt.RightButton || sw.on) sw.more(); else sw.hit() }
            onPressAndHold: sw.more() }
    }
    component Set: Grid { columns: bar.upright ? 2 : 99; horizontalItemAlignment: Grid.AlignHCenter; verticalItemAlignment: Grid.AlignVCenter; columnSpacing: bar.upright ? 4 : 6; rowSpacing: 2 }

    Flickable {
        id: flick
        anchors.fill: parent; anchors.leftMargin: bar.upright ? 0 : 12; anchors.rightMargin: bar.upright ? 0 : 12
        anchors.topMargin: bar.upright ? 6 : 0; anchors.bottomMargin: bar.upright ? 6 : 0
        interactive: bar.upright ? contentHeight > height + 1 : contentWidth > width + 1
        clip: interactive
        contentWidth: bar.upright ? width : Math.max(width, row.implicitWidth); contentHeight: bar.upright ? Math.max(height, row.implicitHeight) : height
        boundsBehavior: Flickable.StopAtBounds
        Grid {
            id: row
            columns: bar.upright ? 1 : 99; spacing: bar.tight && !bar.upright ? 4 : 8
            horizontalItemAlignment: Grid.AlignHCenter; verticalItemAlignment: Grid.AlignVCenter
            x: (parent.width - width) / 2; y: bar.upright ? Math.min(18, Math.max(0, parent.height - height)) : (parent.height - height) / 2

            Set { // Farben
                visible: bar.isPen
                Repeater {
                    model: bar.isPen ? bar.pen.colors : []
                    delegate: Swatch {
                        required property var modelData
                        required property int index
                        tone: modelData; on: !!bar.pen && bar.pen.color === modelData
                        onHit: bar.app.setPen(bar.tool, { color: modelData })
                        onMore: edit.show(this, "color", index)
                    }
                }
                IconButton { icon: "plus"; iconSize: 18; tip: qsTr("Farbe hinzufügen"); onClicked: { const t = bar.tool; bar.colorSheet.start(bar.pen.color, (c) => bar.app.addColor(t, c), true) } }
                IconButton { icon: "pipette"; iconSize: 20; tip: qsTr("Pipette: Farbe von der Seite nehmen"); onClicked: { const t = bar.tool; bar.suck((c) => bar.app.addColor(t, c)) } }
            }
            Split { visible: bar.isPen }
            Set { // Dicken: Probe auf Papier, damit auch dunkle Tinte zu sehen ist
                visible: bar.sized
                Repeater {
                    model: bar.isPen ? bar.pen.widths : bar.tool === "eraser" ? bar.app.cfg.eraser.sizes : []
                    delegate: Item {
                        id: wd
                        required property var modelData
                        required property int index
                        readonly property bool on: Math.abs(bar.size - modelData) < 0.001
                        width: 46; height: 44
                        Rectangle {
                            anchors.fill: parent; anchors.margins: 1; radius: Theme.radiusMd
                            color: wd.on ? Theme.colorStateSelected : wm.containsMouse ? Theme.colorStateHover : "transparent"
                            border.width: wd.on ? 1 : 0; border.color: Theme.colorAccent
                            Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                        }
                        InkChip { x: 6; y: 6; width: 34; height: 17; tool: bar.tool; ink: bar.isPen ? bar.pen.color : "#5f7378"; size: wd.modelData }
                        Label { anchors.horizontalCenter: parent.horizontalCenter; y: 26; color: wd.on ? Theme.colorTextPrimary : Theme.colorTextSecondary; font.pixelSize: Theme.fontSizeCaption; text: Number(wd.modelData).toLocaleString(Qt.locale(), "f", wd.modelData * 10 % 1 ? 2 : 1) }
                        MouseArea {
                            id: wm; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.RightButton
                            onClicked: (m) => { if (m.button === Qt.RightButton || wd.on) edit.show(wd, "width", wd.index); else bar.setSize(wd.modelData) }
                            onPressAndHold: edit.show(wd, "width", wd.index)
                        }
                    }
                }
                IconButton { icon: "plus"; iconSize: 18; tip: qsTr("Diese Dicke speichern"); onClicked: bar.app.addWidth(bar.tool, bar.size) }
            }
            Item { // Regler, am Seitenrand aufrecht
                visible: bar.sized; width: bar.upright ? 34 : bar.tight ? 74 : 160; height: bar.upright ? 120 : 34
                NSlider {
                    id: slide
                    anchors.centerIn: parent; width: bar.upright ? 120 : bar.tight ? 74 : 160; rotation: bar.upright ? -90 : 0
                    from: 0; to: 1; value: bar.pos
                    Accessible.name: qsTr("Dicke")
                    onMoved: bar.setSize(bar.fromPos(value))
                    Connections { target: bar; function onPosChanged() { if (!slide.pressed) slide.value = bar.pos } }
                }
            }
            NTextField {
                visible: bar.sized; width: 74
                horizontalAlignment: TextInput.AlignHCenter; leftPadding: 4; rightPadding: 4
                Accessible.name: qsTr("Dicke in Millimetern")
                inputMethodHints: Qt.ImhFormattedNumbersOnly
                function shown() { return Number(bar.size).toLocaleString(Qt.locale(), "f", Math.abs(bar.size * 10 - Math.round(bar.size * 10)) > 0.001 ? 2 : 1) + " mm" }
                committedText: shown()
                onActiveFocusChanged: if (activeFocus) { text = shown().replace(" mm", ""); selectAll() } else text = shown()
                onCommitted: (t) => { const v = parseFloat(t.replace(",", ".")); if (!isNaN(v)) bar.setSize(v); text = shown(); focus = false }
            }
            Set {
                visible: bar.sized
                IconButton { icon: "magnet"; iconSize: 19; checked: bar.app.cfg.snap; tip: qsTr("Alle 0,1 mm einrasten"); onClicked: { bar.app.set({ snap: !bar.app.cfg.snap }); if (bar.app.cfg.snap) bar.setSize(bar.size) } }
                IconButton { visible: bar.isPen; icon: "wheel"; iconSize: 20; tip: qsTr("Diesen Stift ins Waffenrad legen"); onClicked: bar.toWheel() }
            }

            // Radierer
            Chips {
                visible: bar.tool === "eraser"; tight: bar.upright; width: tight ? bar.column - 12 : line + 1
                model: [{ value: false, label: qsTr("Genau") }, { value: true, label: qsTr("Ganzer Strich") }]
                current: bar.app.cfg.eraser.whole
                onPicked: (v) => bar.app.setPart("eraser", { whole: v })
            }
            NSwitch { visible: bar.tool === "eraser"; checked: bar.app.cfg.eraser.markerOnly; onToggled: bar.app.setPart("eraser", { markerOnly: checked }); Accessible.name: qsTr("Nur Textmarker radieren") }
            Hint { visible: bar.tool === "eraser"; dim: false; text: qsTr("Nur Textmarker radieren") }

            // Tippen und Haftnotizen
            Set {
                visible: bar.typing && bar.onNote
                Repeater {
                    model: bar.typing && bar.onNote ? bar.app.noteColors : []
                    delegate: Rectangle {
                        required property var modelData
                        readonly property bool on: (bar.editStyle.size > 0 ? bar.editStyle.fill : bar.app.cfg.note.fill) === modelData
                        width: 30; height: 30; radius: 6; color: modelData
                        border.width: on ? 3 : 1; border.color: on ? Theme.colorAccent : Theme.colorEdgeLight
                        Accessible.role: Accessible.RadioButton; Accessible.name: qsTr("Farbe des Zettels")
                        MouseArea { anchors.fill: parent; onClicked: bar.app.setText({ fill: modelData }) }
                    }
                }
            }
            Split { visible: bar.typing && bar.onNote }
            TextButton { visible: bar.typing; label: bar.upright ? "Aa" : bar.text.family || qsTr("Standardschrift"); family: bar.text.family || Theme.fontFamily; onClicked: bar.pickFont() }
            NStepper {
                visible: bar.typing; width: bar.upright ? 98 : 120; from: 6; to: 144; value: Math.round(bar.text.size || 14)
                Accessible.name: qsTr("Schriftgröße")
                onCommitted: (n) => bar.app.setText({ size: n })
            }
            Set {
                visible: bar.typing
                IconButton { icon: "bold"; iconSize: 18; checked: !!bar.text.bold; tip: qsTr("Fett"); onClicked: bar.app.setText({ bold: !bar.text.bold }) }
                IconButton { icon: "italic"; iconSize: 18; checked: !!bar.text.italic; tip: qsTr("Kursiv"); onClicked: bar.app.setText({ italic: !bar.text.italic }) }
            }
            Set {
                visible: bar.typing
                Repeater {
                    model: bar.typing ? bar.app.cfg.text.colors : []
                    delegate: Swatch {
                        required property var modelData
                        required property int index
                        tone: modelData; on: bar.text.color === modelData
                        onHit: bar.app.setText({ color: modelData })
                        onMore: edit.show(this, "text", index)
                    }
                }
                IconButton { icon: "plus"; iconSize: 18; tip: qsTr("Farbe hinzufügen")
                    onClicked: bar.colorSheet.start(bar.text.color, bar.addTextColor, true) }
                IconButton { icon: "pipette"; iconSize: 20; tip: qsTr("Pipette: Farbe von der Seite nehmen"); onClicked: bar.suck(bar.addTextColor) }
            }
            Set {
                visible: bar.typing && !bar.onNote
                IconButton { icon: "onlines"; iconSize: 20; checked: !!bar.text.aligned; tip: qsTr("Auf den Linien schreiben"); onClicked: bar.app.setText({ aligned: !bar.text.aligned }) }
                IconButton { icon: "frame"; iconSize: 20; checked: !!bar.text.frame; tip: qsTr("Textfeld mit Rahmen"); onClicked: bar.app.setText({ frame: !bar.text.frame }) }
            }
            // Lasso
            Chips {
                visible: bar.tool === "lasso" && !bar.typing; tight: bar.upright; width: tight ? bar.column - 12 : line + 1
                model: [{ value: false, label: qsTr("Freihand"), icon: bar.upright ? "" : "lasso" }, { value: true, label: qsTr("Rechteck"), icon: bar.upright ? "" : "lassorect" }]
                current: bar.app.cfg.lasso.rect
                onPicked: (v) => bar.app.setPart("lasso", { rect: v })
            }
            // Laser
            Chips {
                visible: bar.tool === "laser"; tight: bar.upright; width: tight ? bar.column - 12 : line + 1
                model: [{ value: false, label: qsTr("Punkt") }, { value: true, label: qsTr("Zeichnen") }]
                current: bar.app.cfg.laser.trail
                onPicked: (v) => bar.app.setPart("laser", { trail: v })
            }
            Set {
                visible: bar.tool === "laser"
                Repeater {
                    model: bar.tool === "laser" ? ["#ff463c", "#3cff7a", "#4aa8ff", "#ff5ce1"] : []
                    delegate: Swatch { required property var modelData; tone: modelData; on: bar.app.cfg.laser.color === modelData; onHit: bar.app.setPart("laser", { color: modelData }) }
                }
            }
            Hint { visible: bar.tool === "laser" && bar.app.cfg.laser.trail; dim: false; text: qsTr("Verschwindet nach") }
            NSlider { visible: bar.tool === "laser" && bar.app.cfg.laser.trail; width: bar.upright ? 92 : 130; from: 0.5; to: 8; stepSize: 0.5; value: bar.app.cfg.laser.seconds; onMoved: bar.app.setPart("laser", { seconds: value }) }
            Label { visible: bar.tool === "laser" && bar.app.cfg.laser.trail; width: 34; text: Number(bar.app.cfg.laser.seconds).toLocaleString(Qt.locale(), "f", 1) + " s" }
            Hint { visible: bar.tool === "image" && !bar.typing; text: qsTr("Antippen, dann halten und ziehen") }
            Hint { visible: bar.tool === "hand"; text: qsTr("Blatt mit Stift oder Maus schieben") }
        }
    }
    component Hint: Label { dim: true; color: Theme.colorTextSecondary; width: bar.upright ? bar.column - 12 : undefined; wrapMode: bar.upright ? Text.Wrap : Text.NoWrap; horizontalAlignment: Text.AlignHCenter }

    // Kleines Menü an einer gespeicherten Farbe oder Dicke
    Item {
        id: edit
        property string kind
        property int at: -1
        function show(item, k, i) {
            kind = k; at = i
            const p = item.mapToItem(bar, item.width / 2, item.height / 2)
            x = bar.upright ? (bar.toRight ? bar.width + 10 : -60 - width) : Math.max(4, Math.min(bar.width - width - 4, p.x - width / 2))
            y = bar.upright ? Math.max(4, p.y - height / 2) : bar.below ? bar.height + 10 : -58 - height
            visible = true; grow.restart()
        }
        visible: false; z: 50
        width: er.implicitWidth + 12; height: 46
        Glass { canvas: bar.canvas; radius: Theme.radiusLg; at: Qt.point(edit.x + edit.y, bar.width) }
        MouseArea { anchors.fill: parent }
        NumberAnimation { id: grow; target: edit; property: "scale"; from: 0.9; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
        Row {
            id: er; anchors.centerIn: parent
            IconButton { icon: "gel"; visible: edit.kind !== "width"; tip: qsTr("Farbe ändern"); onClicked: { edit.visible = false; const t = bar.tool, i = edit.at
                if (edit.kind === "color") bar.colorSheet.start(bar.pen.colors[i], (c) => bar.app.replaceColor(t, i, c))
                else bar.colorSheet.start(bar.app.cfg.text.colors[i], (c) => { const l = bar.app.cfg.text.colors.slice(); l[i] = c; bar.app.setPart("text", { colors: l }); bar.app.setText({ color: c }); bar.app.noteColor(c) }) } }
            IconButton { icon: "check"; visible: edit.kind === "width"; tip: qsTr("Mit der jetzigen Dicke überschreiben"); onClicked: { edit.visible = false; bar.app.replaceWidth(bar.tool, edit.at, bar.size) } }
            IconButton { icon: "trash"; tip: qsTr("Entfernen"); onClicked: { edit.visible = false
                if (edit.kind === "color") bar.app.removeColor(bar.tool, edit.at)
                else if (edit.kind === "width") bar.app.removeWidth(bar.tool, edit.at)
                else { const l = bar.app.cfg.text.colors.slice(); if (l.length > 1) { l.splice(edit.at, 1); bar.app.setPart("text", { colors: l }) } } } }
            IconButton { icon: "close"; iconSize: 18; tip: qsTr("Schließen"); onClicked: edit.visible = false }
        }
    }
    onToolChanged: edit.visible = false
    onUprightChanged: edit.visible = false
    property alias menu: edit
}

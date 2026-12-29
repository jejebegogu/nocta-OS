// Ein geöffnetes Notizbuch: Kopfzeile, Werkzeuge, zweite Zeile, Blatt
import QtQuick
import Nocta.Design
import Nocta.Notes

Item {
    id: e
    property var app
    property string path: ""
    property alias canvas: canvas
    signal closed()
    readonly property bool current: visible && app.pane === e // von zweien nebeneinander die, in der man arbeitet
    readonly property bool narrow: width < 600                // Handy hochkant oder schmale Hälfte
    property bool barHere: true                               // Werkzeuge schweben nur über einer
    function bar() { if (!canvas.busy) barHere = current }     // nie unter dem schreibenden Stift auftauchen
    onCurrentChanged: bar()

    function open(p) {
        const was = path
        const err = canvas.openNotebook(p)
        if (was) library.savePreview(was)
        if (err) { app.say(err); if (was) { path = ""; closed() } return false }
        path = p
        canvas.forceActiveFocus()
        return true
    }
    function leave() {
        if (vocab.visible) vocab.close()
        sums.close(); sums.pill.visible = false
        strip.shown = false; wheel.close(); canvas.ruler = 0
        const p = path
        canvas.closeNotebook()
        library.savePreview(p)
        path = ""
        closed()
    }
    function insert(file, asPages, page) { const err = canvas.insertFile(file, asPages, page || 0); if (err) app.say(err); else if (!asPages) app.choose("image") }
    function goBack() {
        if (canvas.busy) return // Hand am Rand beim Schreiben
        const s = [colors, paper, settings, adding, more, exporting, fonts, pipette, vocab].find(x => x.visible)
        if (s) s.close()
        else if (sums.card.visible) sums.close()
        else if (wheel.visible) wheel.close()
        else if (canvas.editing) canvas.finishEdit()
        else if (canvas.selected) canvas.clearSelection()
        else if (strip.shown) strip.shown = false
        else leave()
    }
    readonly property bool covered: more.visible || colors.visible || paper.visible || settings.visible || adding.visible || exporting.visible || fonts.visible || vocab.visible

    Shortcut { sequence: "Ctrl+Z"; enabled: e.current && !e.covered; onActivated: canvas.undo() }
    Shortcut { sequences: ["Ctrl+Shift+Z", "Ctrl+Y"]; enabled: e.current && !e.covered; onActivated: canvas.redo() }
    Shortcut { sequence: "Ctrl+V"; enabled: e.current && !e.covered && canvas.activeFocus; onActivated: { canvas.paste(); if (canvas.selected && app.cfg.tool !== "lasso") app.choose("image") } }
    Shortcut { sequence: "Ctrl+C"; enabled: e.current && canvas.selected && canvas.activeFocus; onActivated: canvas.copySelection() }
    Shortcut { sequence: "Ctrl+X"; enabled: e.current && canvas.selected && canvas.activeFocus; onActivated: canvas.cutSelection() }
    Shortcut { sequence: "Ctrl+D"; enabled: e.current && canvas.selected; onActivated: canvas.duplicateSelection() }
    Shortcut { sequences: ["Delete", "Backspace"]; enabled: e.current && canvas.selected && canvas.activeFocus; onActivated: canvas.deleteSelection() }
    Shortcut { sequence: "Escape"; enabled: e.current && !e.covered; onActivated: { if (pipette.visible) pipette.close(); else if (wheel.visible) wheel.close(); else if (canvas.editing) canvas.finishEdit(); else if (canvas.selected) canvas.clearSelection(); else if (strip.shown) strip.shown = false } }
    Shortcut { sequences: ["PgDown"]; enabled: e.current && !e.covered; onActivated: canvas.horizontal ? canvas.turn(1) : canvas.goToPage(canvas.currentPage + 1) }
    Shortcut { sequences: ["PgUp"]; enabled: e.current && !e.covered; onActivated: canvas.horizontal ? canvas.turn(-1) : canvas.goToPage(canvas.currentPage - 1) }
    Shortcut { sequence: "Ctrl+0"; enabled: e.current; onActivated: canvas.fitPage() }
    Shortcut { sequences: ["Ctrl++", "Ctrl+="]; enabled: e.current; onActivated: canvas.zoomTo(canvas.zoomPercent * 1.25) }
    Shortcut { sequence: "Ctrl+-"; enabled: e.current; onActivated: canvas.zoomTo(canvas.zoomPercent / 1.25) }
    Shortcut { sequence: "Ctrl+S"; enabled: e.current; onActivated: { canvas.saveNow(); app.say(qsTr("Gespeichert")) } }

    // Kopfzeile
    Item {
        id: top
        width: parent.width; height: 46
        Row {
            x: 6; anchors.verticalCenter: parent.verticalCenter
            IconButton { icon: e.app.split ? "close" : "back"; tip: e.app.split ? qsTr("Diese Seite schließen") : qsTr("Zu den Notizbüchern"); onClicked: e.leave() }
            IconButton { icon: "pages"; tip: qsTr("Seitenübersicht"); checked: strip.shown; visible: !canvas.infinite && !e.narrow; onClicked: strip.shown = !strip.shown }
            IconButton { icon: "undo"; tip: qsTr("Rückgängig"); enabled: canvas.canUndo; onClicked: canvas.undo() }
            IconButton { icon: "redo"; tip: qsTr("Wiederholen"); enabled: canvas.canRedo; onClicked: canvas.redo() }
        }
        Text {
            anchors.centerIn: parent; width: Math.max(0, parent.width - 640); horizontalAlignment: Text.AlignHCenter; elide: Text.ElideRight; visible: width > 60
            text: e.path ? library.title(e.path) : ""; color: e.current ? Theme.colorTextPrimary : Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg; font.weight: Font.DemiBold
        }
        Rectangle { visible: e.app.split && e.current; anchors.horizontalCenter: parent.horizontalCenter; y: 1; width: Math.min(120, parent.width / 3); height: 3; radius: 1.5; color: Theme.colorAccent }
        Row {
            anchors { right: parent.right; rightMargin: 6; verticalCenter: parent.verticalCenter }
            TextButton { visible: canvas.pageKind === "vocab"; icon: "cards"; label: qsTr("Üben"); main: true; anchors.verticalCenter: parent.verticalCenter; onClicked: vocab.open() }
            IconButton { icon: "wheel"; tip: qsTr("Waffenrad"); visible: !e.narrow; onClicked: wheel.open(canvas.width / 2, canvas.height / 2) }
            IconButton { icon: canvas.horizontal ? "scroll" : "flip"; visible: !canvas.infinite && !e.narrow; tip: canvas.horizontal ? qsTr("Nach unten scrollen") : qsTr("Seiten umblättern"); onClicked: canvas.horizontal = !canvas.horizontal }
            IconButton { icon: "beside"; tip: e.app.split ? qsTr("Anderes Notizbuch hier öffnen") : qsTr("Daneben öffnen"); visible: !e.narrow; onClicked: e.app.chooseBook(e) }
            IconButton { icon: "plus"; tip: qsTr("Einfügen"); onClicked: adding.open() }
            IconButton { icon: "paper"; tip: qsTr("Papier"); visible: !e.narrow; onClicked: paper.start(canvas.currentPage) }
            IconButton { icon: "export"; tip: qsTr("Exportieren"); visible: !e.narrow; onClicked: exporting.open() }
            IconButton { icon: "gear"; tip: qsTr("Einstellungen"); visible: !e.narrow; onClicked: settings.open() }
            IconButton { icon: "more"; tip: qsTr("Mehr"); visible: e.narrow; onClicked: more.open() } // schmal: der Rest als Liste
        }
    }
    NoteCanvas {
        clip: true
        id: canvas
        y: top.height; width: parent.width; height: parent.height - y
        insets: panel.room
        readonly property bool current: e.current
        onActiveFocusChanged: if (activeFocus) e.app.focusPane(e)
        onPointerChanged: if (e.barHere !== e.current) e.bar()
        readonly property var c: e.app.cfg
        tool: e.app.isPen(c.tool) ? "pen" : c.tool
        penKind: e.app.isPen(c.tool) ? c.tool : "gel"
        penColor: e.app.isPen(c.tool) ? c.pens[c.tool].color : "#1c2733"
        penWidth: e.app.isPen(c.tool) ? c.pens[c.tool].width : 0.5
        stabilize: c.stabilize; pressureGain: c.gain; straighten: c.straighten
        eraserSize: c.eraser.size; eraserMode: c.eraser.mode; eraserMarkerOnly: c.eraser.markerOnly
        lassoRect: c.lasso.rect; laserTrail: c.laser.trail; laserSeconds: c.laser.seconds; laserColor: c.laser.color
        palmMode: c.palm; fingerDraw: c.finger; math: c.math; decimalSign: c.decimalSign; soundVolume: c.sound
        penToOverlay: wheel.visible
        textStyle: Object.assign({}, c.text, { fill: c.note.fill, family: c.text.family || Theme.fontFamily })
        onEditStarted: { e.app.choose(editStyle.note ? "note" : "text"); typing.begin() }
        Keys.onPressed: (k) => { // einfach lostippen
            if (!open || editing || selected || e.covered || !k.text || k.text < " " || k.text === "\u007f" || (k.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier))) return
            e.app.choose("text"); typeText(k.text); k.accepted = true
        }
        covers: [colors, paper, settings, adding, more, exporting, fonts, vocab, pipette, sums.card, sums.pill, typing, strip, frame.tools, addPill, scroll, panel, panel.penbar.menu].concat(e.app.covers)
        onMessage: (t) => e.app.say(t)
        onMathCard: (line, box) => sums.show(line, box)
        onDecimalSignChanged: if (decimalSign !== e.app.cfg.decimalSign) e.app.set({ decimalSign: decimalSign })
        onMathDone: (text, box) => sums.said(text, box)
        onMathOffer: (line, text, box) => sums.offer(line, text, box)
        property string before: ""
        onPenButton: (down, pos) => {
            const what = e.app.cfg.button
            if (what === "wheel") { if (down) { if (wheel.visible) wheel.close(); else wheel.open(pos.x, pos.y) } else wheel.released(pos.x, pos.y) }
            else if (what === "undo") { if (down) canvas.undo() }
            else if (what === "swap") { if (down) e.app.choose(e.app.previous || "eraser") }
            else if (down) { before = e.app.cfg.tool; e.app.choose("lasso") }
        }
        onOverlayPen: (phase, pos) => { if (phase === 3) wheel.tap(pos.x, pos.y); else wheel.hover(pos.x, pos.y) }

        TextBox { id: typing; canvas: canvas }
        Rectangle { // Feld wird aufgezogen
            visible: canvas.draft.width > 0; x: canvas.draft.x; y: canvas.draft.y; width: canvas.draft.width; height: canvas.draft.height; radius: 4
            color: canvas.tool === "note" ? Qt.alpha(e.app.cfg.note.fill, 0.7) : "#225EE8D2"; border.width: 1.5; border.color: Theme.colorGlowLagoon
        }
        RulerItem { visible: canvas.ruler > 0; kind: canvas.ruler || 1; pxPerMm: canvas.pxPerMm; x: canvas.rulerPos.x - width / 2; y: canvas.rulerPos.y - height / 2; rotation: canvas.rulerAngle }
        Rectangle { // Winkel des Lineals
            visible: canvas.ruler > 0; x: canvas.rulerPos.x - width / 2; y: canvas.rulerPos.y - (canvas.ruler === 2 ? 26 * canvas.pxPerMm + 34 : 13)
            width: 58; height: 26; radius: 13; color: "#E617222A"
            Label { anchors.centerIn: parent; text: Math.round(((-canvas.rulerAngle % 180) + 180) % 180) + "°" }
        }
        Rectangle { // Radierer in echter Größe
            visible: canvas.erasing && canvas.pointerShown
            readonly property real d: Math.max(8, canvas.eraserSize * canvas.pxPerMm)
            x: canvas.pointerPos.x - d / 2; y: canvas.pointerPos.y - d / 2; width: d; height: d; radius: d / 2
            color: "#33ffffff"; border.width: 1.5; border.color: "#99505a60"
        }
        Item { // Wo der schwebende Stift aufsetzt: Ring um einen Punkt in Farbe und Dicke des Stifts
            id: aim
            visible: canvas.penShown && !canvas.erasing && !canvas.laserDot && !canvas.busy
            readonly property bool ink: canvas.tool === "pen"
            readonly property real dot: ink ? Math.max(2.5, canvas.penWidth * canvas.pxPerMm) : 3
            readonly property real ring: Math.max(17, dot + 11)
            x: canvas.pointerPos.x; y: canvas.pointerPos.y
            Rectangle { width: aim.ring + 3; height: width; radius: width / 2; x: -width / 2; y: -width / 2; color: "transparent"; border.width: 1.5; border.color: "#80041e22"; antialiasing: true }
            Rectangle { width: aim.ring; height: width; radius: width / 2; x: -width / 2; y: -width / 2; color: "#1f5ee8d2"; border.width: 1.8; border.color: Theme.colorAccent; antialiasing: true }
            Rectangle { width: aim.dot; height: width; radius: width / 2; x: -width / 2; y: -width / 2; color: aim.ink ? canvas.penColor : Theme.colorGlowLagoon; opacity: aim.ink && canvas.penKind === "highlighter" ? 0.6 : 1; antialiasing: true }
        }
        Item { // Laserpunkt
            visible: canvas.laserDot; x: canvas.pointerPos.x; y: canvas.pointerPos.y
            Repeater { model: [[34, 0.16], [20, 0.4], [11, 0.95]]; delegate: Rectangle { required property var modelData; width: modelData[0]; height: width; radius: width / 2; x: -width / 2; y: -width / 2; color: e.app.cfg.laser.color; opacity: modelData[1] } }
            Rectangle { width: 5; height: 5; radius: 2.5; x: -2.5; y: -2.5; color: "#ffffff" }
        }
        SelectionFrame { id: frame; canvas: canvas; app: e.app; colorSheet: colors }
        TextButton {
            id: addPill
            visible: canvas.open && canvas.endY < canvas.height && !canvas.infinite && !canvas.horizontal
            x: (canvas.width - width) / 2; y: canvas.endY + 34
            icon: "plus"; label: qsTr("Seite anfügen"); onClicked: canvas.addPage(canvas.pageCount - 1)
        }
        Panel {
            id: panel
            opacity: e.barHere ? 1 : 0; visible: opacity > 0
            Behavior on opacity { NumberAnimation { duration: Theme.durationNormal } }
            app: e.app; canvas: canvas; leftEdge: strip.shown ? strip.width + strip.x0 : 0
            penbar { canvas: canvas; colorSheet: colors; editStyle: canvas.editing || canvas.selectedText ? canvas.editStyle : ({}); onPickFont: fonts.start(); onSuck: (f) => pipette.start(f); onToWheel: wheel.open(canvas.width / 2, canvas.height / 2, true) }
        }
        PageStrip { id: strip; canvas: canvas; onPaper: (p) => paper.start(p) }

        Item { // Schnellscroller am Rand
            id: scroll
            visible: canvas.scrollSize < 0.995 && !canvas.infinite; opacity: sm.containsMouse || sm.pressed ? 1 : 0.55
            anchors { right: parent.right; top: parent.top; bottom: parent.bottom; topMargin: 6; bottomMargin: 44 } width: 18
            readonly property real grip: Math.max(44, canvas.scrollSize * height)
            Rectangle { x: 8; width: sm.pressed ? 8 : 5; radius: width / 2; height: scroll.grip; color: sm.pressed ? Theme.colorAccent : "#B08FA4A9"
                y: (scroll.height - scroll.grip) * Math.min(1, canvas.scrollPosition / Math.max(0.0001, 1 - canvas.scrollSize)) }
            MouseArea { id: sm; anchors.fill: parent; hoverEnabled: true; preventStealing: true
                function go(m) { canvas.scrollToFraction(Math.max(0, Math.min(1, (m.y - scroll.grip / 2) / Math.max(1, scroll.height - scroll.grip))) * (1 - (canvas.horizontal ? 0 : canvas.scrollSize))) }
                onPressed: (m) => go(m); onPositionChanged: (m) => { if (pressed) go(m) } }
        }
        Item { // Seitenzahl unten rechts
            Glass { canvas: canvas; radius: 14 }
            readonly property bool pushed: panel.y + panel.height > parent.height - 48 && panel.x + panel.width > parent.width - width - 40 // Leiste liegt in der Ecke
            x: parent.width - width - (pushed && panel.upright ? parent.width - panel.x + 10 : 24); y: parent.height - height - (pushed && !panel.upright ? parent.height - panel.y + 8 : 12)
            visible: canvas.open; width: pn.implicitWidth + 24; height: 28
            Label { id: pn; anchors.centerIn: parent; text: canvas.infinite ? canvas.zoomPercent + " %" : (canvas.currentPage + 1) + "/" + canvas.pageCount; font.weight: Font.Medium }
        }
        MathCard { id: sums; canvas: canvas }
        Pipette { id: pipette; canvas: canvas }
        Wheel { id: wheel; app: e.app; canvas: canvas; onPicked: (s) => e.app.useSlot(s) }
    }
    DropArea { // Dateien aus dem Dateimanager
        anchors.fill: canvas
        onDropped: (d) => { e.app.focusPane(e); if (d.hasUrls) { for (const u of d.urls) e.app.offer(decodeURIComponent(u.toString().replace(/^file:\/\//, ""))); d.accept() } }
    }

    Vocab { id: vocab; canvas: canvas }
    Sheet {
        id: paper
        property int page: 0
        title: qsTr("Papier"); cardWidth: 556
        function start(p) { page = p; form.value = Object.assign({ texture: false, fabric: false, textureStrength: 0.5, margin: false, infinite: false }, canvas.pageStyle(p)); open() }
        PaperForm { id: form; width: parent.width; colorSheet: colors; sizes: false }
        buttons: [
            TextButton { visible: canvas.pageCount > 1; label: qsTr("Für alle Seiten"); onClicked: { canvas.setPageStyle(paper.page, form.value, true); paper.close() } },
            TextButton { visible: !canvas.infinite; label: qsTr("Als neue Seite"); onClicked: { canvas.addPage(paper.page, form.value); paper.close() } },
            TextButton { label: qsTr("Übernehmen"); main: true; onClicked: { canvas.setPageStyle(paper.page, form.value, false); paper.close() } }
        ]
    }
    Sheet {
        id: adding
        title: qsTr("Einfügen"); cardWidth: 420
        component Entry: Rectangle {
            property string icon
            property string label
            property string sub
            signal hit()
            width: parent.width; height: 58; radius: Theme.radiusMd; color: am.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.04)
            Behavior on color { ColorAnimation { duration: Theme.durationHover } }
            Icon { x: 16; anchors.verticalCenter: parent.verticalCenter; name: parent.icon; width: 24; height: 24; color: Theme.colorAccent }
            Column { x: 56; width: parent.width - 66; anchors.verticalCenter: parent.verticalCenter; spacing: 2; Label { width: parent.width; text: parent.parent.label } Label { width: parent.width; dim: true; visible: text !== ""; text: parent.parent.sub } }
            MouseArea { id: am; anchors.fill: parent; hoverEnabled: true; onClicked: { adding.close(); more.close(); parent.hit() } }
            Accessible.role: Accessible.Button; Accessible.name: label
        }
        Entry { icon: "image"; label: qsTr("Bild oder PDF"); sub: qsTr("Auf das Blatt oder als eigene Seiten"); onHit: library.pick("insert", "open", qsTr("Bild oder PDF einfügen"), e.app.globs) }
        Entry { icon: "paste"; label: qsTr("Aus der Zwischenablage"); sub: qsTr("Bild oder kopierte Tinte"); enabled: canvas.canPaste; opacity: enabled ? 1 : 0.4; onHit: { canvas.paste(); if (canvas.selected) e.app.choose("image") } }
        Entry { visible: !canvas.infinite; icon: "paperplus"; label: qsTr("Neue Seite"); sub: qsTr("Gleiches Papier, hinter dieser Seite"); onHit: canvas.addPage(canvas.currentPage) }
        Entry { visible: !canvas.infinite; icon: "cards"; label: qsTr("Vokabelseite"); sub: qsTr("Links das Wort, rechts die Übersetzung, dann üben"); onHit: canvas.addPage(canvas.currentPage, Object.assign({}, canvas.pageStyle(canvas.currentPage), { kind: "vocab", spacing: 14 })) }
        Entry { icon: "ruler"; label: qsTr("Lineal"); sub: qsTr("Mit einem Finger schieben, mit zweien drehen"); onHit: canvas.ruler = 1 }
        Entry { icon: "geo"; label: qsTr("Geodreieck"); sub: qsTr("Striche an der Kante werden gerade"); onHit: canvas.ruler = 2 }
    }
    Sheet {
        id: more
        title: e.path ? library.title(e.path) : ""; cardWidth: 420
        Entry { visible: !canvas.infinite; icon: "pages"; label: qsTr("Seitenübersicht"); onHit: strip.shown = !strip.shown }
        Entry { icon: "wheel"; label: qsTr("Waffenrad"); onHit: wheel.open(canvas.width / 2, canvas.height / 2) }
        Entry { visible: !canvas.infinite; icon: canvas.horizontal ? "scroll" : "flip"; label: canvas.horizontal ? qsTr("Nach unten scrollen") : qsTr("Seiten umblättern"); onHit: canvas.horizontal = !canvas.horizontal }
        Entry { icon: "beside"; label: e.app.split ? qsTr("Anderes Notizbuch hier öffnen") : qsTr("Daneben öffnen"); onHit: e.app.chooseBook(e) }
        Entry { icon: "paper"; label: qsTr("Papier"); onHit: paper.start(canvas.currentPage) }
        Entry { icon: "export"; label: qsTr("Exportieren"); onHit: exporting.open() }
        Entry { icon: "gear"; label: qsTr("Einstellungen"); onHit: settings.open() }
    }
    Sheet {
        id: exporting
        title: qsTr("Exportieren"); cardWidth: 420
        property string format: "pdf"
        property bool all: true
        Label { dim: true; text: qsTr("Format") }
        Chips { width: parent.width; model: [{ value: "pdf", label: qsTr("PDF") }, { value: "png", label: qsTr("PNG") }]; current: exporting.format; onPicked: (v) => exporting.format = v }
        Label { dim: true; text: qsTr("Umfang") }
        Chips { width: parent.width; model: [{ value: true, label: qsTr("Ganzes Notizbuch") }, { value: false, label: qsTr("Nur diese Seite") }]; current: exporting.all; onPicked: (v) => exporting.all = v }
        Label { visible: exporting.format === "png" && exporting.all && canvas.pageCount > 1; width: parent.width; wrapMode: Text.Wrap; dim: true; text: qsTr("Jede Seite wird ein eigenes Bild mit der Seitenzahl im Namen.") }
        buttons: [
            TextButton { label: qsTr("Abbrechen"); onClicked: exporting.close() },
            TextButton { label: qsTr("Speichern unter"); main: true; onClicked: { exporting.close(); canvas.saveNow()
                library.pick("export", "save", qsTr("Notizbuch exportieren"), ["*." + exporting.format], library.title(e.path) + "." + exporting.format) } }
        ]
        function run(target) {
            if (!target.toLowerCase().endsWith("." + format)) target += "." + format
            library.exportNotebook(e.path, format, target, all ? 0 : canvas.currentPage, all ? canvas.pageCount - 1 : canvas.currentPage)
        }
    }
    function runExport(target) { exporting.run(target) }
    Sheet {
        id: fonts
        title: qsTr("Schriftart"); cardWidth: 420
        property var all: []
        function start() { if (!all.length) all = Qt.fontFamilies().filter(f => !/^(Noto (Sans|Serif|Naskh|Nastaliq|Kufi|Rashi) (?!Mono$|Display$)|Symbol|D050000L|Standard Symbols)/.test(f) && f[0] !== "."); find.text = ""; open() }
        NTextField { id: find; width: parent.width; height: 36; placeholderText: qsTr("Suchen") }
        ListView {
            width: parent.width; height: 360; clip: true
            model: [""].concat(fonts.all).filter(f => f.toLowerCase().includes(find.text.trim().toLowerCase()))
            delegate: Rectangle {
                required property var modelData
                readonly property bool on: (e.app.cfg.text.family || "") === modelData
                width: ListView.view.width; height: 42; radius: Theme.radiusSm; color: on ? Theme.colorStateSelected : fo.containsMouse ? Theme.colorStateHover : "transparent"
                Text { x: 12; width: parent.width - 24; elide: Text.ElideRight; anchors.verticalCenter: parent.verticalCenter; text: modelData || qsTr("Standardschrift"); color: Theme.colorTextPrimary; font.family: modelData || Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg }
                MouseArea { id: fo; anchors.fill: parent; hoverEnabled: true; onClicked: { fonts.close(); e.app.setText({ family: modelData || Theme.fontFamily }); if (canvas.editing) typing.focusText() } }
            }
        }
    }
    SettingsSheet { id: settings; app: e.app }
    ColorSheet { id: colors; recent: e.app.cfg.recent; z: 110 }
    Item { anchors.fill: parent; z: 500; PointHandler { acceptedButtons: Qt.AllButtons; onActiveChanged: if (active) e.app.focusPane(e) } } // schaut nur zu
}

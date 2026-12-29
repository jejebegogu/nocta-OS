// Dateiauswahl für andere Apps (Öffnen, Speichern unter, Ordner wählen) im Look von Dateien.
// Kommt über das Desktop-Portal (nocta-portal, D-135), wenn Claude, Firefox oder eine Flatpak-App
// nach einer Datei fragt. Ergebnis geht über pick.accept() an das Portal zurück.
import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Qt.labs.folderlistmodel
import Nocta.Design
import Nocta.Files 1.0
import "Selection.js" as Selection

Window {
    id: win
    width: 940; height: 600
    minimumWidth: 640; minimumHeight: 420
    visible: true
    title: pick.title
    color: "transparent"

    readonly property bool saving: pick.mode === "save"
    readonly property bool folders: pick.mode === "folder"
    property string dir: pick.startDir
    property var back: []
    property var selected: ({})
    property int selCount: 0
    property string anchorPath: ""    // Umschalt+Klick wählt von hier aus
    property int filter: pick.filterIndex
    property string confirmPath: ""   // Speichern: vorhandene Datei ersetzen?
    property string message: ""
    readonly property var places: fs.places()
    readonly property var drives: fs.drives

    function go(p) { if (p === dir || !pick.isDir(p)) return; back = back.concat([dir]); dir = p; clearSel(); model.clearFilter(); search.text = "" }
    function goBack() { if (back.length) { const p = back[back.length - 1]; back = back.slice(0, -1); dir = p; clearSel(); model.clearFilter(); search.text = "" } }
    function clearSel() { selected = ({}); selCount = 0 }
    function select(p, add) {
        const s = add && pick.multiple ? Object.assign({}, selected) : ({})
        if (add && s[p]) delete s[p]; else s[p] = true
        selected = s; selCount = Object.keys(s).length; anchorPath = p
        // Speichern: angeklickte Datei übernimmt ihren Namen ins Namensfeld
        if (saving && !pick.isDir(p)) nameField.text = fs.nameOf(p)
    }
    function setSelection(s) {
        const ps = Object.keys(s)
        selected = s; selCount = ps.length
        if (!s[anchorPath]) anchorPath = ps.length ? ps[0] : ""
    }
    // Neuer Ordner: Knopf, Rechtsklick und Strg+Umschalt+N. Danach ist er offen und damit das Ziel
    readonly property bool makes: saving || folders
    function newFolder() { if (makes && confirmPath === "") { viewPanel.close(); menu.visible = false; folderCard.open(dir) } }
    function focusBack() { if (saving) nameField.forceActiveFocus(); else grid.forceActiveFocus() }
    function say(t) { message = t; msgTimer.restart() }
    Timer { id: msgTimer; interval: 3000; onTriggered: win.message = "" }

    readonly property bool canAccept: saving ? nameField.text.trim() !== "" : folders ? true : selFiles().length > 0
    function selFiles() { return Object.keys(selected).filter(p => !pick.isDir(p)) }
    function accept() {
        if (saving) {
            const name = nameField.text.trim()
            if (!name || name.indexOf("/") >= 0) { say(qsTr("Bitte einen gültigen Dateinamen eingeben")); return }
            const p = (dir === "/" ? "" : dir) + "/" + name
            if (pick.isDir(p)) { go(p); nameField.text = ""; return }
            if (pick.exists(p) && confirmPath !== p) { confirmPath = p; return }
            pick.accept([p], filter)
        } else if (folders) {
            const s = Object.keys(selected).filter(p => pick.isDir(p))
            pick.accept([s.length === 1 ? s[0] : dir], -1)
        } else {
            const s = Object.keys(selected)
            if (s.length === 1 && pick.isDir(s[0])) { go(s[0]); return }
            const files = selFiles()
            if (files.length) { files.forEach(p => fs.noteOpened(p)); pick.accept(files, filter) }
        }
    }

    Shortcut { sequence: "Escape"; onActivated: menu.visible ? menu.visible = false : folderCard.visible ? folderCard.close() : viewPanel.visible ? viewPanel.close() : win.confirmPath !== "" ? win.confirmPath = "" : pick.cancel() }
    Shortcut { sequence: "Alt+Left"; onActivated: win.goBack() }
    Shortcut { sequence: "Alt+Up"; onActivated: win.go(fs.parentOf(win.dir)) }
    Shortcut { sequence: "Ctrl+Shift+N"; onActivated: win.newFolder() }
    Shortcut { sequence: "Ctrl+L"; onActivated: search.forceActiveFocus() }
    onClosing: pick.cancel()

    FolderListModel {
        id: folder
        folder: "file://" + win.dir
        showDirsFirst: true
        showFiles: !win.folders
        showHidden: false
        sortCaseSensitive: false
        caseSensitive: false
        nameFilters: {
            const f = pick.filters[win.filter]
            return f && !win.folders ? f.globs : ["*"]
        }
    }
    // Sortiert und filtert, was im Ordner liegt (D-201). Was der Filter verbirgt, bleibt nie ausgewählt
    FileView {
        id: model
        files: folder; dir: win.dir
        onFilterChanged: { if (!text && search.text) search.text = ""; win.clearSel(); grid.currentIndex = -1 }
    }

    RowLayout {
        anchors.fill: parent
        spacing: 0

        // Seitenleiste mit Orten und Laufwerken (wie in Dateien)
        Rectangle {
            Layout.fillHeight: true; Layout.preferredWidth: 200
            color: Qt.rgba(0, 0, 0, 0.14)
            Rectangle { anchors.right: parent.right; width: 1; height: parent.height; color: Theme.colorDivider }
            Column {
                anchors.fill: parent; anchors.margins: Theme.spacingMd
                spacing: 2
                Text {
                    text: qsTr("Orte"); color: Theme.colorTextTertiary; leftPadding: Theme.spacingSm; bottomPadding: Theme.spacingXs; topPadding: Theme.spacingXs
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold
                    font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
                }
                Repeater {
                    model: win.places.concat(fs.pins(), win.drives.filter(d => d.mounted))
                    delegate: Rectangle {
                        required property var modelData
                        readonly property bool sel: win.dir === modelData.path
                        width: parent.width; height: 32; radius: Theme.radiusMd
                        color: sel ? Theme.colorStateSelected : (pm.containsMouse ? Theme.colorStateHover : "transparent")
                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        border.width: sel ? 1 : 0; border.color: Theme.colorEdgeLightSoft
                        NGlyph { id: pg; x: 10; anchors.verticalCenter: parent.verticalCenter; width: 16; height: 16; name: modelData.glyph; color: sel ? Theme.colorAccent : Theme.colorTextSecondary }
                        Text {
                            anchors.left: pg.right; anchors.leftMargin: 10; anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                            text: modelData.name; elide: Text.ElideRight
                            color: sel ? Theme.colorTextPrimary : Theme.colorTextSecondary
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: sel ? Font.DemiBold : Font.Medium
                        }
                        MouseArea { id: pm; anchors.fill: parent; hoverEnabled: true; onClicked: win.go(modelData.path) }
                    }
                }
            }
        }

        ColumnLayout {
            Layout.fillWidth: true; Layout.fillHeight: true
            spacing: 0

            // Kopf: Titel der Anfrage, Zurück/Hoch, Pfad, Suche, Neuer Ordner
            Item {
                Layout.fillWidth: true; Layout.preferredHeight: 52
                RowLayout {
                    anchors.fill: parent; anchors.leftMargin: Theme.spacingMd; anchors.rightMargin: Theme.spacingMd
                    spacing: 4
                    Repeater {
                        model: [
                            { g: "back", on: win.back.length > 0, act: function () { win.goBack() }, tip: qsTr("Zurück") },
                            { g: "up", on: win.dir !== "/", act: function () { win.go(fs.parentOf(win.dir)) }, tip: qsTr("Übergeordneter Ordner") }
                        ]
                        delegate: Rectangle {
                            required property var modelData
                            width: 30; height: 30; radius: Theme.radiusMd
                            color: bm.containsMouse && modelData.on ? Theme.colorStateHover : "transparent"
                            opacity: modelData.on ? 1 : 0.35
                            Accessible.role: Accessible.Button; Accessible.name: modelData.tip
                            NGlyph { anchors.centerIn: parent; width: 18; height: 18; name: modelData.g; color: Theme.colorTextPrimary }
                            MouseArea { id: bm; anchors.fill: parent; hoverEnabled: true; enabled: modelData.on; onClicked: modelData.act() }
                        }
                    }
                    Flickable {
                        Layout.fillWidth: true; Layout.preferredHeight: 30; Layout.leftMargin: 6
                        contentWidth: crumbs.width; clip: true
                        flickableDirection: Flickable.HorizontalFlick
                        contentX: Math.max(0, contentWidth - width)
                        Row {
                            id: crumbs
                            height: 30
                            Repeater {
                                model: {
                                    const parts = win.dir === "/" ? [""] : win.dir.split("/")
                                    const out = []
                                    for (let i = 0; i < parts.length; i++) out.push({ name: i === 0 ? qsTr("Dateisystem") : parts[i], path: i === 0 ? "/" : parts.slice(0, i + 1).join("/") })
                                    const h = fs.home()
                                    const hi = out.findIndex(c => c.path === h)
                                    return hi >= 0 ? [{ name: qsTr("Persönlicher Ordner"), path: h }].concat(out.slice(hi + 1)) : out
                                }
                                delegate: Row {
                                    required property var modelData
                                    required property int index
                                    height: 30
                                    NGlyph { visible: index > 0; name: "forward"; width: 12; height: 12; anchors.verticalCenter: parent.verticalCenter; color: Theme.colorTextTertiary }
                                    Rectangle {
                                        readonly property bool last: modelData.path === win.dir
                                        width: ct.implicitWidth + 16; height: 26; radius: 13; anchors.verticalCenter: parent.verticalCenter
                                        color: last ? Qt.rgba(1, 1, 1, 0.08) : (cm.containsMouse ? Theme.colorStateHover : "transparent")
                                        Text {
                                            id: ct; anchors.centerIn: parent; text: modelData.name
                                            color: parent.last ? Theme.colorTextPrimary : Theme.colorTextSecondary
                                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: parent.last ? Font.DemiBold : Font.Medium
                                        }
                                        MouseArea { id: cm; anchors.fill: parent; hoverEnabled: true; onClicked: win.go(modelData.path) }
                                    }
                                }
                            }
                        }
                    }
                    Rectangle {
                        Layout.preferredWidth: win.makes ? 150 : 180; Layout.preferredHeight: 30; radius: 15
                        color: Theme.colorSurfaceSunken; opacity: 0.9
                        border.width: search.activeFocus ? 1.5 : 1; border.color: search.activeFocus ? Theme.colorFocusRing : Theme.colorBorder
                        MouseArea { anchors.fill: parent; cursorShape: Qt.IBeamCursor; onClicked: search.forceActiveFocus() }
                        NGlyph { id: sg; x: 10; anchors.verticalCenter: parent.verticalCenter; width: 14; height: 14; name: "search"; color: Theme.colorTextTertiary }
                        TextInput {
                            id: search
                            anchors.left: sg.right; anchors.leftMargin: 8; anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
                            color: Theme.colorTextPrimary; selectionColor: Theme.colorStateSelected; clip: true
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                            Accessible.name: qsTr("In diesem Ordner suchen")
                            onTextChanged: model.text = text.trim()
                            Text { visible: !parent.text; text: qsTr("Name enthält …"); color: Theme.colorTextTertiary; font: parent.font }
                        }
                    }
                    ListButton { view: model }
                    ViewButton { id: viewButton; view: model; wide: win.width > 860; onClicked: viewPanel.open(viewButton) }
                    Rectangle {
                        visible: win.makes
                        readonly property bool wide: win.width > 800
                        implicitWidth: wide ? nt.implicitWidth + 40 : 30; implicitHeight: 30; radius: Theme.radiusMd
                        color: nm.containsMouse ? Theme.colorStateHover : "transparent"
                        Accessible.role: Accessible.Button; Accessible.name: qsTr("Neuer Ordner")
                        NGlyph { x: 6; anchors.verticalCenter: parent.verticalCenter; width: 18; height: 18; name: "plus"; color: Theme.colorTextPrimary }
                        Text { id: nt; visible: parent.wide; x: 28; anchors.verticalCenter: parent.verticalCenter; text: qsTr("Neuer Ordner"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.Medium }
                        MouseArea { id: nm; anchors.fill: parent; hoverEnabled: true; onClicked: win.newFolder() }
                    }
                }
                Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.colorDivider }
            }

            FilterBar { view: model }
            ListHeader { id: listHead; view: model }

            // Raster
            GridView {
                id: grid
                Layout.fillWidth: true; Layout.fillHeight: true
                Layout.margins: Theme.spacingSm
                clip: true; focus: !win.saving
                model: model
                readonly property bool rows: model.list
                cellWidth: rows ? Math.max(1, width) : 104; cellHeight: rows ? 34 : 104
                onRowsChanged: if (currentIndex >= 0) Qt.callLater(() => positionViewAtIndex(currentIndex, GridView.Contain)); else Qt.callLater(positionViewAtBeginning)
                currentIndex: -1
                Keys.onReturnPressed: win.accept()
                function choose(i, mods) {
                    forceActiveFocus()
                    if (pick.multiple && mods & Qt.ShiftModifier) win.setSelection(Selection.range(model, win.anchorPath, i, mods & Qt.ControlModifier ? win.selected : {}))
                    else win.select(model.get(i, "filePath"), mods & Qt.ControlModifier)
                    currentIndex = i
                }
                function activate(i) {
                    const p = model.get(i, "filePath")
                    if (model.get(i, "fileIsDir")) win.go(p); else { win.select(p, false); win.accept() }
                }
                Accessible.role: Accessible.List; Accessible.name: qsTr("Inhalt von ") + fs.nameOf(win.dir)
                SelectionBand { // Klick ins Leere hebt die Auswahl auf, Ziehen markiert mehrere (wenn die App das will)
                    id: band
                    view: grid; files: model; selection: win.selected; marking: pick.multiple
                    acceptedButtons: win.makes ? Qt.LeftButton | Qt.RightButton : Qt.LeftButton
                    // Finger: lange drücken = Rechtsklick (D-101)
                    onPressAndHold: (m) => { if (finger && win.makes) menu.openAt(mapToItem(win.contentItem, m.x, m.y)) }
                    onPicked: (s) => win.setSelection(s)
                    onDoubleClicked: (m) => { const i = rowAt(m); if (i >= 0) grid.activate(i) }
                    onClicked: (m) => { if (m.button === Qt.RightButton) { menu.openAt(mapToItem(win.contentItem, m.x, m.y)); return }
                        const i = dragged ? -1 : rowAt(m); if (i >= 0) { grid.choose(i, m.modifiers); return }
                        if (dragged || (pick.multiple && m.modifiers & (Qt.ControlModifier | Qt.ShiftModifier))) return; win.clearSel(); grid.currentIndex = -1 }
                }
                Connections { target: win; function onDirChanged() { band.cancel(); win.clearSel() } }
                delegate: Item {
                    id: cell
                    required property string filePath
                    required property string fileName
                    required property string fileSuffix
                    required property bool fileIsDir
                    required property int index
                    readonly property bool sel: !!win.selected[filePath]
                    required property var fileModified
                    required property var fileSize
                    width: grid.cellWidth; height: grid.cellHeight
                    // Liste: Neben dem Namen losziehen heißt Auswahlrahmen, wie im Leeren zwischen den Kacheln
                    function beside(m) { return grid.rows && m.button === Qt.LeftButton && m.source !== Qt.MouseEventSynthesizedByQt && m.x > label.x + Math.min(label.implicitWidth, label.width) + 8 }
                    // Voller Name: allein ausgewählt oder kurz draufgehalten. Unten am Rand rückt die Kachel hoch.
                    readonly property bool open: (sel && win.selCount === 1 || lingers)
                    property bool lingers: false
                    Timer { interval: 600; running: dm.containsMouse && !dm.pressed && !cell.lingers; onTriggered: cell.lingers = true }
                    readonly property real full: open && !grid.rows ? Math.max(height, label.y + label.implicitHeight + 10) : height
                    z: open && full > height ? 2 : 0
                    transform: Translate { y: cell.full > cell.height ? Math.min(0, grid.contentY + grid.height - cell.y - cell.full) : 0 }
                    property real lift: grid.rows ? 0 : dm.pressed ? 0.4 : dm.containsMouse ? 1 : 0
                    Behavior on lift { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    Rectangle { // deckend, solange der Name über die Nachbarn ragt
                        visible: cell.full > cell.height; anchors.fill: tile; radius: tile.radius; color: "#F21E2B35"
                    }
                    Rectangle {
                        id: tile
                        x: grid.rows ? 0 : 4; y: grid.rows ? 1 : 4; width: parent.width - 2 * x; height: cell.full - 2 * y; radius: grid.rows ? Theme.radiusSm : Theme.radiusLg
                        color: cell.sel ? Theme.colorStateSelected : (dm.containsMouse ? Theme.colorStateHover : "transparent")
                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        border.width: cell.sel ? 1 : 0; border.color: Qt.rgba(0.37, 0.91, 0.82, 0.35)
                    }
                    FileThumb {
                        id: fi; width: grid.rows ? 24 : 48; height: width
                        box: grid.rows ? Qt.size(28, 24) : Qt.size(84, 54)
                        x: grid.rows ? 10 : (cell.width - width) / 2; y: grid.rows ? 5 : 10 - 3 * cell.lift
                        scale: 1 + 0.05 * cell.lift
                        path: cell.filePath; changed: cell.fileModified
                        kind: fs.kind(cell.filePath); ext: cell.fileIsDir ? "" : cell.fileSuffix
                    }
                    FileName {
                        id: label
                        row: grid.rows
                        x: row ? listHead.nameX : 6; y: row ? (cell.height - height) / 2 : 64 - 3 * cell.lift
                        width: !row ? cell.width - 12 : cell.spread ? cell.width - x - 10 : listHead.nameW
                        text: cell.fileName; open: cell.open; strong: cell.sel
                    }
                    FileColumns {
                        visible: grid.rows && !cell.spread; anchors.fill: parent; view: model; head: listHead
                        path: visible ? cell.filePath : ""; changed: cell.fileModified; isDir: cell.fileIsDir; bytes: cell.fileSize
                    }
                    // Ein langer Name bekommt beim Auswählen oder Draufhalten die ganze Zeile
                    readonly property bool spread: grid.rows && open && label.implicitWidth > listHead.nameW
                    MouseArea {
                        id: dm; anchors.fill: tile; hoverEnabled: true
                        onContainsMouseChanged: if (!containsMouse) cell.lingers = false
                        onPressed: (m) => { if (cell.beside(m)) m.accepted = false } // weiter an den Auswahlrahmen
                        onClicked: (m) => grid.choose(cell.index, m.modifiers)
                        onDoubleClicked: grid.activate(cell.index)
                    }
                }
                Text {
                    visible: model.count === 0 && folder.status === FolderListModel.Ready
                    anchors.centerIn: parent
                    text: model.filtered && model.total ? qsTr("Der Filter verbirgt alles in diesem Ordner") : win.folders ? qsTr("Keine Unterordner") : qsTr("Keine passenden Dateien")
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                }
                Rectangle { // Beim Speichern steht im Fuß das Namensfeld, Meldungen erscheinen deshalb hier
                    visible: win.saving && win.message !== ""
                    anchors { bottom: parent.bottom; bottomMargin: 8; horizontalCenter: parent.horizontalCenter }
                    width: note.implicitWidth + 32; height: 32; radius: 16
                    color: "#F21E2B35"; border.width: 1; border.color: Theme.colorEdgeLight
                    Text { id: note; anchors.centerIn: parent; text: win.message; color: Theme.colorWarning; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                }
            }

            // Fuß: Name (Speichern), Dateityp, Abbrechen, Öffnen/Speichern
            Rectangle {
                Layout.fillWidth: true; Layout.preferredHeight: 64
                color: Qt.rgba(0, 0, 0, 0.12)
                Rectangle { width: parent.width; height: 1; color: Theme.colorDivider }
                RowLayout {
                    anchors.fill: parent; anchors.leftMargin: Theme.spacingLg; anchors.rightMargin: Theme.spacingLg
                    spacing: Theme.spacingMd
                    Text {
                        visible: win.saving
                        text: qsTr("Name"); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                    }
                    NTextField {
                        id: nameField
                        visible: win.saving
                        Layout.fillWidth: true
                        committedText: pick.currentName
                        focus: win.saving
                        Accessible.name: qsTr("Dateiname")
                        Keys.onReturnPressed: win.accept()
                        Component.onCompleted: if (win.saving) { forceActiveFocus(); const dot = text.lastIndexOf("."); select(0, dot > 0 ? dot : text.length) }
                    }
                    Text {
                        visible: !win.saving
                        Layout.fillWidth: true; elide: Text.ElideMiddle
                        text: win.message !== "" ? win.message
                            : win.folders ? (qsTr("Ordner: ") + fs.nameOf(win.selCount === 1 && pick.isDir(Object.keys(win.selected)[0]) ? Object.keys(win.selected)[0] : win.dir))
                            : win.selCount === 0 ? (pick.multiple ? qsTr("Dateien auswählen (mit Strg mehrere)") : qsTr("Datei auswählen"))
                            : win.selCount === 1 ? fs.nameOf(Object.keys(win.selected)[0]) : win.selCount + qsTr(" Dateien ausgewählt")
                        color: win.message !== "" ? Theme.colorWarning : Theme.colorTextSecondary
                        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                    }
                    NSelect {
                        visible: pick.filters.length > 1 && !win.folders
                        model: pick.filters.map((f, i) => ({ value: String(i), label: f.name }))
                        current: String(win.filter)
                        onPicked: (v) => win.filter = parseInt(v)
                    }
                    Rectangle {
                        width: cancelT.implicitWidth + 32; height: 34; radius: 17
                        color: cancelM.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.06)
                        border.width: 1; border.color: Theme.colorBorder
                        Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                        Text { id: cancelT; anchors.centerIn: parent; text: qsTr("Abbrechen"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                        MouseArea { id: cancelM; anchors.fill: parent; hoverEnabled: true; onClicked: pick.cancel() }
                        Accessible.role: Accessible.Button; Accessible.name: qsTr("Abbrechen")
                    }
                    Rectangle {
                        width: okT.implicitWidth + 36; height: 34; radius: 17
                        opacity: win.canAccept ? 1 : 0.45
                        color: okM.containsMouse && win.canAccept ? Theme.colorAccentHover : Theme.colorAccent
                        Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                        Text { id: okT; anchors.centerIn: parent; text: pick.acceptLabel; color: Theme.colorTextOnAccent; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                        MouseArea { id: okM; anchors.fill: parent; hoverEnabled: true; enabled: win.canAccept; onClicked: win.accept() }
                        Accessible.role: Accessible.Button; Accessible.name: pick.acceptLabel
                    }
                }
            }
        }
    }

    ViewPanel { id: viewPanel; view: model; types: false; z: 10; onClosed: grid.forceActiveFocus() }
    FolderCard { id: folderCard; z: 10; onClosed: win.focusBack(); onMade: (p) => { win.go(p); win.focusBack() } }

    // Rechtsklick
    MouseArea { anchors.fill: parent; z: 11; visible: menu.visible; acceptedButtons: Qt.AllButtons; onPressed: menu.visible = false }
    Rectangle {
        id: menu
        visible: false; z: 12
        width: 220; height: 44; radius: Theme.radiusLg
        color: "#E61E2B35"; border.width: 1; border.color: Theme.colorEdgeLight
        function openAt(p) { x = Math.min(p.x, win.width - width - 8); y = Math.min(p.y, win.height - height - 8); visible = true }
        Rectangle {
            x: 6; y: 6; width: parent.width - 12; height: 32; radius: Theme.radiusSm
            color: mm.containsMouse ? Theme.colorStateHover : "transparent"
            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: qsTr("Neuer Ordner"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
            Text { anchors { right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter } text: qsTr("Strg+⇧+N"); color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
            MouseArea { id: mm; anchors.fill: parent; hoverEnabled: true; onClicked: win.newFolder() }
        }
    }

    // Vorhandene Datei ersetzen?
    Rectangle {
        anchors.fill: parent
        visible: win.confirmPath !== ""
        color: Qt.rgba(0, 0, 0, 0.45)
        MouseArea { anchors.fill: parent }
        Rectangle {
            anchors.centerIn: parent
            width: 400; height: col.implicitHeight + 2 * Theme.spacingLg; radius: Theme.radiusLg
            color: Theme.colorSurfaceRaised; border.width: 1; border.color: Theme.colorEdgeLight
            Column {
                id: col
                anchors.fill: parent; anchors.margins: Theme.spacingLg; spacing: Theme.spacingMd
                Text { width: parent.width; wrapMode: Text.Wrap; text: qsTr("„") + fs.nameOf(win.confirmPath) + qsTr("“ gibt es schon"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
                Text { width: parent.width; wrapMode: Text.Wrap; text: qsTr("Ersetzen überschreibt die vorhandene Datei."); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                Row {
                    anchors.right: parent.right; spacing: Theme.spacingMd
                    Rectangle {
                        width: kT.implicitWidth + 32; height: 34; radius: 17
                        color: kM.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.06); border.width: 1; border.color: Theme.colorBorder
                        Text { id: kT; anchors.centerIn: parent; text: qsTr("Behalten"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                        MouseArea { id: kM; anchors.fill: parent; hoverEnabled: true; onClicked: win.confirmPath = "" }
                    }
                    Rectangle {
                        width: rT.implicitWidth + 32; height: 34; radius: 17
                        color: rM.containsMouse ? Qt.lighter(Theme.colorDanger, 1.1) : Theme.colorDanger
                        Text { id: rT; anchors.centerIn: parent; text: qsTr("Ersetzen"); color: Theme.colorTextOnAccent; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                        MouseArea { id: rM; anchors.fill: parent; hoverEnabled: true; onClicked: pick.accept([win.confirmPath], win.filter) }
                    }
                }
            }
        }
    }
}

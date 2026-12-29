// Alle Notizbücher: Ordner und Hefte als Kacheln
import QtQuick
import Nocta.Design
import Nocta.Notes

Item {
    id: l
    property var app
    property string dir: library.root
    property var entries: []
    readonly property bool deep: dir !== library.root
    signal openBook(string path)
    function reload() { entries = search.text.trim() ? library.search(search.text.trim()) : library.list(dir) }
    onDirChanged: { search.text = ""; reload() }
    Component.onCompleted: reload()
    Connections { target: library; function onChanged() { l.reload() } }
    function goBack() {
        if (menu.visible) { menu.visible = false; return true }
        const s = [colors, naming, moving, deleting, create].find(x => x.visible)
        if (s) s.close(); else if (search.text) search.text = ""; else if (deep) dir = library.parentDir(dir); else return false
        return true
    }
    function useFile(file) { create.use(file) }
    function fail(t) { if (t) app.say(t) }

    Item {
        id: head
        width: parent.width; height: l.app.narrow ? 118 : 72
        readonly property real mid: 36
        IconButton { id: up; visible: l.deep; x: 14; y: head.mid - height / 2; icon: "back"; tip: qsTr("Eine Ebene hoch"); onClicked: l.dir = library.parentDir(l.dir) }
        Text {
            anchors { left: parent.left; leftMargin: l.deep ? 60 : 24; right: l.app.narrow ? tools.left : search.left; rightMargin: 12 }
            y: head.mid - height / 2
            text: l.deep ? library.title(l.dir) : appName; elide: Text.ElideRight; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeHeadline; font.weight: Font.DemiBold
        }
        NTextField { // auf dem Handy in einer eigenen Zeile
            id: search
            x: l.app.narrow ? 20 : tools.x - width - 10; y: l.app.narrow ? 70 : head.mid - height / 2
            width: l.app.narrow ? parent.width - 40 : l.width > 860 ? 200 : 120; height: 36; placeholderText: qsTr("Suchen"); onTextChanged: l.reload()
        }
        Row {
            id: tools; spacing: 10; y: head.mid - height / 2
            anchors { right: parent.right; rightMargin: 20 }
            TextButton { icon: "folderplus"; label: qsTr("Ordner"); bare: l.app.narrow; onClicked: naming.ask(qsTr("Neuer Ordner"), "", (n) => l.fail(library.createFolder(l.dir, n))) }
            TextButton { icon: "export"; label: qsTr("Importieren"); bare: l.app.narrow; visible: l.width > 700 || l.app.narrow; onClicked: library.pick("import", "open", qsTr("PDF oder Bild als Notizbuch öffnen"), l.app.globs) }
            TextButton { icon: "plus"; label: qsTr("Notizbuch"); bare: l.app.narrow; main: true; onClicked: create.start() }
        }
    }
    GridView {
        id: grid
        anchors { left: parent.left; right: parent.right; top: head.bottom; bottom: parent.bottom; leftMargin: 14; rightMargin: 14 }
        clip: true; model: l.entries; boundsBehavior: Flickable.StopAtBounds
        readonly property int cols: Math.max(2, Math.floor(width / 186))
        cellWidth: Math.floor(width / cols); cellHeight: 262
        delegate: Item {
            id: d
            required property var modelData
            width: grid.cellWidth; height: grid.cellHeight
            property real lift: dm.containsMouse ? 1 : 0
            Behavior on lift { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
            Item {
                id: tile
                width: 146; height: 196; anchors.horizontalCenter: parent.horizontalCenter; y: 12 - 4 * d.lift
                scale: dm.pressed ? 0.96 : 1
                Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                Repeater { model: 4; delegate: Rectangle { required property int index; visible: !d.modelData.folder; anchors.fill: parent; anchors.margins: -index * 1.5; y: 3 + index * (1.5 + d.lift); radius: 10 + index; color: Qt.rgba(0, 0, 0, 0.09) } }
                Rectangle { // Heft mit Rücken und erster Seite
                    visible: !d.modelData.folder; anchors.fill: parent; radius: 10; color: d.modelData.cover || "#2a9d8f"; clip: true
                    Rectangle { x: 14; y: 8; width: parent.width - 22; height: parent.height - 16; radius: 5; color: "#f7f8f7"; clip: true
                        Image { anchors.fill: parent; source: d.modelData.preview || ""; fillMode: Image.PreserveAspectCrop; verticalAlignment: Image.AlignTop; sourceSize.width: 2 * width; asynchronous: true }
                        Icon { visible: !d.modelData.preview; anchors.centerIn: parent; name: d.modelData.infinite ? "infinite" : "book"; width: 40; height: 40; color: "#9aa7ab" } }
                    Rectangle { x: 5; width: 1.5; height: parent.height; color: Qt.rgba(0, 0, 0, 0.22) }
                    Rectangle { anchors.fill: parent; radius: 10; color: "transparent"; border.width: 1; border.color: Theme.colorEdgeLight }
                }
                Item { // Mappe
                    visible: !!d.modelData.folder; anchors.fill: parent
                    Rectangle { x: 6; y: 42; width: 60; height: 30; radius: 10; color: Theme.colorGlowLagoon }
                    Rectangle { x: 6; y: 54; width: 134; height: 104; radius: 12; color: Theme.colorGlowLagoon }
                    Rectangle { x: 2; y: 70 + 3 * d.lift; width: 142; height: 92; radius: 13; border.width: 1; border.color: Qt.rgba(1, 1, 1, 0.55)
                        gradient: Gradient { GradientStop { position: 0; color: "#7AF0DC" } GradientStop { position: 1; color: "#2FB5A3" } } }
                }
            }
            Label { x: 8; y: 214; width: parent.width - 16; horizontalAlignment: Text.AlignHCenter; text: d.modelData.name; font.weight: Font.Medium }
            Label { x: 8; y: 233; width: parent.width - 16; horizontalAlignment: Text.AlignHCenter; dim: true
                text: d.modelData.folder ? (d.modelData.count === 1 ? qsTr("1 Eintrag") : qsTr("%1 Einträge").arg(d.modelData.count)) : d.modelData.modified.toLocaleDateString(Qt.locale(), Locale.ShortFormat) + (d.modelData.infinite ? "" : " · " + (d.modelData.pages === 1 ? qsTr("1 Seite") : qsTr("%1 Seiten").arg(d.modelData.pages))) }
            MouseArea {
                id: dm; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.RightButton
                onClicked: (m) => { if (m.button === Qt.RightButton) return menu.show(d.modelData, d.mapToItem(l, m.x, m.y)); if (d.modelData.folder) l.dir = d.modelData.path; else l.openBook(d.modelData.path) }
                onPressAndHold: (m) => menu.show(d.modelData, d.mapToItem(l, m.x, m.y))
            }
            IconButton { x: tile.x + tile.width - 34; y: tile.y + (d.modelData.folder ? 72 : 2); width: 34; height: 34; iconSize: 18; icon: "more"; iconColor: d.modelData.folder ? "#0d4f49" : "#5a6a70"; tip: qsTr("Mehr"); onClicked: menu.show(d.modelData, d.mapToItem(l, tile.x + tile.width - 30, tile.y + 30)) }
        }
        Column {
            visible: grid.count === 0; anchors.centerIn: parent; spacing: 14
            Icon { anchors.horizontalCenter: parent.horizontalCenter; name: "book"; width: 60; height: 60; color: Theme.colorTextTertiary }
            Label { anchors.horizontalCenter: parent.horizontalCenter; text: search.text ? qsTr("Nichts gefunden") : qsTr("Hier ist noch nichts"); font.pixelSize: Theme.fontSizeTitle }
            TextButton { visible: !search.text; anchors.horizontalCenter: parent.horizontalCenter; icon: "plus"; label: qsTr("Notizbuch anlegen"); main: true; onClicked: create.start() }
        }
    }
    MouseArea { anchors.fill: parent; visible: menu.visible; onPressed: menu.visible = false; z: 20 }
    Rectangle {
        id: menu
        property var item: null
        function show(i, p) { item = i; x = Math.min(l.width - width - 8, p.x); y = Math.min(l.height - height - 8, p.y); visible = true; pop.restart() }
        visible: false; z: 21; width: 200; height: mc.implicitHeight + 12; radius: Theme.radiusMd; color: "#F41E2B35"; border.width: 1; border.color: Theme.colorEdgeLight; transformOrigin: Item.TopLeft
        NumberAnimation { id: pop; target: menu; property: "scale"; from: 0.9; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
        Column {
            id: mc; x: 6; y: 6; width: parent.width - 12
            Repeater {
                model: [{ id: "rename", icon: "gel", label: qsTr("Umbenennen") }, { id: "move", icon: "folder", label: qsTr("Verschieben") }, { id: "copy", icon: "duplicate", label: qsTr("Verdoppeln") }, { id: "trash", icon: "trash", label: device.android ? qsTr("Löschen") : qsTr("In den Papierkorb") }]
                delegate: Rectangle {
                    required property var modelData
                    width: mc.width; height: 38; radius: Theme.radiusSm; color: mm.containsMouse ? Theme.colorStateHover : "transparent"
                    Icon { x: 10; anchors.verticalCenter: parent.verticalCenter; name: modelData.icon; width: 18; height: 18; color: modelData.id === "trash" ? Theme.colorDanger : Theme.colorTextSecondary }
                    Label { x: 38; anchors.verticalCenter: parent.verticalCenter; text: modelData.label; color: modelData.id === "trash" ? Theme.colorDanger : Theme.colorTextPrimary }
                    MouseArea { id: mm; anchors.fill: parent; hoverEnabled: true; onClicked: { menu.visible = false; const it = menu.item
                        if (modelData.id === "rename") naming.ask(qsTr("Umbenennen"), it.name, (n) => l.fail(library.rename(it.path, n)))
                        else if (modelData.id === "move") moving.start(it)
                        else if (modelData.id === "copy") l.fail(library.duplicate(it.path))
                        else if (device.android) deleting.ask(it) // dort gibt es keinen Papierkorb
                        else l.fail(library.trash(it.path)) } }
                }
            }
        }
    }
    Sheet {
        id: naming
        property var done
        cardWidth: 380
        function ask(t, v, cb) { title = t; field.text = v; done = cb; open(); field.forceActiveFocus(); field.selectAll() }
        function go() { const n = field.text.trim(); if (!n) return; close(); done(n) }
        NTextField { id: field; width: parent.width; height: 36; placeholderText: qsTr("Name"); Keys.onReturnPressed: naming.go(); Keys.onEnterPressed: naming.go() }
        buttons: [ TextButton { label: qsTr("Abbrechen"); onClicked: naming.close() }, TextButton { label: qsTr("Fertig"); main: true; enabled: field.text.trim() !== ""; onClicked: naming.go() } ]
    }
    Sheet {
        id: deleting
        property var item: ({})
        title: qsTr("Löschen"); cardWidth: 380
        function ask(i) { item = i; open() }
        Label { width: parent.width; wrapMode: Text.Wrap; text: qsTr("„%1“ endgültig löschen? Das lässt sich nicht rückgängig machen.").arg(deleting.item.name || "") }
        buttons: [ TextButton { label: qsTr("Abbrechen"); onClicked: deleting.close() }, TextButton { label: qsTr("Löschen"); danger: true; onClicked: { deleting.close(); l.fail(library.trash(deleting.item.path)) } } ]
    }
    Sheet {
        id: moving
        property var item: ({})
        title: qsTr("Verschieben nach"); cardWidth: 380
        function start(i) { item = i; fr.model = library.folders().filter(f => !(f.path + "/").startsWith(i.path + "/")); open() }
        Repeater {
            id: fr
            delegate: Rectangle {
                required property var modelData
                width: parent.width; height: 40; radius: Theme.radiusMd; color: fm.containsMouse ? Theme.colorStateHover : "transparent"
                Icon { x: 8 + modelData.depth * 18; anchors.verticalCenter: parent.verticalCenter; name: "folder"; width: 20; height: 20; color: Theme.colorAccent }
                Label { x: 38 + modelData.depth * 18; anchors.verticalCenter: parent.verticalCenter; text: modelData.name }
                MouseArea { id: fm; anchors.fill: parent; hoverEnabled: true; onClicked: { moving.close(); l.fail(library.move(moving.item.path, modelData.path)) } }
            }
        }
    }
    Sheet {
        id: create
        title: qsTr("Neues Notizbuch"); cardWidth: 556
        property string cover: "#2a9d8f"
        property string file: "" // PDF oder Bild, aus dem das Notizbuch wird
        property var info: ({})
        property string named: ""
        function use(f) {
            if (!visible) return
            file = f; info = library.fileInfo(f)
            if (!title2.text.trim() || title2.text === named) title2.text = info.name // selbst Getipptes bleibt
            named = info.name
        }
        function drop() { if (title2.text === named) title2.text = ""; file = "" }
        function start() { title2.text = ""; file = ""; form.value = Object.assign({}, form.value, l.app.cfg.paper || {}); open(); if (!device.android) title2.forceActiveFocus() } // sonst verdeckt gleich die Tastatur das Papier
        function go() {
            if (file) { close(); return l.app.importBook(file, title2.text.trim(), cover) }
            l.app.set({ paper: form.value })
            const r = library.createNotebook(l.dir, title2.text, form.value, cover)
            close()
            if (r.error) l.app.say(r.error); else l.openBook(r.path)
        }
        NTextField { id: title2; width: parent.width; height: 36; placeholderText: qsTr("Name"); Keys.onReturnPressed: create.go() }
        Row {
            spacing: l.app.narrow ? 5 : 8
            Label { width: l.app.narrow ? 72 : 92; text: qsTr("Einband"); anchors.verticalCenter: parent.verticalCenter }
            Repeater {
                model: ["#2a9d8f", "#c4644d", "#b8963a", "#3f6fb0", "#7a5bc0", "#b0507f", "#4a5a63", "#1f2a31"]
                delegate: Rectangle { required property var modelData; width: 26; height: 32; radius: 6; color: modelData; border.width: create.cover === modelData ? 3 : 1; border.color: create.cover === modelData ? Theme.colorAccent : Theme.colorEdgeLight
                    MouseArea { anchors.fill: parent; onClicked: create.cover = modelData } }
            }
        }
        Row {
            spacing: l.app.narrow ? 5 : 8
            Label { width: l.app.narrow ? 72 : 92; text: qsTr("Datei"); anchors.verticalCenter: parent.verticalCenter }
            TextButton { icon: "folder"; label: create.file ? qsTr("Andere") : qsTr("Datei öffnen"); onClicked: library.pick("create", "open", qsTr("PDF oder Bild als Notizbuch öffnen"), l.app.globs) }
            Label {
                width: Math.min(implicitWidth, create.contentWidth - (l.app.narrow ? 250 : 270)); elide: Text.ElideMiddle; dim: !create.file; anchors.verticalCenter: parent.verticalCenter
                text: !create.file ? qsTr("PDF oder Bild zum Draufschreiben") : create.file.split("/").pop() + (create.info.pages > 1 ? " · " + qsTr("%1 Seiten").arg(create.info.pages) : "")
            }
            IconButton { visible: create.file !== ""; icon: "close"; iconSize: 16; tip: qsTr("Doch ohne Datei"); onClicked: create.drop() }
        }
        PaperForm { id: form; visible: !create.file; width: parent.width; colorSheet: colors }
        buttons: [ TextButton { label: qsTr("Abbrechen"); onClicked: create.close() }, TextButton { label: qsTr("Anlegen"); main: true; onClicked: create.go() } ]
    }
    ColorSheet { id: colors; z: 110; recent: l.app.cfg.recent }
}

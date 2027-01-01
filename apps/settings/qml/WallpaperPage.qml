// Hintergrund: mitgelieferte und eigene Bilder, für alle oder je Bildschirm (D-130).
// Daten und Änderungen über `nocta-ctl wallpaper`; eigene Dateien wählt ImagePicker.qml.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    property bool active: false
    property Item overlay: null
    property var st: null
    property string message: ""
    // Ziel der Auswahl: "all" oder ein Bildschirmname
    property string target: "all"
    readonly property var outputs: st ? st.outputs : []
    readonly property var current: {
        const o = outputs.find(o => o.name === target)
        return o ? o.choice : (st ? st.all : null)
    }
    readonly property bool ownImage: !!current && current.source.startsWith("own:")
    spacing: 16

    function thumbOf(source) {
        const e = st ? st.builtin.concat(st.images).find(e => e.source === source) : null
        return e && e.thumb ? "file://" + encodeURI(e.thumb) : ""
    }
    function nameOf(o) { return qsTr("Bildschirm ") + (o.number || o.name) }
    function refresh() { ctl.runAsync("wallpaper", ["wallpaper", "list"]) }
    function apply(source, fit, pos) {
        message = ""
        ctl.runAsync("wallpaper", ["wallpaper", "set", target, source, fit, String(Math.round(pos))])
    }
    function pick(source) { // Lage nur behalten, wenn dasselbe Bild schon liegt
        const same = current && current.source === source
        apply(source, same ? current.fit : "fill", same ? current.pos : 50)
    }
    onActiveChanged: if (active) refresh()
    Component.onCompleted: if (active) refresh()

    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "wallpaper") {
                if (r.ok) {
                    const first = !page.st
                    page.st = r
                    // Haben die Bildschirme verschiedene Bilder, mit dem Hauptbildschirm beginnen
                    if (first && r.outputs.some(o => o.own)) page.target = r.outputs[0].name
                    if (page.target !== "all" && !r.outputs.some(o => o.name === page.target)) page.target = "all"
                } else page.message = r.error || qsTr("Das hat nicht geklappt.")
            } else if (tag === "wallpaper-import") {
                picker.busy = false
                if (r.ok) { picker.close(); page.apply(r.source, "fill", 50) }
                else picker.error = r.error || qsTr("Das Bild ließ sich nicht einlesen.")
            }
        }
    }

    ImagePicker {
        id: picker
        parent: page.overlay
        anchors.fill: parent
        formats: page.st ? page.st.formats : []
        onChosen: (path) => { busy = true; error = ""; ctl.runAsync("wallpaper-import", ["wallpaper", "import", path]) }
    }

    // Bild in einem Rahmen, so gelegt wie auf dem Bildschirm
    component Preview: Item {
        id: pv
        property string source: ""
        property string fit: "fill"
        property real pos: 50
        clip: true
        Rectangle { anchors.fill: parent; color: Theme.colorSurfaceSunken }
        Image { // Rand beim Einpassen: dasselbe Bild, abgedunkelt
            anchors.fill: parent; visible: pv.fit === "fit"; opacity: 0.4
            source: pv.fit === "fit" ? pv.source : ""; fillMode: Image.PreserveAspectCrop; sourceSize.width: 24; smooth: true; asynchronous: true
        }
        Image {
            id: im
            readonly property real k: implicitWidth > 0 && implicitHeight > 0
                ? (pv.fit === "fit" ? Math.min(pv.width / implicitWidth, pv.height / implicitHeight) : Math.max(pv.width / implicitWidth, pv.height / implicitHeight)) : 0
            width: implicitWidth * k; height: implicitHeight * k
            x: (pv.width - width) * (pv.fit === "fit" ? 0.5 : pv.pos / 100)
            y: (pv.height - height) * (pv.fit === "fit" ? 0.5 : pv.pos / 100)
            source: pv.source; asynchronous: true; smooth: true; mipmap: true
        }
    }

    // Bildschirme in ihren echten Proportionen
    Rectangle {
        Layout.fillWidth: true; Layout.preferredHeight: 204
        radius: Theme.radiusXl; color: Theme.colorSurfaceRaised
        border.width: 1; border.color: Theme.colorEdgeLight
        Row {
            id: screens
            anchors.centerIn: parent
            spacing: Theme.spacingLg
            readonly property var list: page.outputs.length ? page.outputs : (page.st ? [{ name: "", width: 16, height: 9, choice: page.st.all }] : [])
            readonly property real h: {
                let sum = 0
                for (const o of list) sum += o.width / o.height
                return Math.min(132, (parent.width - 2 * Theme.spacingXl - (list.length - 1) * spacing) / Math.max(0.1, sum))
            }
            Repeater {
                model: screens.list
                delegate: Column {
                    id: sc
                    required property var modelData
                    readonly property bool on: page.target === "all" || page.target === modelData.name
                    spacing: 8
                    Rectangle {
                        width: screens.h * sc.modelData.width / sc.modelData.height; height: screens.h
                        color: "transparent"; radius: Theme.radiusSm
                        border.width: 2; border.color: sc.on && page.outputs.length > 1 ? Theme.colorAccent : Theme.colorEdgeLight
                        opacity: sc.on ? 1 : 0.55
                        Behavior on opacity { NumberAnimation { duration: Theme.durationHover } }
                        Preview {
                            anchors.fill: parent; anchors.margins: 4
                            source: page.thumbOf(sc.modelData.choice.source)
                            fit: sc.modelData.choice.fit
                            pos: sc.on && posSlider.pressed ? posSlider.value : sc.modelData.choice.pos
                        }
                        MouseArea {
                            anchors.fill: parent; enabled: page.outputs.length > 1
                            cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                            onClicked: page.target = sc.modelData.name
                        }
                    }
                    Text {
                        anchors.horizontalCenter: parent.horizontalCenter; visible: page.outputs.length > 1
                        text: page.nameOf(sc.modelData); color: sc.on ? Theme.colorTextPrimary : Theme.colorTextTertiary
                        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                    }
                }
            }
        }
    }
    Text {
        visible: page.message !== ""
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: page.message; color: Theme.colorDanger
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    NGroup {
        title: qsTr("Auswahl")
        Layout.fillWidth: true
        NRow {
            visible: page.outputs.length > 1
            title: qsTr("Hintergrund gilt für")
            subtitle: page.target === "all" ? qsTr("Ein neues Bild ersetzt auch die einzeln gewählten.") : qsTr("Die anderen Bildschirme behalten ihr Bild.")
            NSelect {
                model: [{ value: "all", label: qsTr("Alle Bildschirme") }].concat(page.outputs.map(o => ({ value: o.name, label: page.nameOf(o) + " (" + o.name + ")" })))
                current: page.target
                onPicked: (v) => page.target = v
            }
        }
        NRow {
            title: qsTr("Eigenes Bild")
            subtitle: qsTr("JPG, PNG oder WebP. Nocta behält eine Kopie, das Original darf danach weg.")
            divider: page.ownImage
            TextButton { text: qsTr("Bild auswählen …"); primary: true; enabled: !!page.st; onClicked: picker.open() }
        }
        NRow {
            visible: page.ownImage
            title: qsTr("Lage")
            subtitle: qsTr("Das Bild wird nie verzerrt.")
            divider: page.ownImage && page.current.fit === "fill"
            NSelect {
                model: [{ value: "fill", label: qsTr("Bildschirm füllen") }, { value: "fit", label: qsTr("Ganzes Bild zeigen") }]
                current: page.current ? page.current.fit : "fill"
                onPicked: (v) => page.apply(page.current.source, v, page.current.pos)
            }
        }
        NRow {
            visible: page.ownImage && page.current.fit === "fill"
            title: qsTr("Ausschnitt")
            subtitle: qsTr("Welcher Teil bleibt, wenn das Bild nicht genau passt.")
            divider: false
            NSlider {
                id: posSlider
                implicitWidth: 220
                from: 0; to: 100; stepSize: 1
                value: page.current ? page.current.pos : 50
                onPressedChanged: if (!pressed) page.apply(page.current.source, "fill", value)
                Accessible.name: qsTr("Ausschnitt des Hintergrundbilds")
            }
        }
    }

    component Tiles: ColumnLayout {
        id: tiles
        property string title: ""
        property var entries: []
        property bool removable: false
        visible: entries.length > 0
        Layout.fillWidth: true
        spacing: 8
        Text {
            text: tiles.title; color: Theme.colorTextTertiary; leftPadding: Theme.spacingXs
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold
            font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
        }
        Item { // Raster nicht selbst ins Layout: siehe PointerRoles.qml (D-237)
            id: room
            Layout.fillWidth: true
            implicitHeight: gr.implicitHeight
            Grid {
                id: gr
                columns: Math.max(2, Math.floor(room.width / 200)); spacing: Theme.spacingMd
                readonly property real cell: (room.width - (columns - 1) * spacing) / columns
                Repeater {
                    model: tiles.entries
                    delegate: Item {
                        id: tile
                        required property var modelData
                        readonly property bool sel: !!page.current && page.current.source === modelData.source
                        width: gr.cell; height: gr.cell * 0.5 + 26
                        activeFocusOnTab: true
                        Accessible.role: Accessible.Button; Accessible.name: modelData.name
                        Keys.onReturnPressed: page.pick(modelData.source)
                        Keys.onSpacePressed: page.pick(modelData.source)
                        Rectangle {
                            id: frame
                            width: parent.width; height: gr.cell * 0.5; radius: Theme.radiusMd
                            color: "transparent"
                            border.width: tile.sel || tile.activeFocus ? 2 : 1
                            border.color: tile.sel ? Theme.colorAccent : (tile.activeFocus ? Theme.colorFocusRing : Theme.colorEdgeLightSoft)
                            scale: tma.pressed ? 0.98 : (tma.containsMouse ? 1.02 : 1)
                            Behavior on scale { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            Preview { anchors.fill: parent; anchors.margins: 4; source: tile.modelData.thumb ? "file://" + encodeURI(tile.modelData.thumb) : "" }
                            MouseArea { id: tma; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: page.pick(tile.modelData.source) }
                            Rectangle { // Haken auf dem gewählten Bild
                                visible: tile.sel
                                anchors.right: parent.right; anchors.bottom: parent.bottom; anchors.margins: 9
                                width: 22; height: 22; radius: 11; color: Theme.colorAccent
                                NGlyph { anchors.centerIn: parent; width: 14; height: 14; name: "check"; color: Theme.colorTextOnAccent }
                            }
                            Rectangle { // eigenes Bild entfernen
                                visible: tiles.removable && (tma.containsMouse || rma.containsMouse || tile.activeFocus)
                                anchors.right: parent.right; anchors.top: parent.top; anchors.margins: 9
                                width: 26; height: 26; radius: 13
                                color: rma.containsMouse ? Theme.colorDanger : Theme.colorBackground
                                NGlyph { anchors.centerIn: parent; width: 14; height: 14; name: "trash"; color: rma.containsMouse ? Theme.colorTextOnAccent : Theme.colorTextPrimary }
                                MouseArea {
                                    id: rma
                                    anchors.fill: parent; hoverEnabled: true
                                    Accessible.role: Accessible.Button; Accessible.name: qsTr("Bild entfernen")
                                    onClicked: { page.message = ""; ctl.runAsync("wallpaper", ["wallpaper", "remove", tile.modelData.source]) }
                                }
                            }
                        }
                        Text {
                            anchors.top: frame.bottom; anchors.topMargin: 6; width: parent.width
                            horizontalAlignment: Text.AlignHCenter; elide: Text.ElideRight
                            text: tile.modelData.name; textFormat: Text.PlainText
                            color: tile.sel ? Theme.colorTextPrimary : Theme.colorTextSecondary
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                        }
                    }
                }
            }
        }
    }
    Tiles { title: qsTr("Eigene Bilder"); entries: page.st ? page.st.images : []; removable: true }
    Tiles { title: qsTr("Von Nocta"); entries: page.st ? page.st.builtin : [] }
}

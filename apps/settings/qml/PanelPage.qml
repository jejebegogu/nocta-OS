// Seite „Leiste“: Bausteine der oberen Leiste in drei Bereiche (links, Mitte, rechts) ziehen,
// entfernen und hinzufügen. Jede Änderung geht sofort über `nocta-ctl panel` in
// ~/.config/nocta/panel; die Leiste liest die Datei binnen einer halben Sekunde neu.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: p
    spacing: Theme.spacingLg

    property bool active: false
    property var cfg: ({ left: [], center: [], right: [] })
    property var names: ({})
    property var all: []
    property string error: ""
    property bool autohide: false
    readonly property var sections: [{ id: "left", name: qsTr("Links") }, { id: "center", name: qsTr("Mitte") }, { id: "right", name: qsTr("Rechts") }]
    readonly property var hidden: all.filter(id => cfg.left.indexOf(id) < 0 && cfg.center.indexOf(id) < 0 && cfg.right.indexOf(id) < 0)
    // Hinweise zu Bausteinen, die nur mit passender Hardware oder Wiedergabe erscheinen
    readonly property var notes: ({
        wifi: qsTr("nur mit NetworkManager"), battery: qsTr("nur mit Akku"), volume: qsTr("nur mit PipeWire"),
        media: qsTr("nur während etwas spielt"), cpu: qsTr("Auslastung alle 2 s"), gpu: qsTr("Auslastung alle 2 s"), tray: qsTr("Symbole von Apps wie Steam oder Discord"),
        island: qsTr("Musik, Timer, Rechner, Wetter"), devices: qsTr("nur mit verbundenen Geräten"), agenda: qsTr("Termine von heute"),
        shot: qsTr("nur im umgeklappten Laptop")
    })

    onActiveChanged: if (active) reload()
    function reload() {
        const r = ctl.run(["panel"])
        if (!r.ok) { error = r.error || qsTr("nocta-ctl nicht erreichbar"); return }
        show(r)
    }
    // Die Liste ändert sich mit: Nach jedem gesetzten Trennstrich steht der nächste bereit
    function show(r) {
        error = ""
        const n = {}
        const a = []
        for (const w of r.widgets) { n[w.id] = w.name; a.push(w.id) }
        names = n; all = a
        cfg = { left: r.left, center: r.center, right: r.right }
        autohide = r.autohide
    }
    function save(next) {
        const r = ctl.run(["panel", JSON.stringify(Object.assign({ autohide: autohide }, next))])
        if (r.ok) show(r)
        else error = r.error || qsTr("nicht gespeichert")
    }
    function without(id) {
        return { left: cfg.left.filter(x => x !== id), center: cfg.center.filter(x => x !== id), right: cfg.right.filter(x => x !== id) }
    }
    function place(id, sec, index) {
        const n = without(id)
        const l = n[sec].slice()
        l.splice(Math.max(0, Math.min(index, l.length)), 0, id)
        n[sec] = l
        save(n)
    }
    function remove(id) { save(without(id)) }

    // Ziehen: Ziel aus der Zeigerposition (Koordinaten von `zones`)
    property string dragId: ""
    property point dragPos: Qt.point(-1, -1)
    property var zoneItems: ({})
    function dropTarget(pt) {
        let sec = "right"
        for (const s of sections) {
            const z = zoneItems[s.id]
            if (!z) continue
            const q = z.mapFromItem(zones, pt.x, pt.y)
            if (q.x >= -4 && q.x <= z.width + 4) { sec = s.id; break }
        }
        // Einfügestelle in Lesereihenfolge: Chips in früheren Zeilen oder links davon in derselben
        const z = zoneItems[sec]
        let i = 0
        if (z) {
            const kids = z.flowItem.children
            for (let k = 0; k < kids.length; ++k) {
                const c = kids[k]
                if (!c.wid || c.wid === dragId) continue
                const m = c.mapToItem(zones, c.width / 2, c.height / 2)
                if (m.y < pt.y - 16 || (Math.abs(m.y - pt.y) <= 16 && m.x < pt.x)) i++
            }
        }
        return { sec: sec, index: i }
    }

    Text {
        visible: p.error !== ""
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: qsTr("Leiste nicht einstellbar: ") + p.error
        color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    NGroup {
        title: qsTr("Verhalten")
        Layout.fillWidth: true
        NRow {
            title: qsTr("Automatisch verstecken"); divider: false
            subtitle: qsTr("Die Leiste klappt aus, wenn die Maus den oberen Bildschirmrand berührt. Fenster nutzen dann den ganzen Platz.")
            NSwitch { checked: p.autohide; onToggled: { p.autohide = checked; p.save(p.cfg) } }
        }
    }

    NGroup {
        title: qsTr("Anordnung")
        ColumnLayout {
        Layout.fillWidth: true; Layout.margins: Theme.spacingLg; spacing: Theme.spacingMd
        Text {
            Layout.fillWidth: true; wrapMode: Text.Wrap
            text: qsTr("Bausteine ziehen, um sie zu verschieben. × entfernt sie. Ein Rechtsklick auf die Leiste selbst kann das auch.")
            color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
        }
        // Drei Bereiche wie auf der Leiste; Chips brechen um, wenn es eng wird
        RowLayout {
            id: zones
            Layout.fillWidth: true; spacing: Theme.spacingSm
            Repeater {
                model: p.sections
                Rectangle {
                    id: zone
                    required property var modelData
                    required property int index
                    readonly property bool target: p.dragId !== "" && p.dropTarget(p.dragPos).sec === modelData.id
                    Layout.fillWidth: true; Layout.preferredWidth: 1; Layout.alignment: Qt.AlignTop
                    implicitHeight: Math.max(76, flow.implicitHeight + 40)
                    radius: Theme.radiusLg
                    color: target ? Theme.colorAccentSubtle : Qt.rgba(1, 1, 1, 0.04)
                    border.width: 1; border.color: target ? Theme.colorAccent : Theme.colorEdgeLightSoft
                    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                    property alias flowItem: flow
                    Component.onCompleted: p.zoneItems[modelData.id] = zone
                    Text {
                        x: Theme.spacingMd; y: 8
                        text: zone.modelData.name
                        color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold
                    }
                    Text {
                        visible: p.cfg[zone.modelData.id].length === 0
                        anchors.centerIn: parent; anchors.verticalCenterOffset: 8
                        text: qsTr("leer")
                        color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                    }
                    Flow {
                        id: flow
                        objectName: "flow"
                        x: Theme.spacingSm; y: 28; width: parent.width - 2 * Theme.spacingSm
                        spacing: 6
                        Repeater { model: p.cfg[zone.modelData.id]; delegate: chip }
                    }
                }
            }
        }
        }
    }

    NGroup {
        title: qsTr("Weitere Bausteine")
        ColumnLayout {
        Layout.fillWidth: true; Layout.margins: Theme.spacingLg; spacing: Theme.spacingMd
        Text {
            visible: p.hidden.length === 0
            text: qsTr("Alle Bausteine sind schon auf der Leiste.")
            color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
        }
        Flow {
            Layout.fillWidth: true; spacing: 8
            visible: p.hidden.length > 0
            Repeater { model: p.hidden; delegate: chip }
        }
        Text {
            visible: p.hidden.length > 0
            Layout.fillWidth: true; wrapMode: Text.Wrap
            text: qsTr("Klicken fügt rechts hinzu, oder auf die Leiste oben ziehen.")
            color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
        }
        }
    }

    // Ein Baustein als Chip (auf der Leiste mit ×, unten zum Hinzufügen)
    Component {
        id: chip
        Item {
            id: c
            required property string modelData
            readonly property string wid: modelData
            readonly property bool placed: p.cfg.left.indexOf(wid) >= 0 || p.cfg.center.indexOf(wid) >= 0 || p.cfg.right.indexOf(wid) >= 0
            implicitWidth: body.width; implicitHeight: 32
            width: implicitWidth; height: implicitHeight
            Rectangle {
                id: body
                readonly property bool dragging: ma.drag.active
                width: label.implicitWidth + 2 * Theme.spacingMd + (c.placed ? 22 : 0) + (note.visible ? note.implicitWidth + 8 : 0)
                height: 32; radius: 16
                color: dragging ? Theme.colorAccentSubtle : Qt.rgba(1, 1, 1, ma.containsMouse ? 0.12 : 0.08)
                border.width: 1; border.color: dragging ? Theme.colorAccent : Theme.colorEdgeLightSoft
                Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                // Klein und verankert: zoomt beim Überfahren, kein Schatten (DESIGN.md)
                scale: dragging ? 1.06 : ma.containsMouse ? 1.04 : 1
                Behavior on scale { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                Drag.active: dragging
                Drag.hotSpot.x: width / 2; Drag.hotSpot.y: height / 2
                Text {
                    id: label
                    anchors.left: parent.left; anchors.leftMargin: Theme.spacingMd; anchors.verticalCenter: parent.verticalCenter
                    text: p.names[c.wid] || c.wid
                    color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.Medium
                }
                Text {
                    id: note
                    visible: !c.placed && !!p.notes[c.wid]
                    anchors.left: label.right; anchors.leftMargin: 8; anchors.verticalCenter: parent.verticalCenter
                    text: p.notes[c.wid] || ""
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                }
                MouseArea {
                    id: ma
                    anchors.fill: parent; hoverEnabled: true; cursorShape: drag.active ? Qt.ClosedHandCursor : Qt.OpenHandCursor
                    drag.target: body; drag.threshold: 4
                    property point start
                    onPressed: start = Qt.point(body.x, body.y)
                    onPositionChanged: if (drag.active) {
                        p.dragId = c.wid
                        p.dragPos = body.mapToItem(zones, body.width / 2, body.height / 2)
                    }
                    onReleased: {
                        if (p.dragId === c.wid) {
                            const q = body.mapToItem(zones, body.width / 2, body.height / 2)
                            const over = q.y > -30 && q.y < zones.height + 30
                            p.dragId = ""
                            body.x = start.x; body.y = start.y
                            if (over) { const t = p.dropTarget(q); p.place(c.wid, t.sec, t.index) }
                        }
                    }
                    onClicked: if (!c.placed) p.place(c.wid, "right", p.cfg.right.length)
                }
                // Entfernen
                Rectangle {
                    visible: c.placed
                    anchors.right: parent.right; anchors.rightMargin: 6; anchors.verticalCenter: parent.verticalCenter
                    width: 20; height: 20; radius: 10
                    color: xm.containsMouse ? Theme.colorDanger : "transparent"
                    scale: xm.containsMouse ? 1.1 : 1
                    Behavior on scale { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                    Text {
                        anchors.centerIn: parent; text: "×"
                        color: xm.containsMouse ? Theme.colorTextOnDanger : Theme.colorTextSecondary
                        font.family: Theme.fontFamily; font.pixelSize: 15
                    }
                    MouseArea { id: xm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: p.remove(c.wid) }
                }
            }
        }
    }
}

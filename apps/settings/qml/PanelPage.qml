// Seite „Leiste“: Bausteine der oberen Leiste in drei Bereiche (links, Mitte, rechts) ziehen,
// entfernen und hinzufügen. Der Vorrat ist unerschöpflich: Jeder Baustein darf beliebig oft auf die
// Leiste (nur die Insel einmal) und ploppt nach dem Herausziehen unten wieder auf. Jede Änderung geht sofort über `nocta-ctl panel` in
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
    property string error: ""
    property bool autohide: false
    readonly property var sections: [{ id: "left", name: qsTr("Links") }, { id: "center", name: qsTr("Mitte") }, { id: "right", name: qsTr("Rechts") }]
    // Vorrat; bleibt dieselbe Liste, solange sich nichts ändert, sonst entstünden alle Chips neu
    property var offers: []
    // Hinweise zu Bausteinen, die nur mit passender Hardware oder Wiedergabe erscheinen
    readonly property var notes: ({
        wifi: qsTr("nur mit NetworkManager"), battery: qsTr("nur mit Akku"), volume: qsTr("nur mit PipeWire"),
        media: qsTr("nur während etwas spielt"), cpu: qsTr("Auslastung alle 2 s"), gpu: qsTr("Auslastung alle 2 s"), cputemp: qsTr("gelb ab 85 °C, rot ab 95 °C"), tray: qsTr("Symbole von Apps wie Steam oder Discord"),
        island: qsTr("Musik, Timer, Rechner, Wetter"), devices: qsTr("nur mit verbundenen Geräten"), agenda: qsTr("Termine von heute"),
        shot: qsTr("nur im umgeklappten Laptop")
    })

    onActiveChanged: if (active) reload()
    function reload() {
        const r = ctl.run(["panel"])
        if (!r.ok) { error = r.error || qsTr("nocta-ctl nicht erreichbar"); return }
        show(r)
    }
    function show(r) {
        error = ""
        const n = {}
        const a = []
        for (const w of r.widgets) { n[w.id] = w.name; if (w.offer) a.push(w.id) }
        names = n
        if (a.join() !== offers.join()) offers = a
        cfg = { left: r.left, center: r.center, right: r.right }
        autohide = r.autohide
    }
    function save(next) {
        const r = ctl.run(["panel", JSON.stringify(Object.assign({ autohide: autohide }, next))])
        if (r.ok) show(r)
        else error = r.error || qsTr("nicht gespeichert")
    }
    function copy() { return { left: cfg.left.slice(), center: cfg.center.slice(), right: cfg.right.slice() } }
    // Neuer Baustein aus dem Vorrat
    function add(id, sec, index) {
        const n = copy()
        n[sec].splice(index, 0, id)
        save(n)
    }
    // Umziehen; `index` zählt ohne den Baustein selbst
    function move(from, at, sec, index) {
        const n = copy()
        const id = n[from].splice(at, 1)[0]
        n[sec].splice(index, 0, id)
        save(n)
    }
    function remove(sec, at) {
        const n = copy()
        n[sec].splice(at, 1)
        save(n)
    }

    // Ziehen: Ziel aus der Zeigerposition (Koordinaten von `zones`)
    property Item dragged: null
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
                if (!c.wid || c === dragged) continue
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
            text: qsTr("Bausteine ziehen, um sie zu verschieben. × entfernt sie. Direkt an der Leiste geht es auch: Rechtsklick, dann „Leiste anpassen“.")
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
                    readonly property bool target: p.dragged !== null && p.dropTarget(p.dragPos).sec === modelData.id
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
                        Repeater { model: p.cfg[zone.modelData.id]; delegate: Chip { sec: zone.modelData.id } }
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
        Flow {
            Layout.fillWidth: true; spacing: 8
            Repeater { model: p.offers; delegate: Chip {} }
        }
        Text {
            Layout.fillWidth: true; wrapMode: Text.Wrap
            text: qsTr("Klicken fügt rechts hinzu, oder auf die Leiste oben ziehen. Jeder Baustein geht beliebig oft, nur die Insel gibt es einmal.")
            color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
        }
        }
    }

    // Ein Baustein als Chip (auf der Leiste mit ×, unten zum Hinzufügen)
    component Chip: Item {
        id: c
        required property string modelData
        required property int index
        // Bereich auf der Leiste, leer im Vorrat
        property string sec: ""
        readonly property string wid: modelData
        readonly property bool placed: sec !== ""
        implicitWidth: body.width; implicitHeight: 32
        width: implicitWidth; height: implicitHeight
        // Herausgezogen: Der Nachschub ploppt an der alten Stelle auf
        ParallelAnimation {
            id: pop
            NumberAnimation { target: c; property: "scale"; from: 0; to: 1; duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
            NumberAnimation { target: c; property: "opacity"; from: 0; to: 1; duration: Theme.durationFast }
        }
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
                    p.dragged = c
                    p.dragPos = body.mapToItem(zones, body.width / 2, body.height / 2)
                }
                onReleased: {
                    if (p.dragged === c) {
                        const q = body.mapToItem(zones, body.width / 2, body.height / 2)
                        const over = q.y > -30 && q.y < zones.height + 30
                        const t = p.dropTarget(q)
                        p.dragged = null
                        body.x = start.x; body.y = start.y
                        if (!c.placed) pop.restart()
                        // Danach kann es diesen Chip nicht mehr geben
                        if (over && c.placed) p.move(c.sec, c.index, t.sec, t.index)
                        else if (over) p.add(c.wid, t.sec, t.index)
                    }
                }
                onClicked: if (!c.placed) { pop.restart(); p.add(c.wid, "right", p.cfg.right.length) }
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
                MouseArea { id: xm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: p.remove(c.sec, c.index) }
            }
        }
    }
}

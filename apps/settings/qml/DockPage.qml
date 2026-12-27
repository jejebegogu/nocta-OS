// Seite „Dock“ (D-104): Aussehen, Lage, Verstecken, Inhalt und Verteilung auf mehrere Bildschirme.
// Jede Änderung geht sofort über `nocta-ctl dock save`; das Dock liest die Dateien binnen einer
// halben Sekunde neu.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: p
    spacing: Theme.spacingLg

    property bool active: false
    // Ganzer Stand aus `nocta-ctl dock config`
    property var cfg: null
    property string error: ""
    // Bildschirm, dessen eigenes Dock gerade bearbeitet wird
    property string screen: ""
    property string query: ""
    readonly property bool own: !!cfg && cfg.screens === "own"
    readonly property var outputs: cfg ? cfg.outputs : []
    // Das Dock, das die Seite zeigt: eigenes des Bildschirms oder das gemeinsame
    readonly property var dock: {
        if (!cfg) return null
        if (own && cfg.own[screen]) return cfg.own[screen]
        return { on: true, look: cfg.look, items: cfg.items }
    }
    readonly property var look: dock ? dock.look : null
    readonly property var known: {
        const m = {}
        if (cfg) {
            for (const a of cfg.apps) m[a.id] = a
            for (const w of cfg.widgets) m[w.id] = w
            for (const s of cfg.spacers) m[s.id] = s
        }
        return m
    }
    readonly property var notes: ({
        "widget:launcher": qsTr("wie Super-Taste antippen"), "widget:clock": qsTr("Klick: Mitteilungen"), "widget:weather": qsTr("Ort unter „Widgets“"),
        "widget:media": qsTr("Klick: Pause"), "widget:timer": qsTr("Restzeit als Kreis"), "widget:system": qsTr("Prozessor und Speicher"),
        "widget:trash": qsTr("zeigt, ob etwas darin liegt"),
        "gap": qsTr("feste Lücke"), "gap:flex": qsTr("füllt das gestreckte Dock")
    })

    // Startmenü: wo es aufgeht (`nocta-ctl start`)
    property string startAt: "dock"
    function readStart() { const r = ctl.run(["start"]); if (r.ok) startAt = r.position }

    onActiveChanged: if (active) { reload(); readStart() }
    // Auch das Dock selbst ändert die Dateien (Rechtsklick)
    Timer { interval: 2000; repeat: true; running: p.active && p.dragId === "" && !size.pressed; onTriggered: p.reload() }

    function reload() {
        const r = ctl.run(["dock", "config"])
        if (!r.ok) { error = r.error || qsTr("nocta-ctl nicht erreichbar"); return }
        error = ""
        if (JSON.stringify(r) !== JSON.stringify(cfg)) cfg = r
        if (!outputs.some(o => o.name === screen)) {
            const main = outputs.find(o => o.primary) || outputs[0]
            screen = main ? main.name : ""
        }
    }
    function save(change) {
        const next = JSON.parse(JSON.stringify(cfg))
        change(next)
        // Beim ersten Mal bekommt jeder Bildschirm eine Kopie des gemeinsamen Docks
        if (next.screens === "own")
            for (const o of next.outputs)
                if (!next.own[o.name]) next.own[o.name] = { on: true, look: Object.assign({}, next.look), items: next.items.slice() }
        const r = ctl.run(["dock", "save", JSON.stringify({ screens: next.screens, look: next.look, items: next.items, own: next.own })])
        if (r.ok) { error = ""; cfg = next }
        else error = r.error || qsTr("nicht gespeichert")
    }
    // Dock im Entwurf `n`, das gerade bearbeitet wird
    function current(n) { return own && n.own[screen] ? n.own[screen] : n }
    function setLook(key, value) { save(n => current(n).look[key] = value) }
    function setItems(list) { save(n => current(n).items = list) }
    function place(id, from, index) {
        const l = dock.items.slice()
        if (from >= 0) { l.splice(from, 1); if (index > from) index-- }
        l.splice(Math.max(0, Math.min(index, l.length)), 0, id)
        save(n => {
            const d = current(n)
            d.items = l
            // Freien Platz gibt es nur im gestreckten Dock
            if (from < 0 && id === "gap:flex") d.look.stretch = true
        })
    }
    function label(o) { return o.label ? o.label + " (" + o.name + ")" : o.name }

    // Ziehen: Einfügestelle aus der Zeigerposition (Koordinaten von `shelf`)
    property string dragId: ""
    property int dragFrom: -1
    property int dropAt: -1
    function dropIndex(pt) {
        let i = 0
        for (const c of flow.children) {
            if (c.slot === undefined) continue
            const m = c.mapToItem(shelf, c.width / 2, c.height / 2)
            if (m.y < pt.y - 18 || (Math.abs(m.y - pt.y) <= 18 && m.x < pt.x)) i = Math.max(i, c.slot + 1)
        }
        return i
    }

    Text {
        visible: p.error !== ""
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: qsTr("Dock nicht einstellbar: ") + p.error
        color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    NGroup {
        title: qsTr("Startmenü")
        Layout.fillWidth: true
        NRow {
            title: qsTr("Startmenü öffnen"); divider: false
            subtitle: p.startAt === "dock" ? qsTr("Super-Taste antippen. Liegt das Dock an der Seite, geht es daneben auf.") : qsTr("Super-Taste antippen. Dem Dock weicht es aus.")
            NSelect {
                model: [{ value: "dock", label: qsTr("Über dem Dock") }, { value: "left", label: qsTr("Links unten") }, { value: "right", label: qsTr("Rechts unten") }, { value: "center", label: qsTr("Bildschirmmitte") }]
                current: p.startAt
                onPicked: (v) => {
                    const r = ctl.run(["start", "position", v])
                    if (r.ok) { p.error = ""; p.startAt = v }
                    else p.error = r.error || qsTr("nicht gespeichert")
                }
            }
        }
    }

    NGroup {
        title: qsTr("Bildschirme")
        visible: !!p.cfg
        Layout.fillWidth: true
        NRow {
            title: qsTr("Dock zeigen")
            divider: p.own
            subtitle: !p.cfg ? "" : p.cfg.screens === "primary" ? qsTr("Wandert mit, wenn ein anderer Bildschirm zum Hauptbildschirm wird.")
                    : p.cfg.screens === "mirror" ? qsTr("Überall dasselbe Dock, auch mit den offenen Apps.")
                    : qsTr("Jeder Bildschirm hat eigene Apps, eigene Größe und eigene Lage.")
            NSelect {
                model: [{ value: "primary", label: qsTr("Nur Hauptbildschirm") }, { value: "mirror", label: qsTr("Gleich auf allen") }, { value: "own", label: qsTr("Je Bildschirm eigenes") }]
                current: p.cfg ? p.cfg.screens : "primary"
                onPicked: (v) => p.save(n => n.screens = v)
            }
        }
        NRow {
            visible: p.own
            title: qsTr("Bildschirm")
            subtitle: qsTr("Alles weiter unten gilt für diesen Bildschirm.")
            NSelect {
                implicitWidth: 260
                model: p.outputs.map(o => ({ value: o.name, label: p.label(o) }))
                current: p.screen
                onPicked: (v) => p.screen = v
            }
        }
        NRow {
            visible: p.own
            title: qsTr("Dock auf diesem Bildschirm"); divider: false
            NSwitch { checked: !!p.dock && p.dock.on; onToggled: p.save(n => p.current(n).on = checked) }
        }
    }

    NGroup {
        title: qsTr("Aussehen")
        visible: !!p.look && p.dock.on
        Layout.fillWidth: true
        NRow {
            title: qsTr("Größe")
            subtitle: qsTr("Passt nicht alles auf den Bildschirm, werden die Symbole von selbst kleiner.")
            Row {
                spacing: 12
                NSlider {
                    id: size
                    anchors.verticalCenter: parent.verticalCenter
                    implicitWidth: 200
                    from: p.cfg ? p.cfg.sizes[0] : 28; to: p.cfg ? p.cfg.sizes[1] : 96; stepSize: 2
                    value: p.look ? p.look.size : 48
                    // Schon beim Ziehen mitwachsen, aber nicht bei jedem Pixel speichern
                    onMoved: grow.restart()
                    onPressedChanged: if (!pressed) { grow.stop(); p.setLook("size", Math.round(value)) }
                    Timer { id: grow; interval: 150; onTriggered: p.setLook("size", Math.round(size.value)) }
                    Accessible.name: qsTr("Größe des Docks")
                }
                Text {
                    anchors.verticalCenter: parent.verticalCenter; width: 44; horizontalAlignment: Text.AlignRight
                    text: Math.round(size.value) + qsTr(" px")
                    color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
                }
            }
        }
        NRow {
            title: qsTr("Position")
            NSelect {
                model: [{ value: "bottom", label: qsTr("Unten") }, { value: "left", label: qsTr("Links") }, { value: "right", label: qsTr("Rechts") }]
                current: p.look ? p.look.edge : "bottom"
                onPicked: (v) => p.setLook("edge", v)
            }
        }
        NRow {
            title: qsTr("Ausrichtung")
            NSelect {
                model: p.look && p.look.edge !== "bottom"
                    ? [{ value: "start", label: qsTr("Oben") }, { value: "center", label: qsTr("Mitte") }, { value: "end", label: qsTr("Unten") }]
                    : [{ value: "start", label: qsTr("Links") }, { value: "center", label: qsTr("Mitte") }, { value: "end", label: qsTr("Rechts") }]
                current: p.look ? p.look.align : "center"
                onPicked: (v) => p.setLook("align", v)
            }
        }
        NRow {
            title: qsTr("Über die ganze Kante strecken"); divider: false
            NSwitch { checked: !!p.look && p.look.stretch; onToggled: p.setLook("stretch", checked) }
        }
    }

    NGroup {
        title: qsTr("Verhalten")
        visible: !!p.look && p.dock.on
        Layout.fillWidth: true
        NRow {
            title: qsTr("Verstecken")
            subtitle: !p.look || p.look.hide === "never" ? qsTr("Das Dock bleibt stehen.")
                    : p.look.hide === "auto" ? qsTr("Klappt aus, wenn die Maus den Bildschirmrand berührt.")
                    : qsTr("Weicht nur, wenn ein Fenster im Weg ist. Am Bildschirmrand kommt es zurück.")
            NSelect {
                model: [{ value: "never", label: qsTr("Nie") }, { value: "auto", label: qsTr("Automatisch") }, { value: "smart", label: qsTr("Nur vor Fenstern") }]
                current: p.look ? p.look.hide : "never"
                onPicked: (v) => p.setLook("hide", v)
            }
        }
        NRow {
            id: winRow
            readonly property bool fixed: !!p.look && p.look.hide === "never"
            title: qsTr("Fenster")
            opacity: fixed ? 1 : 0.45
            subtitle: !fixed ? qsTr("Nur, wenn das Dock stehen bleibt. Versteckt nutzen Fenster den ganzen Platz.")
                    : p.look.windows === "beside" ? qsTr("Maximierte Fenster enden vor dem Dock.")
                    : p.look.windows === "under" ? qsTr("Fenster nutzen den ganzen Platz, das Dock liegt davor.")
                    : qsTr("Fenster verdecken das Dock. Am Bildschirmrand kommt es nach vorn.")
            NSelect {
                enabled: winRow.fixed
                model: [{ value: "beside", label: qsTr("Zwischen Dock und Leiste") }, { value: "under", label: qsTr("Unter dem Dock") }, { value: "over", label: qsTr("Über dem Dock") }]
                current: p.look ? p.look.windows : "beside"
                onPicked: (v) => p.setLook("windows", v)
            }
        }
        NRow {
            title: qsTr("Offene Apps zeigen")
            subtitle: qsTr("Apps, die laufen, aber nicht fest im Dock liegen")
            NSelect {
                model: [{ value: "all", label: qsTr("Alle") }, { value: "screen", label: qsTr("Nur von diesem Bildschirm") }, { value: "off", label: qsTr("Keine") }]
                current: p.look ? p.look.running : "all"
                onPicked: (v) => p.setLook("running", v)
            }
        }
        NRow {
            title: qsTr("Fenstervorschau"); divider: false
            subtitle: qsTr("Maus auf einer offenen App zeigt ihre Fenster, sonst nur den Namen.")
            NSwitch { checked: !!p.look && p.look.preview !== false; onToggled: p.setLook("preview", checked) }
        }
    }

    NGroup {
        title: qsTr("Im Dock")
        visible: !!p.look && p.dock.on
        Layout.fillWidth: true
        ColumnLayout {
            Layout.fillWidth: true; Layout.margins: Theme.spacingLg; spacing: Theme.spacingMd
            Text {
                Layout.fillWidth: true; wrapMode: Text.Wrap
                text: qsTr("Ziehen ändert die Reihenfolge, × entfernt. Geht auch ohne diese Seite: im Dock ziehen oder Rechtsklick → „Dock bearbeiten“.")
                color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
            }
            Rectangle {
                id: shelf
                Layout.fillWidth: true
                implicitHeight: Math.max(56, flow.implicitHeight + 2 * Theme.spacingMd)
                radius: Theme.radiusLg
                color: p.dragId !== "" ? Theme.colorAccentSubtle : Qt.rgba(1, 1, 1, 0.04)
                border.width: 1; border.color: p.dragId !== "" ? Theme.colorAccent : Theme.colorEdgeLightSoft
                Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                Text {
                    visible: !!p.dock && p.dock.items.length === 0
                    anchors.centerIn: parent; text: qsTr("leer")
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                }
                Flow {
                    id: flow
                    x: Theme.spacingMd; y: Theme.spacingMd; width: parent.width - 2 * Theme.spacingMd
                    spacing: 6
                    Repeater { model: p.dock ? p.dock.items : []; delegate: chip }
                }
            }
        }
    }

    NGroup {
        title: qsTr("Widgets und Platzhalter hinzufügen")
        visible: !!p.look && p.dock.on
        Layout.fillWidth: true
        Flow {
            Layout.fillWidth: true; Layout.margins: Theme.spacingLg; spacing: 8
            Repeater {
                model: p.cfg && p.dock ? p.cfg.widgets.map(w => w.id).filter(id => p.dock.items.indexOf(id) < 0).concat(p.cfg.spacers.map(s => s.id)) : []
                delegate: adder
            }
        }
    }

    NGroup {
        title: qsTr("Apps hinzufügen")
        visible: !!p.look && p.dock.on
        Layout.fillWidth: true
        ColumnLayout {
            Layout.fillWidth: true; Layout.margins: Theme.spacingLg; spacing: Theme.spacingMd
            NTextField {
                Layout.fillWidth: true
                placeholderText: qsTr("Apps durchsuchen")
                onTextChanged: p.query = text.trim().toLowerCase()
            }
            Flow {
                id: found
                Layout.fillWidth: true; spacing: 8
                readonly property var list: p.cfg && p.dock ? p.cfg.apps.filter(a => p.dock.items.indexOf(a.id) < 0 && a.name.toLowerCase().indexOf(p.query) >= 0).map(a => a.id) : []
                Repeater { model: found.list; delegate: adder }
            }
            Text {
                visible: found.list.length === 0
                text: p.query === "" ? qsTr("Alle Apps liegen schon im Dock.") : qsTr("Keine App gefunden.")
                color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
            }
        }
    }

    // Inhalt eines Chips: Symbol, Name, Hinweis
    component Face: Row {
        id: face
        property string wid
        property bool hint: false
        readonly property var it: p.known[wid] || { name: wid }
        spacing: 7
        Image {
            visible: !!face.it.icon
            anchors.verticalCenter: parent.verticalCenter
            width: 18; height: 18; sourceSize: Qt.size(36, 36)
            source: face.it.icon ? "image://appicon/" + face.it.icon : ""
        }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: face.it.name
            color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.Medium
        }
        Text {
            visible: face.hint && !!p.notes[face.wid]
            anchors.verticalCenter: parent.verticalCenter
            text: p.notes[face.wid] || ""
            color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
        }
    }

    // Kachel im Dock: ziehen und entfernen
    Component {
        id: chip
        Item {
            id: c
            required property string modelData
            required property int index
            readonly property int slot: index
            width: body.width; height: 32
            z: ma.drag.active ? 5 : 0
            Rectangle { // Einfügestelle
                visible: p.dragId !== "" && (p.dropAt === c.index || (p.dropAt === c.index + 1 && p.dropAt === p.dock.items.length))
                x: p.dropAt === c.index ? -4 : c.width + 2; width: 2; height: parent.height; radius: 1; color: Theme.colorAccent
            }
            Rectangle {
                id: body
                width: face.width + 2 * Theme.spacingMd + 22; height: 32; radius: 16
                color: ma.drag.active ? Theme.colorAccentSubtle : Qt.rgba(1, 1, 1, ma.containsMouse ? 0.12 : 0.08)
                border.width: 1; border.color: ma.drag.active ? Theme.colorAccent : Theme.colorEdgeLightSoft
                Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                // Klein und verankert: zoomt beim Überfahren, kein Schatten (DESIGN.md)
                scale: ma.drag.active ? 1.06 : ma.containsMouse ? 1.04 : 1
                Behavior on scale { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                Face { id: face; wid: c.modelData; x: Theme.spacingMd; anchors.verticalCenter: parent.verticalCenter }
                MouseArea {
                    id: ma
                    anchors.fill: parent; hoverEnabled: true; cursorShape: drag.active ? Qt.ClosedHandCursor : Qt.OpenHandCursor
                    drag.target: body; drag.threshold: 4
                    preventStealing: true
                    onPositionChanged: if (drag.active) {
                        p.dragId = c.modelData
                        p.dropAt = p.dropIndex(body.mapToItem(shelf, body.width / 2, body.height / 2))
                    }
                    onReleased: {
                        const moved = p.dragId !== "", to = p.dropAt
                        p.dragId = ""; p.dropAt = -1
                        body.x = 0; body.y = 0
                        if (moved && to !== c.index && to !== c.index + 1) p.place(c.modelData, c.index, to)
                    }
                }
                Rectangle {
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
                    MouseArea { id: xm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                        onClicked: p.setItems(p.dock.items.filter((_, i) => i !== c.index)) }
                }
            }
        }
    }

    // Noch nicht im Dock: Klick legt es ans Ende
    Component {
        id: adder
        Rectangle {
            id: a
            required property string modelData
            width: aface.width + 2 * Theme.spacingMd; height: 32; radius: 16
            color: Qt.rgba(1, 1, 1, am.containsMouse ? 0.12 : 0.06)
            border.width: 1; border.color: Theme.colorEdgeLightSoft
            Behavior on color { ColorAnimation { duration: Theme.durationHover } }
            scale: am.pressed ? 0.97 : am.containsMouse ? 1.04 : 1
            Behavior on scale { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
            Face { id: aface; wid: a.modelData; hint: true; anchors.centerIn: parent }
            MouseArea { id: am; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                onClicked: p.place(a.modelData, -1, p.dock.items.length) }
        }
    }
}

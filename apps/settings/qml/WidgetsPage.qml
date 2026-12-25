// Seite „Widgets“ (D-090 bis D-092): Seiten der Insel, Widgets auf dem Schreibtisch, Ort fürs
// Wetter und Google Kalender. Alles über `nocta-ctl widgets|weather|calendar`; Leiste und
// Schreibtisch lesen ihre Dateien danach selbst neu.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: p
    spacing: Theme.spacingLg

    property bool active: false
    property var d: ({ kinds: [], items: [], pages: [], calendar: false, calendar_window: false, fill: true, weather: null })
    property string error: ""
    property var places: []
    property string weatherNote: ""
    property string calendarNote: ""
    property bool busy: false

    onActiveChanged: if (active) reload()
    function show(r) {
        if (r.kinds !== undefined) d = r
        error = r.ok ? "" : (r.error || qsTr("nocta-ctl nicht erreichbar"))
    }
    function reload() { show(ctl.run(["widgets"])) }
    // Einen Wert ändern, der Rest bleibt wie er ist
    function saveIsland(change) {
        const now = { pages: ids("on"), quick: ids("quick"), fill: d.fill, calendar_window: d.calendar_window }
        show(ctl.run(["widgets", "island", JSON.stringify(Object.assign(now, change))]))
    }
    function ids(key) { return d.pages.filter(x => x[key]).map(x => x.id) }
    function toggled(key, id, on) {
        const l = ids(key).filter(x => x !== id)
        if (on) l.push(id)
        return l
    }
    readonly property var quickNotes: ({
        media: qsTr("Solange etwas spielt"), timer: qsTr("Solange einer läuft: Restzeit mit Kreis"), pomodoro: qsTr("Solange eine Runde läuft"),
        calc: qsTr("Immer, als kleiner Knopf"), weather: qsTr("Immer, sobald ein Ort gewählt ist"), agenda: qsTr("Nächster Termin von heute")
    })
    function search(name) {
        if (name.trim() === "") return
        places = []; weatherNote = qsTr("Suche …")
        ctl.runAsync("weather-search", ["weather", "search", name])
    }

    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "weather-search") {
                p.places = r.places || []
                p.weatherNote = !r.ok ? r.error : p.places.length === 0 ? qsTr("Keinen Ort mit diesem Namen gefunden.") : ""
            } else if (tag === "calendar") {
                p.busy = false
                p.calendarNote = r.ok ? "" : r.error
                if (r.ok) url.text = ""
                p.reload()
            }
        }
    }

    component Act: Rectangle {
        id: act
        property string text
        property bool primary: false
        signal clicked()
        implicitWidth: t.implicitWidth + 2 * Theme.spacingLg; implicitHeight: 30; radius: Theme.radiusMd
        opacity: enabled ? 1 : 0.45
        color: primary ? (m.containsMouse ? Theme.colorAccentHover : Theme.colorAccent)
             : (m.pressed ? Theme.colorStatePressed : m.containsMouse ? Qt.rgba(1, 1, 1, 0.12) : Qt.rgba(1, 1, 1, 0.07))
        border.width: primary ? 0 : 1; border.color: Theme.colorEdgeLightSoft
        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Text {
            id: t; anchors.centerIn: parent; text: act.text
            color: act.primary ? Theme.colorTextOnAccent : Theme.colorTextPrimary
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
        }
        MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; enabled: act.enabled; cursorShape: Qt.PointingHandCursor; onClicked: act.clicked() }
    }
    component Note: Text {
        Layout.fillWidth: true; wrapMode: Text.Wrap
        color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
    }

    Text {
        visible: p.error !== ""
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: qsTr("Widgets nicht einstellbar: ") + p.error
        color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    NGroup {
        title: qsTr("Schnellansicht oben in der Leiste")
        Repeater {
            model: p.d.pages
            delegate: NRow {
                id: quickRow
                required property var modelData
                required property int index
                title: modelData.name
                subtitle: modelData.on ? (p.quickNotes[modelData.id] || "") : qsTr("Der Reiter ist unten ausgeschaltet")
                divider: index < p.d.pages.length - 1
                NSwitch {
                    enabled: quickRow.modelData.on
                    checked: quickRow.modelData.quick && quickRow.modelData.on
                    onToggled: p.saveIsland({ quick: p.toggled("quick", quickRow.modelData.id, checked) })
                }
            }
        }
    }

    NGroup {
        title: qsTr("Aufgeklappte Insel")
        Repeater {
            model: p.d.pages
            delegate: NRow {
                id: pageRow
                required property var modelData
                title: modelData.name
                subtitle: modelData.id === "calc" ? qsTr("Super+C klappt ihn auf") : ""
                NSwitch {
                    checked: pageRow.modelData.on
                    onToggled: p.saveIsland({ pages: p.toggled("on", pageRow.modelData.id, checked) })
                }
            }
        }
        NRow {
            title: qsTr("Kreis bei Timer und Pomodoro")
            subtitle: p.d.fill ? qsTr("Startet leer. Ist er zu, ist die Zeit um.") : qsTr("Startet voll. Ist er leer, ist die Zeit um.")
            divider: false
            NSelect {
                implicitWidth: 150
                model: [{ value: "fill", label: qsTr("Wird voll") }, { value: "drain", label: qsTr("Wird leer") }]
                current: p.d.fill ? "fill" : "drain"
                onPicked: v => p.saveIsland({ fill: v === "fill" })
            }
        }
    }

    NGroup {
        title: qsTr("Auf dem Schreibtisch")
        Repeater {
            model: p.d.items
            delegate: NRow {
                required property var modelData
                title: modelData.name
                Act { text: qsTr("Entfernen"); onClicked: p.show(ctl.run(["widgets", "remove", String(modelData.id)])) }
            }
        }
        ColumnLayout {
            Layout.fillWidth: true; Layout.margins: Theme.spacingLg; spacing: Theme.spacingMd
            Flow {
                Layout.fillWidth: true; spacing: 8
                Repeater {
                    model: p.d.kinds
                    delegate: Act {
                        required property var modelData
                        text: "+ " + modelData.name
                        onClicked: p.show(ctl.run(["widgets", "add", modelData.id]))
                    }
                }
            }
            Note { text: qsTr("Auf dem Schreibtisch einfach verschieben. Rechtsklick auf den Hintergrund fügt direkt dort eins hinzu.") }
        }
    }

    NGroup {
        title: qsTr("Wetter")
        NRow {
            title: p.d.weather ? p.d.weather : qsTr("Kein Ort gewählt")
            subtitle: qsTr("Der Ort geht gerundet an Open-Meteo.com. Ohne Ort wird nichts abgefragt.")
            Act { visible: !!p.d.weather; text: qsTr("Vergessen"); onClicked: { ctl.run(["weather", "off"]); p.reload() } }
        }
        RowLayout {
            Layout.fillWidth: true; Layout.margins: Theme.spacingLg; spacing: 10
            NTextField {
                id: place
                Layout.fillWidth: true
                placeholderText: qsTr("Stadt suchen")
                onAccepted: p.search(text)
            }
            Act { text: qsTr("Suchen"); enabled: place.text.trim() !== ""; onClicked: p.search(place.text) }
        }
        Note { visible: p.weatherNote !== ""; text: p.weatherNote; Layout.leftMargin: Theme.spacingLg; Layout.bottomMargin: Theme.spacingLg }
        Repeater {
            model: p.places
            delegate: NRow {
                required property var modelData
                required property int index
                title: modelData.label
                divider: index < p.places.length - 1
                Act {
                    text: qsTr("Nehmen")
                    onClicked: {
                        const r = ctl.run(["weather", "set", JSON.stringify(modelData.place)])
                        p.weatherNote = r.ok ? "" : r.error
                        if (r.ok) { p.places = []; place.text = "" }
                        p.reload()
                    }
                }
            }
        }
    }

    NGroup {
        title: qsTr("Google Kalender")
        NRow {
            title: p.d.calendar ? qsTr("Verbunden") : qsTr("Nicht verbunden")
            subtitle: p.d.calendar ? qsTr("Die Adresse liegt im Schlüsselbund. Nocta liest nur, es ändert nichts im Kalender.") : qsTr("Zeigt deine Termine in Leiste, Insel und Widget.")
            Act { visible: p.d.calendar; text: qsTr("Trennen"); onClicked: { ctl.run(["calendar", "clear"]); p.reload() } }
        }
        ColumnLayout {
            visible: !p.d.calendar
            Layout.fillWidth: true; Layout.margins: Theme.spacingLg; spacing: Theme.spacingMd
            Note {
                text: qsTr("1. Google Kalender im Browser öffnen, Zahnrad, Einstellungen.\n2. Links deinen Kalender anklicken, bis zu „Kalender integrieren“ scrollen.\n3. „Privatadresse im iCal-Format“ kopieren und hier einfügen. Gib sie sonst niemandem, jeder mit der Adresse kann mitlesen.")
            }
            RowLayout {
                Layout.fillWidth: true; spacing: 10
                NTextField {
                    id: url
                    Layout.fillWidth: true
                    echoMode: TextInput.Password
                    placeholderText: qsTr("Privatadresse im iCal-Format")
                    onAccepted: connectBtn.clicked()
                }
                Act {
                    id: connectBtn
                    primary: true
                    text: p.busy ? qsTr("Prüfe …") : qsTr("Verbinden")
                    enabled: url.text.trim() !== "" && !p.busy
                    onClicked: { p.busy = true; p.calendarNote = ""; ctl.runAsync("calendar", ["calendar", "set"], url.text.trim()) }
                }
            }
            Text {
                visible: p.calendarNote !== ""
                Layout.fillWidth: true; wrapMode: Text.Wrap; text: p.calendarNote
                color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
            }
        }
        NRow {
            title: qsTr("Als eigenes Fenster öffnen")
            subtitle: qsTr("Ein Klick auf die Termine öffnet Google Kalender wie eine App statt im Browser.")
            divider: false
            NSwitch { checked: p.d.calendar_window; onToggled: p.saveIsland({ calendar_window: checked }) }
        }
    }
}

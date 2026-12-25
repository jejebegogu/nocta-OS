// Alle nocta-sysconf-Einstellungen einer Gruppe als Zeilen. Das Steuerelement richtet sich
// nach dem Typ (choice → Auswahl, bool → Schalter, int → Zahlenfeld, text → Textfeld).
// Gesetzt wird über sysconf.set; Fehler und laufende Polkit-Abfragen stehen in der Zeile.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

NGroup {
    id: g
    property string group
    title: group
    // Schlüssel, die gerade keine Wirkung hätten und deshalb nicht gezeigt werden
    property var hidden: []
    onHiddenChanged: rebuild()
    // Schlüsselliste nur neu bauen, wenn sich die Menge ändert – sonst würden Delegaten (und
    // offene Auswahllisten) bei jedem Neulesen neu erzeugt.
    property var keys: []
    property var byKey: ({})
    property var errors: ({})
    function rebuild() {
        const m = {}, k = [];
        for (const s of sysconf.settings) if (s.group === g.group && g.hidden.indexOf(s.key) < 0) { m[s.key] = s; k.push(s.key) }
        byKey = m;
        if (JSON.stringify(k) !== JSON.stringify(keys)) keys = k;
    }
    Component.onCompleted: rebuild()
    Connections {
        target: sysconf
        function onChanged() { g.rebuild() }
        function onFinished(key, code, message) {
            if (!(key in g.byKey)) return;
            const e = Object.assign({}, g.errors);
            if (code === 0) delete e[key];
            else e[key] = code === 2 ? qsTr("Ungültiger Wert: ") + message
                       : code === 126 ? message
                       : qsTr("Konnte nicht angewendet werden: ") + message;
            g.errors = e;
        }
    }
    visible: keys.length > 0

    Repeater {
        model: g.keys
        delegate: NRow {
            id: row
            required property string modelData
            required property int index
            readonly property var s: g.byKey[modelData] || ({})
            readonly property bool busy: sysconf.busy.indexOf(modelData) >= 0
            readonly property string err: g.errors[modelData] || ""
            title: s.label || modelData
            subtitle: busy ? qsTr("Wird angewendet …") : (err !== "" ? err : (s.help || ""))
            divider: index < g.keys.length - 1
            Loader {
                sourceComponent: row.s.key === "system.timezone" ? tzC
                               : row.s.type === "choice" ? choiceC
                               : row.s.type === "bool" ? boolC
                               : row.s.type === "int" ? intC : textC
                enabled: !row.busy
            }
            Component {
                id: choiceC
                NSelect { model: row.s.choices; current: row.s.value; onPicked: (v) => sysconf.set(row.s.key, v) }
            }
            Component {
                id: tzC
                NSelect { model: sysconf.timezones(); current: row.s.value; onPicked: (v) => sysconf.set(row.s.key, v) }
            }
            Component {
                id: boolC
                NSwitch { checked: row.s.value === true || row.s.value === "true"; onToggled: sysconf.set(row.s.key, checked ? "true" : "false") }
            }
            Component {
                id: intC
                NStepper {
                    value: row.s.value; from: row.s.min; to: row.s.max; unit: row.s.unit || ""
                    step: row.s.max - row.s.min > 1000 ? 10 : 1
                    onCommitted: (v) => sysconf.set(row.s.key, String(v))
                }
            }
            Component {
                id: textC
                NTextField { committedText: row.s.value; onCommitted: (t) => sysconf.set(row.s.key, t) }
            }
        }
    }
}

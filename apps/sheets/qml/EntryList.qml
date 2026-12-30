// Alle Einträge einer Liste und darunter die Fläche für einen neuen
import QtQuick
import Nocta.Sheets
import "Model.js" as M
Column {
    id: l
    property string list
    property var level: undefined   // Spells eines Grades
    property string kind
    property string more: "+"
    property Component entry
    spacing: 8
    Repeater {
        model: KeyModel { keys: Doc.ids(l.list, l.level) }
        Loader {
            required property string key
            width: l.width
            sourceComponent: l.entry
            onLoaded: { item.list = l.list; item.key = key }
        }
    }
    Add { width: l.width; text: l.more; onHit: { const id = M.add(l.list, l.kind); Doc.fresh(id) } }
}

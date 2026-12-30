// Schaden, der nur manchmal zählt: „+1d6 target is prone“. Aufgeklappt je Zeile Schalter, Bausteine und wann; zugeklappt eine Pille zum Anklicken
import QtQuick
import Nocta.Design
import "Model.js" as M
Column {
    id: c
    property string path
    property bool pills
    readonly property int count: { Doc.srev; const e = Doc.open && M.at(path); return e && e.sit ? e.sit.length : 0 }
    visible: !pills || count > 0
    spacing: 5
    Flow { visible: c.pills; width: parent.width; spacing: 5
        Repeater { model: c.pills ? c.count : 0; Tag { required property int index; text: { Doc.rev; const e = M.at(c.path); return e && e.sit && e.sit[index] ? M.sitTxt(c.path, index) : "" } tip: on ? "Counts for the next use" : "Click when it applies"; on: Doc.on(c.path + ".sit." + index + ".up"); onHit: M.sitToggle(c.path, index) } } }
    Txt { visible: !c.pills && c.count > 0; text: "Situational damage"; font.pixelSize: 11; font.weight: Font.Medium; color: "#b4c6ca"; x: 2 }
    Repeater { model: c.pills ? 0 : c.count; Rectangle {
        id: r
        required property int index
        readonly property string at: c.path + ".sit." + index
        width: c.width; height: rc.implicitHeight + 12; radius: 10; color: Doc.on(at + ".up") ? Qt.alpha(Theme.colorAccent, 0.12) : "#0dffffff"
        Behavior on color { ColorAnimation { duration: Theme.durationHover } }
        Column { id: rc; x: 6; y: 6; width: parent.width - 12; spacing: 5
            Toks { width: parent.width; path: r.at + ".dmg"; placeholder: "1d6+ …" }
            Row { width: parent.width; spacing: 6
                Switch { id: sw; on: Doc.on(r.at + ".up"); onHit: M.sitToggle(c.path, r.index); anchors.verticalCenter: parent.verticalCenter }
                Field { width: parent.width - sw.width - rm.width - 12; path: r.at + ".n"; placeholder: "when … e.g. target is prone"; noNode: true }
                Icon { id: rm; name: "x"; danger: true; tip: "Delete"; anchors.verticalCenter: parent.verticalCenter; onHit: M.sitRemove(c.path, r.index) } } } } }
    Tag { visible: !c.pills; text: "+ situational damage"; tip: "Extra damage that only counts sometimes. Switch it on before Use"; onHit: M.sitAdd(c.path) }
}

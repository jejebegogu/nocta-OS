// Zeile unter einem Attribut: Übung, Expertise, Wert
import QtQuick
import Nocta.Design
import "Model.js" as M
Item {
    id: r
    property string ab
    property string skill   // leer: Rettungswürfe
    readonly property int rank: { Doc.srev; return !Doc.open ? 0 : skill ? M.S().skills[skill] || 0 : M.S().ab[ab].save ? 1 : 0 }
    readonly property int value: { Doc.rev; return !Doc.open ? 0 : skill ? M.skill(ab, skill) : M.save(ab) }
    implicitHeight: 20
    HoverHandler { id: hh }
    Row { height: parent.height; spacing: 5
        Dot { square: !r.skill; on: r.rank > 0; anchors.verticalCenter: parent.verticalCenter; tip: r.skill ? "Proficient" : "Proficient in " + M.AB[r.ab] + " saves"; onHit: r.skill ? M.setSkill(r.skill, 1) : M.toggle("ab." + r.ab + ".save") }
        Item { width: 13; height: 20; Dot { visible: r.skill !== ""; on: r.rank > 1; anchors.verticalCenter: parent.verticalCenter; tip: "Expertise"; onHit: M.setSkill(r.skill, 2) } }
        Txt { width: 26; height: 20; horizontalAlignment: Text.AlignRight; font { pixelSize: 12; weight: Font.Bold } text: M.sg(r.value) }
        Txt { height: 20; text: r.skill || "Saving throws"; font.pixelSize: 12; color: Theme.colorTextSecondary } }
    Why { on: hh.hovered; what: () => M.whySkill(r.ab, r.skill) }
    Node { node: r.skill ? "f:skills." + r.skill : "f:ab." + r.ab + ".save"; near: hh.hovered; radius: 7 }
}

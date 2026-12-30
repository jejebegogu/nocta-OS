// Angriffswurf und Rettungswurf, einzeln oder zusammen, samt Bausteinen; jeder kann „situational“ sein
import QtQuick
import Nocta.Design
import "Model.js" as M
Labeled {
    id: r
    property string path
    readonly property var e: Doc.e(path)
    readonly property string roll: { Doc.srev; return e.roll || "" }
    readonly property bool atk: roll === "atk" || roll === "both"
    readonly property bool save: roll === "save" || roll === "both"
    readonly property bool spell: "mat" in e
    label: "Attack or save"; spacing: 5
    component When: Row {
        id: w
        property string k
        readonly property bool on: { Doc.srev; return !!r.e.when && typeof r.e.when[k] === "string" }
        width: parent ? parent.width : 0; spacing: 6
        Tag { id: wt; text: "situational"; size: 11.5; on: w.on; tip: "Only counts sometimes"; anchors.verticalCenter: parent.verticalCenter; onHit: M.whenToggle(r.path, w.k) }
        Loader { width: parent.width - wt.width - 6; active: w.on; visible: active; sourceComponent: Field { path: r.path + ".when." + w.k; placeholder: "when …"; noNode: true } }
    }
    Flow { width: parent.width; spacing: 5
        Tag { text: "None"; on: r.roll === ""; onHit: if (!on) M.setRoll(r.path, "") }
        Tag { text: "Attack roll"; on: r.atk; tip: "Can be combined with a saving throw"; onHit: M.toggleRoll(r.path, "atk") }
        Tag { text: "Saving throw"; on: r.save; tip: "Can be combined with an attack roll"; onHit: M.toggleRoll(r.path, "save") } }
    Toks { visible: r.atk; width: parent.width; path: r.path + ".bonus"; placeholder: { Doc.srev; return r.e.bonus.length ? "+ …" : r.spell ? "Spell attack bonus, or your own" : "6+ …" } }
    When { visible: r.atk; k: "atk" }
    Flow { visible: r.save; width: parent.width; spacing: 4
        Txt { text: "Target rolls"; font.pixelSize: 12; color: Theme.colorTextSecondary; height: 23; rightPadding: 3 }
        Repeater { model: Object.keys(M.AB); Tag { required property string modelData; text: modelData.toUpperCase(); size: 11.5; tip: M.AB[modelData]; on: { Doc.srev; return r.e.sv === modelData } onHit: M.put(r.path + ".sv", modelData) } } }
    Loader { width: parent.width; active: r.save; visible: active; sourceComponent: Toks { path: r.path + (r.roll === "both" ? ".dc" : ".bonus"); placeholder: { Doc.srev; const a = M.at(path); return a && a.length ? "+ …" : "Spell save DC, or your own" } } }
    When { visible: r.save; k: "save" }
}

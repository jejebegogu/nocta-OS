// Angriffswurf oder Rettungswurf samt Bausteinen
import QtQuick
import Nocta.Design
import "Model.js" as M
Labeled {
    id: r
    property string path
    readonly property var e: Doc.e(path)
    readonly property string roll: { Doc.srev; return e.roll || "" }
    label: "Attack or save"; spacing: 5
    Flow { width: parent.width; spacing: 5; Repeater { model: [["", "None"], ["atk", "Attack roll"], ["save", "Saving throw"]]; Tag { required property var modelData; text: modelData[1]; on: r.roll === modelData[0]; onHit: M.put(r.path + ".roll", modelData[0]) } } }
    Flow { visible: r.roll === "save"; width: parent.width; spacing: 4
        Txt { text: "Target rolls"; font.pixelSize: 12; color: Theme.colorTextSecondary; height: 23; rightPadding: 3 }
        Repeater { model: Object.keys(M.AB); Tag { required property string modelData; text: modelData.toUpperCase(); size: 11.5; tip: M.AB[modelData]; on: { Doc.srev; return r.e.sv === modelData } onHit: M.put(r.path + ".sv", modelData) } } }
    Toks { visible: r.roll !== ""; width: parent.width; path: r.path + ".bonus"; placeholder: { Doc.srev; return r.e.bonus.length ? "+ …" : r.roll === "save" ? "Spell save DC, or your own" : "mat" in r.e ? "Spell attack bonus, or your own" : "6+ …" } }
}

import QtQuick
import Nocta.Design
import "Model.js" as M
Column {
    id: t
    spacing: 3
    readonly property int now: { Doc.rev; if (!Doc.open) return 0; const s = M.S().table; for (let i = M.lvl(); i > 0; i--) if (s[i] && s[i].some(v => v !== "" && v !== null && v !== undefined)) return i; return M.lvl() }
    readonly property real cw: (width - 50) / 9
    Flow { width: parent.width; spacing: 5; bottomPadding: 6; Txt { text: "Fill in for me:"; color: Theme.colorTextTertiary; height: 24 } Repeater { model: [["full", "Full caster"], ["half", "Half caster"], ["pact", "Warlock"], ["none", "Clear"]]; Tag { required property var modelData; text: modelData[1]; onHit: M.preset(modelData[0]) } } }
    Row { Txt { width: 50; height: 20; text: "Level"; font.pixelSize: 11; color: "#b4c6ca" } Repeater { model: M.L9; Txt { required property int modelData; width: t.cw; height: 20; text: M.ORD[modelData]; font.pixelSize: 11; color: "#b4c6ca"; horizontalAlignment: Text.AlignHCenter } } }
    Repeater { model: 20; Rectangle {
        id: r
        required property int index
        width: t.width; height: 34; radius: 8; color: t.now === index + 1 ? Qt.alpha(Theme.colorAccent, 0.15) : "transparent"
        Item { width: 26; height: 34; HoverHandler { id: h } Txt { anchors.fill: parent; text: r.index + 1; horizontalAlignment: Text.AlignHCenter } Node { node: "f:table." + (r.index + 1); near: h.hovered; outside: true } }
        Row { x: 50; y: 2; Repeater { model: M.L9; Item { required property int modelData; width: t.cw; height: 30; Field { x: 2; width: t.cw - 4; path: "table." + (r.index + 1) + "." + parent.modelData; number: true } } } } } }
}

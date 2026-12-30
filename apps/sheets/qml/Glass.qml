// Glaskarte hinter ihrem Elternteil; über einem eigenen Hintergrundbild kommt darunter dessen weicher Ausschnitt
import QtQuick
import Nocta.Sheets
Item {
    anchors.fill: parent
    Loader { anchors.fill: parent; active: !!Doc.top && Doc.top.ownBg; sourceComponent: GlassBack { image: Doc.top.softBg } }
    GlassCard { x: -pad; y: -pad; width: parent.width + 2 * pad; height: parent.height + 2 * pad; tint: Doc.top && Doc.top.ownBg ? "#7a182630" : "#5c1e2e39" }
}

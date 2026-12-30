// Woher ein Wert kommt, kurz nach dem Überfahren: Why { on: maus.hovered; what: () => M.whyMod("str") }. Nicht, solange verlinkt wird
import QtQuick
Item {
    id: t
    property bool on
    property var what: null
    readonly property bool go: on && !Doc.link
    onGoChanged: if (go) wait.restart(); else { wait.stop(); if (Doc.top) Doc.top.tip(null, "") }
    Component.onDestruction: if (go && Doc.top) Doc.top.tip(null, "")
    Timer { id: wait; interval: 250; onTriggered: { const o = t.what && Doc.open ? t.what() : null; if (o) Doc.top.tip(t.parent, o) } }
}

// Kurze Erklärung unter dem Zeiger: Tip { on: maus.containsMouse; text: "…" }
import QtQuick
Item {
    id: t
    property bool on
    property string text
    onOnChanged: if (on && text) wait.restart(); else { wait.stop(); if (Doc.top) Doc.top.tip(null, "") }
    Component.onDestruction: if (on && Doc.top) Doc.top.tip(null, "")
    Timer { id: wait; interval: 650; onTriggered: Doc.top.tip(t.parent, t.text) }
}

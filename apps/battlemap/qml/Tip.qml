// Kurzer Hinweis unter dem Mauszeiger; zeigt sich im Fenster über allem (Main.qml, tipBox)
import QtQuick
Item {
    id: t
    anchors.fill: parent
    property bool on
    property string text
    property Item over: parent
    Timer { interval: 450; running: t.on && t.text !== ""; onTriggered: win.tip(t.over, t.text) }
    onOnChanged: if (!on) win.tip(null, "")
}

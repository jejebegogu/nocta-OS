// Einstellungen → System: Wer zeichnet das Bild, und Fehlerbericht als Textdatei (nocta-ctl report)
import QtQuick
import QtQuick.Layouts
import Nocta.Design

NGroup {
    id: d
    property bool active: false
    property string graphics: ""
    property bool software: false
    property bool busy: false
    property bool failed: false
    property string message: ""
    title: qsTr("Diagnose")
    onActiveChanged: if (active) ctl.runAsync("report-status", ["report", "status"])
    Component.onCompleted: if (active) ctl.runAsync("report-status", ["report", "status"])
    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "report-status") {
                d.graphics = (r && r.graphics) || qsTr("nicht abfragbar");
                d.software = !!(r && r.software);
            } else if (tag === "report") {
                d.busy = false;
                d.failed = !(r && r.ok);
                d.message = d.failed ? ((r && r.error) || qsTr("Bericht nicht erstellt")) : qsTr("Gespeichert: ") + r.path;
            }
        }
    }
    NRow {
        title: qsTr("Grafik")
        subtitle: d.graphics === "" ? qsTr("Wird abgefragt …") : d.graphics
    }
    NRow {
        title: qsTr("Fehlerbericht"); divider: false
        subtitle: d.busy ? qsTr("Wird gesammelt …") : d.message !== "" ? d.message
                : qsTr("Schreibt Messwerte zu Rucklern, Grafik, USB und Proton-Spielen in eine Textdatei. Den Ordner legst du unter Speicherorte fest. Es wird nichts verschickt.")
        TextButton {
            text: qsTr("Bericht erstellen"); enabled: !d.busy
            onClicked: { d.busy = true; d.message = ""; ctl.runAsync("report", ["report"]) }
        }
    }
}

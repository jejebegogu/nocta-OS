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
    title: "Diagnose"
    onActiveChanged: if (active) ctl.runAsync("report-status", ["report", "status"])
    Component.onCompleted: if (active) ctl.runAsync("report-status", ["report", "status"])
    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "report-status") {
                d.graphics = (r && r.graphics) || "nicht abfragbar";
                d.software = !!(r && r.software);
            } else if (tag === "report") {
                d.busy = false;
                d.failed = !(r && r.ok);
                d.message = d.failed ? ((r && r.error) || "Bericht nicht erstellt") : "Gespeichert: " + r.path;
            }
        }
    }
    NRow {
        title: "Grafik"
        subtitle: d.graphics === "" ? "Wird abgefragt …" : d.graphics
    }
    NRow {
        title: "Fehlerbericht"; divider: false
        subtitle: d.busy ? "Wird gesammelt …" : d.message !== "" ? d.message
                : "Schreibt Messwerte zu Rucklern, Grafik, USB und Proton-Spielen in eine Textdatei unter Dokumente. Es wird nichts verschickt."
        TextButton {
            text: "Bericht erstellen"; enabled: !d.busy
            onClicked: { d.busy = true; d.message = ""; ctl.runAsync("report", ["report"]) }
        }
    }
}

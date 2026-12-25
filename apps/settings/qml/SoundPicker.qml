// Dateiauswahl für eigene Klänge: Ordner durchgehen, Datei anklicken (spielt sie vor), übernehmen.
// Zeigt nur Ordner und Ton-/Videodateien. Liegt als Glasplatte über dem ganzen Fenster.
import QtQuick
import QtQuick.Layouts
import Qt.labs.folderlistmodel
import Nocta.Design

FocusScope {
    id: p
    property string title: ""
    property var formats: []
    property bool busy: false
    property string error: ""
    property string selected: ""
    signal chosen(string path)
    signal listen(string path)
    signal closed()
    visible: false
    z: 100

    function open() { error = ""; selected = ""; busy = false; visible = true; forceActiveFocus() }
    function close() { if (!visible) return; visible = false; closed() }
    function go(url) { selected = ""; error = ""; files.folder = url }
    Keys.onEscapePressed: close()
    Keys.onReturnPressed: if (selected !== "" && !busy) chosen(selected)

    FolderListModel {
        id: files
        folder: ctl.folders().length ? ctl.folders()[0].url : "file:///"
        showDirsFirst: true; showDotAndDotDot: false
        caseSensitive: false
        nameFilters: p.formats.map(f => "*." + f)
        sortField: FolderListModel.Name; sortCaseSensitive: false
    }

    Rectangle { anchors.fill: parent; color: Theme.colorOverlay }
    MouseArea { anchors.fill: parent; hoverEnabled: true; onClicked: p.close(); onWheel: (w) => w.accepted = true }

    Rectangle {
        anchors.centerIn: parent
        width: Math.min(parent.width - 48, 640); height: Math.min(parent.height - 48, 460)
        radius: Theme.radiusLg
        color: Theme.colorBackground
        border.width: 1; border.color: Theme.colorEdgeLight
        MouseArea { anchors.fill: parent } // Klicks auf die Platte schließen nicht
        ColumnLayout {
            anchors.fill: parent; anchors.margins: Theme.spacingLg
            spacing: Theme.spacingMd
            Text {
                Layout.fillWidth: true; elide: Text.ElideRight
                text: p.title; color: Theme.colorTextPrimary
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold
            }
            Flow {
                Layout.fillWidth: true; spacing: Theme.spacingSm
                Repeater {
                    model: ctl.folders()
                    delegate: TextButton { required property var modelData; text: modelData.name; onClicked: p.go(modelData.url) }
                }
            }
            RowLayout {
                spacing: Theme.spacingSm
                TextButton { text: qsTr("Nach oben"); enabled: String(files.parentFolder) !== ""; onClicked: p.go(files.parentFolder) }
                Text {
                    Layout.fillWidth: true; elide: Text.ElideLeft
                    text: decodeURIComponent(String(files.folder).replace(/^file:\/\//, "")) || "/"
                    color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                }
            }
            Rectangle {
                Layout.fillWidth: true; Layout.fillHeight: true
                radius: Theme.radiusMd; color: Theme.colorSurfaceSunken
                border.width: 1; border.color: Theme.colorEdgeDark
                ListView {
                    id: list
                    anchors.fill: parent; anchors.margins: 6
                    clip: true; model: files
                    delegate: Rectangle {
                        id: f
                        required property string fileName
                        required property string filePath
                        required property url fileUrl
                        required property bool fileIsDir
                        width: list.width; height: 34; radius: Theme.radiusSm
                        color: p.selected === filePath ? Theme.colorStateSelected : (fma.containsMouse ? Theme.colorStateHover : "transparent")
                        NGlyph { id: g; x: 10; anchors.verticalCenter: parent.verticalCenter; width: 16; height: 16; name: f.fileIsDir ? "forward" : "audio"; color: f.fileIsDir ? Theme.colorTextTertiary : Theme.colorAccent }
                        Text {
                            anchors.left: g.right; anchors.leftMargin: 10; anchors.right: parent.right; anchors.rightMargin: 10
                            anchors.verticalCenter: parent.verticalCenter; elide: Text.ElideMiddle
                            text: f.fileName; textFormat: Text.PlainText; color: Theme.colorTextPrimary
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                        }
                        MouseArea {
                            id: fma
                            anchors.fill: parent; hoverEnabled: true
                            onClicked: {
                                if (f.fileIsDir) { p.go(f.fileUrl); return; }
                                p.selected = f.filePath; p.error = ""; p.listen(f.filePath);
                            }
                            onDoubleClicked: if (!f.fileIsDir && !p.busy) p.chosen(f.filePath)
                        }
                    }
                }
                Text {
                    anchors.centerIn: parent; visible: files.count === 0
                    text: qsTr("Hier liegen keine Ordner oder Tondateien")
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                }
            }
            RowLayout {
                spacing: Theme.spacingSm
                Text {
                    Layout.fillWidth: true; wrapMode: Text.Wrap; maximumLineCount: 2; elide: Text.ElideRight
                    text: p.error !== "" ? p.error : (p.busy ? qsTr("Wird eingelesen …") : qsTr("Anklicken spielt die Datei vor."))
                    color: p.error !== "" ? Theme.colorDanger : Theme.colorTextTertiary
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                }
                TextButton { text: qsTr("Abbrechen"); onClicked: p.close() }
                TextButton { text: qsTr("Übernehmen"); primary: true; enabled: p.selected !== "" && !p.busy; onClicked: p.chosen(p.selected) }
            }
        }
    }
}

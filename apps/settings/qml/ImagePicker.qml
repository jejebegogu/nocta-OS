// Dateiauswahl für Hintergrundbilder und Zeigerpakete: Ordner durchgehen, Datei anklicken, übernehmen.
// Zeigt nur Ordner und Bilder, Bilder mit Vorschau. Liegt als Platte über dem ganzen Fenster.
import QtQuick
import QtQuick.Layouts
import Qt.labs.folderlistmodel
import Nocta.Design

FocusScope {
    id: p
    property var formats: []
    property string title: qsTr("Bild auswählen")
    property string hint: qsTr("JPG, PNG und WebP")
    property string emptyText: qsTr("Hier liegen keine Ordner oder Bilder")
    property bool preview: true // Dateien sind Bilder
    property url start: places.length ? places[0].url : "file:///"
    property bool busy: false
    property string error: ""
    property string selected: ""
    readonly property var places: ctl.folders().filter(f => f.name !== qsTr("Musik") && f.name !== qsTr("Videos"))
    signal chosen(string path)
    visible: false
    z: 100

    function open() { error = ""; selected = ""; busy = false; visible = true; forceActiveFocus() }
    function close() { visible = false }
    function go(url) { selected = ""; error = ""; files.folder = url }
    Keys.onEscapePressed: close()
    Keys.onReturnPressed: if (selected !== "" && !busy) chosen(selected)

    FolderListModel {
        id: files
        folder: p.start
        showDirsFirst: true; showDotAndDotDot: false
        caseSensitive: false
        nameFilters: p.formats.map(f => "*." + f)
        sortField: FolderListModel.Name; sortCaseSensitive: false
    }

    Rectangle { anchors.fill: parent; color: Theme.colorOverlay }
    MouseArea { anchors.fill: parent; hoverEnabled: true; onClicked: p.close(); onWheel: (w) => w.accepted = true }

    Rectangle {
        anchors.centerIn: parent
        width: Math.min(parent.width - 48, 760); height: Math.min(parent.height - 48, 560)
        radius: Theme.radiusLg
        color: Theme.colorBackground
        border.width: 1; border.color: Theme.colorEdgeLight
        MouseArea { anchors.fill: parent } // Klicks auf die Platte schließen nicht
        ColumnLayout {
            anchors.fill: parent; anchors.margins: Theme.spacingLg
            spacing: Theme.spacingMd
            Text {
                text: p.title; color: Theme.colorTextPrimary
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold
            }
            Flow {
                Layout.fillWidth: true; spacing: Theme.spacingSm
                Repeater {
                    model: p.places
                    delegate: TextButton { required property var modelData; text: modelData.name; onClicked: p.go(modelData.url) }
                }
            }
            RowLayout {
                spacing: Theme.spacingSm
                TextButton { text: qsTr("Nach oben"); enabled: String(files.parentFolder) !== ""; onClicked: p.go(files.parentFolder) }
                Text {
                    Layout.fillWidth: true; elide: Text.ElideLeft
                    text: decodeURIComponent(String(files.folder).replace(/^file:\/\//, "")) || "/"
                    textFormat: Text.PlainText
                    color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                }
            }
            Rectangle {
                Layout.fillWidth: true; Layout.fillHeight: true
                radius: Theme.radiusMd; color: Theme.colorSurfaceSunken
                border.width: 1; border.color: Theme.colorEdgeDark
                GridView {
                    id: grid
                    anchors.fill: parent; anchors.margins: 6
                    clip: true; model: files
                    cellWidth: width / Math.max(2, Math.floor(width / 160)); cellHeight: cellWidth * 0.62 + 26
                    delegate: Item {
                        id: f
                        required property string fileName
                        required property string filePath
                        required property url fileUrl
                        required property bool fileIsDir
                        width: grid.cellWidth; height: grid.cellHeight
                        Rectangle {
                            anchors.fill: parent; anchors.margins: 4; radius: Theme.radiusMd
                            color: p.selected === f.filePath ? Theme.colorStateSelected : (fma.containsMouse ? Theme.colorStateHover : "transparent")
                            border.width: p.selected === f.filePath ? 2 : 0; border.color: Theme.colorAccent
                            Item {
                                id: pic
                                x: 6; y: 6; width: parent.width - 12; height: parent.height - 32
                                Image {
                                    id: img
                                    anchors.fill: parent; visible: status === Image.Ready
                                    source: f.fileIsDir || !p.preview || !p.visible ? "" : f.fileUrl
                                    // Klein und im Hintergrund lesen, sonst hängt die Liste bei großen Fotos
                                    asynchronous: true; autoTransform: true; sourceSize: Qt.size(320, 200)
                                    fillMode: Image.PreserveAspectFit; smooth: true
                                }
                                NGlyph {
                                    anchors.centerIn: parent; visible: !img.visible; width: 28; height: 28
                                    name: f.fileIsDir ? "folder" : (p.preview ? "image" : "doc"); color: f.fileIsDir ? Theme.colorAccent : Theme.colorTextTertiary
                                }
                            }
                            Text {
                                anchors.bottom: parent.bottom; anchors.bottomMargin: 5; x: 6; width: parent.width - 12
                                horizontalAlignment: Text.AlignHCenter; elide: Text.ElideMiddle
                                text: f.fileName; textFormat: Text.PlainText; color: Theme.colorTextPrimary
                                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                            }
                        }
                        MouseArea {
                            id: fma
                            anchors.fill: parent; hoverEnabled: true; enabled: !p.busy
                            onClicked: {
                                if (f.fileIsDir) { p.go(f.fileUrl); return }
                                p.selected = f.filePath; p.error = ""
                            }
                            onDoubleClicked: if (!f.fileIsDir) p.chosen(f.filePath)
                        }
                    }
                }
                Text {
                    anchors.centerIn: parent; visible: files.count === 0
                    text: p.emptyText
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                }
            }
            RowLayout {
                spacing: Theme.spacingSm
                Text {
                    Layout.fillWidth: true; wrapMode: Text.Wrap; maximumLineCount: 2; elide: Text.ElideRight
                    text: p.error !== "" ? p.error : (p.busy ? qsTr("Wird eingelesen …") : p.hint)
                    color: p.error !== "" ? Theme.colorDanger : Theme.colorTextTertiary
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                }
                TextButton { text: qsTr("Abbrechen"); onClicked: p.close() }
                TextButton { text: qsTr("Übernehmen"); primary: true; enabled: p.selected !== "" && !p.busy; onClicked: p.chosen(p.selected) }
            }
        }
    }
}

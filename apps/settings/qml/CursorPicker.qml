// Auswahl für einen Zeiger: links die Rollen, rechts alle Zeiger eines Pakets als Bilder mit Dateinamen. Ein Klick
// gilt sofort, die Platte bleibt offen, damit sich mehrere Rollen am Stück belegen lassen.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

FocusScope {
    id: p
    property var roles: []
    property var packs: []
    property var names: ({})
    property string error: ""
    property string role: ""
    property string pack: ""
    property string variant: ""
    signal assigned(string role, string source)
    signal importWanted()
    signal removeWanted(string name)
    readonly property var roleData: roles.find(r => r.role === role) || ({})
    readonly property var packData: packs.find(k => k.name === pack) || packs[0] || ({ variants: [] })
    readonly property var variantData: packData.variants.find(v => v.name === variant) || packData.variants[0] || ({ cursors: [] })
    visible: false
    z: 90

    function open(r) {
        // Mit dem Paket anfangen, aus dem der Zeiger gerade kommt; ein frisch eingefügtes geht vor
        if (!pack) show(r)
        role = r; visible = true; forceActiveFocus()
    }
    function show(r) {
        const s = (roles.find(x => x.role === r) || {}).shown
        for (const k of packs) for (const v of k.variants)
            if (v.cursors.some(c => c.source === s)) { pack = k.name; variant = v.name; return }
    }
    function close() { visible = false; pack = ""; variant = "" }
    Keys.onEscapePressed: close()

    Rectangle { anchors.fill: parent; color: Theme.colorOverlay }
    MouseArea { anchors.fill: parent; hoverEnabled: true; onClicked: p.close(); onWheel: (w) => w.accepted = true }

    Rectangle {
        anchors.centerIn: parent
        width: Math.min(parent.width - 48, 860); height: Math.min(parent.height - 48, 640)
        radius: Theme.radiusLg
        color: Theme.colorBackground
        border.width: 1; border.color: Theme.colorEdgeLight
        MouseArea { anchors.fill: parent } // Klicks auf die Platte schließen nicht
        RowLayout {
            anchors.fill: parent; anchors.margins: Theme.spacingLg
            spacing: Theme.spacingLg
            ListView {
                Layout.preferredWidth: 184; Layout.fillHeight: true
                clip: true; model: p.roles; spacing: 2
                delegate: Rectangle {
                    id: rr
                    required property var modelData
                    readonly property bool on: modelData.role === p.role
                    width: ListView.view.width; height: 38; radius: Theme.radiusMd
                    color: on ? Theme.colorStateSelected : (rma.containsMouse ? Theme.colorStateHover : "transparent")
                    activeFocusOnTab: true
                    border.width: activeFocus ? 2 : 0; border.color: Theme.colorFocusRing
                    Keys.onReturnPressed: p.role = modelData.role
                    Keys.onSpacePressed: p.role = modelData.role
                    Accessible.role: Accessible.RadioButton; Accessible.name: p.names[modelData.role]; Accessible.checked: on
                    Image {
                        x: 8; anchors.verticalCenter: parent.verticalCenter; width: 26; height: 26
                        source: rr.modelData.preview ? "file://" + rr.modelData.preview.split("/").map(encodeURIComponent).join("/") : ""
                        fillMode: Image.PreserveAspectFit; smooth: true; mipmap: true
                    }
                    Text {
                        anchors.left: parent.left; anchors.leftMargin: 44; anchors.right: parent.right; anchors.rightMargin: 20
                        anchors.verticalCenter: parent.verticalCenter; elide: Text.ElideRight
                        text: p.names[rr.modelData.role]; color: rr.on ? Theme.colorTextPrimary : Theme.colorTextSecondary
                        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                    }
                    Rectangle {
                        visible: !!rr.modelData.source
                        anchors.right: parent.right; anchors.rightMargin: 9; anchors.verticalCenter: parent.verticalCenter
                        width: 7; height: 7; radius: 3.5; color: Theme.colorAccent
                    }
                    MouseArea { id: rma; anchors.fill: parent; hoverEnabled: true; onClicked: p.role = rr.modelData.role }
                }
            }
            ColumnLayout {
                Layout.fillWidth: true; Layout.fillHeight: true
                spacing: Theme.spacingMd
                Text {
                    text: qsTr("Bild für „%1“").arg(p.names[p.role] || "")
                    color: Theme.colorTextPrimary; Layout.fillWidth: true; elide: Text.ElideRight
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold
                }
                RowLayout {
                    spacing: Theme.spacingSm
                    NSelect {
                        Layout.fillWidth: true; Layout.preferredWidth: 1
                        model: p.packs.map(k => ({ value: k.name, label: k.label }))
                        current: p.packData.name || ""
                        onPicked: (v) => { p.variant = ""; p.pack = v }
                    }
                    NSelect {
                        visible: p.packData.variants.length > 1
                        Layout.fillWidth: true; Layout.preferredWidth: 1
                        model: p.packData.variants.map(v => ({ value: v.name, label: v.name }))
                        current: p.variantData.name || ""
                        onPicked: (v) => p.variant = v
                    }
                }
                Rectangle {
                    Layout.fillWidth: true; Layout.fillHeight: true
                    radius: Theme.radiusMd; color: Theme.colorSurfaceSunken
                    border.width: 1; border.color: Theme.colorEdgeDark
                    GridView {
                        id: grid
                        anchors.fill: parent; anchors.margins: 6
                        clip: true; model: p.variantData.cursors
                        cellWidth: width / Math.max(2, Math.floor(width / 116)); cellHeight: 112
                        delegate: Item {
                            id: cell
                            required property var modelData
                            width: grid.cellWidth; height: grid.cellHeight
                            PointerTile {
                                anchors.fill: parent; anchors.margins: 4
                                pictureSize: 52
                                label: p.packData.name === "nocta-zeiger" && p.names[cell.modelData.name] ? p.names[cell.modelData.name] : cell.modelData.name
                                note: cell.modelData.animated ? qsTr("animiert") : ""
                                preview: cell.modelData.preview
                                selected: p.roleData.shown === cell.modelData.source
                                onPicked: p.assigned(p.role, cell.modelData.source)
                            }
                        }
                    }
                }
                Text {
                    visible: p.error !== ""; Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: p.error; color: Theme.colorDanger
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                }
                RowLayout {
                    spacing: Theme.spacingSm
                    TextButton { text: qsTr("Zurücksetzen"); enabled: !!p.roleData.source; onClicked: p.assigned(p.role, "") }
                    TextButton { visible: !!p.packData.own; text: qsTr("Paket entfernen"); danger: true; onClicked: { const n = p.packData.name; p.pack = "nocta-zeiger"; p.variant = ""; p.removeWanted(n) } }
                    Item { Layout.fillWidth: true }
                    TextButton { text: qsTr("Paket einfügen …"); onClicked: p.importWanted() }
                    TextButton { text: qsTr("Fertig"); primary: true; onClicked: p.close() }
                }
            }
        }
    }
}

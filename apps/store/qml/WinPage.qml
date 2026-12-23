// Windows-Apps und Flathub-Apps: Suche im offiziellen WinGet-Katalog, Details und stille Installation über
// nocta-winget (nocta-pe, ohne Wine). Alles, was hier steht, kommt aus dem echten Katalog.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

Item {
    id: page
    // Quelle: winget (Windows-Apps) oder flathub (D-044); beide mit gleicher Schnittstelle
    property var src: winget
    property string unavailableTitle: "Windows-Apps sind nicht verfügbar"
    property string unavailableText: "nocta-winget wurde nicht gefunden. Ohne es lassen sich keine Windows-Programme suchen oder installieren."
    property string searchName: "Windows-Programme suchen"
    property string searchHint: "Windows-Programme suchen – z. B. notepad, 7zip, inno"
    property string searching: page.searching
    property string intro: page.intro
    property string query: ""
    property string selected: ""
    readonly property var palette: ["#5EE8D2", "#C4644D", "#B8963A", "#8CCBF2", "#E07A93", "#2A9D8F"]
    function hash(s) { let h = 0; for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0; return h }
    function mb(b) { return b >= 1048576 ? (b / 1048576).toFixed(1).replace(".", ",") + " MB" : Math.max(1, Math.round(b / 1024)) + " kB" }
    readonly property var stageText: ({ download: "Wird geladen", verify: "Wird geprüft", install: "Wird installiert", done: "Installiert" })

    Connections {
        target: page.src
        function onFinished(action, ok) {
            if (action === "install" && ok) page.src.show(page.selected)
        }
    }

    // Ohne nocta-winget
    Column {
        visible: !page.src.available; anchors.centerIn: parent; spacing: 8; width: 440
        Text { width: parent.width; horizontalAlignment: Text.AlignHCenter; text: page.unavailableTitle; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
        Text { width: parent.width; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.Wrap; text: page.unavailableText; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
    }

    RowLayout {
        visible: page.src.available
        anchors.fill: parent; anchors.margins: Theme.spacingXl; spacing: Theme.spacingLg

        ColumnLayout {
            Layout.fillWidth: true; Layout.fillHeight: true; spacing: Theme.spacingLg
            Rectangle { // Suchpille
                Layout.fillWidth: true; Layout.preferredHeight: 44; radius: 22
                color: Theme.colorSurfaceSunken; opacity: 0.92
                border.width: ws.activeFocus ? 1.5 : 1; border.color: ws.activeFocus ? Theme.colorFocusRing : Theme.colorBorder
                NGlyph { id: wg; x: 16; anchors.verticalCenter: parent.verticalCenter; width: 18; height: 18; name: "search"; color: Theme.colorTextTertiary }
                TextInput {
                    id: ws
                    anchors.left: wg.right; anchors.leftMargin: 10; anchors.right: parent.right; anchors.rightMargin: 16; anchors.verticalCenter: parent.verticalCenter
                    color: Theme.colorTextPrimary; clip: true; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg
                    Accessible.name: page.searchName
                    onAccepted: if (text.trim() && !page.src.busy) { page.query = text.trim(); page.src.search(page.query) }
                    Text { visible: !parent.text; text: page.searchHint; color: Theme.colorTextTertiary; font: parent.font }
                }
            }
            Text {
                text: page.src.busy && page.src.action === "search" ? page.searching
                    : page.query ? (page.src.results.length + " Treffer für „" + page.query + "“")
                    : page.intro
                color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold; font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
            }
            ListView {
                Layout.fillWidth: true; Layout.fillHeight: true; clip: true; spacing: 4
                model: page.src.results
                delegate: Rectangle {
                    id: r
                    required property var modelData
                    readonly property bool sel: page.selected === modelData.id
                    readonly property bool hov: rm.containsMouse
                    width: ListView.view.width; height: 64; radius: Theme.radiusLg
                    color: sel ? Theme.colorStateSelected : "transparent"
                    border.width: sel ? 1 : 0; border.color: Theme.colorEdgeLightSoft
                    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    // Schweben mit Schatten und Füllung von links unten (DESIGN.md)
                    transform: Translate {
                        x: r.hov ? 3 : 0; y: r.hov ? -2 : 0
                        Behavior on x { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        Behavior on y { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    }
                    Repeater {
                        model: 3
                        Rectangle {
                            required property int index
                            z: -1; x: -(index + 1) - 1; width: r.width + 2 * (index + 1)
                            y: 3 + index; height: r.height + index; radius: r.radius + index
                            color: Theme.colorBelly; opacity: (r.hov ? 1 : (r.sel ? 0.6 : 0)) * [0.5, 0.28, 0.14][index]
                            Behavior on opacity { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        }
                    }
                    Rectangle {
                        anchors.fill: parent; radius: parent.radius; color: Theme.colorSheen
                        transformOrigin: Item.BottomLeft
                        scale: r.hov && !r.sel ? 1 : 0; opacity: r.hov && !r.sel ? 0.7 : 0
                        Behavior on scale { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        Behavior on opacity { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    }
                    Rectangle {
                        id: tile; x: 12; anchors.verticalCenter: parent.verticalCenter; width: 42; height: 42; radius: 11
                        readonly property color c: page.palette[page.hash(r.modelData.name || r.modelData.id) % page.palette.length]
                        gradient: Gradient { GradientStop { position: 0; color: Qt.lighter(tile.c, 1.15) } GradientStop { position: 1; color: Qt.darker(tile.c, 1.6) } }
                        border.width: 1; border.color: Theme.colorEdgeLight
                        Text { anchors.centerIn: parent; text: (r.modelData.name || r.modelData.id).charAt(0).toUpperCase(); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: 19; font.weight: Font.Bold }
                    }
                    Column {
                        anchors.left: tile.right; anchors.leftMargin: 14; anchors.right: parent.right; anchors.rightMargin: 14; anchors.verticalCenter: parent.verticalCenter; spacing: 2
                        Text { width: parent.width; elide: Text.ElideRight; text: r.modelData.name || r.modelData.id; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg; font.weight: Font.DemiBold }
                        Text { width: parent.width; elide: Text.ElideRight; text: (r.modelData.publisher || "") + " · " + (r.modelData.version || "") + (page.src.installed.indexOf(r.modelData.id) >= 0 ? " · installiert" : ""); color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1 }
                    }
                    MouseArea { id: rm; anchors.fill: parent; hoverEnabled: true; enabled: !page.src.busy
                        onClicked: { page.selected = r.modelData.id; page.src.show(r.modelData.id) } }
                }
            }
        }

        // Details
        Rectangle {
            id: card
            visible: page.selected !== ""
            Layout.preferredWidth: 320; Layout.fillHeight: true
            radius: Theme.radiusXl; color: Theme.colorSurfaceRaised; border.width: 1; border.color: Theme.colorEdgeLight
            readonly property var d: page.src.detail && page.src.detail.id === page.selected ? page.src.detail : ({})
            readonly property bool loading: page.src.busy && page.src.action === "show"
            readonly property bool installing: page.src.busy && page.src.action === "install" && page.src.target === page.selected
            readonly property bool done: page.src.installed.indexOf(page.selected) >= 0
            // nocta-winget meldet installable=false samt Grund (z. B. MSI, nur ARM64)
            readonly property bool blocked: card.d.installable === false
            ColumnLayout {
                anchors.fill: parent; anchors.margins: Theme.spacingLg; spacing: Theme.spacingMd
                Text { Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.d.name || page.selected; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeHeadline; font.weight: Font.DemiBold }
                Text { Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.loading ? "Details werden geladen …" : (card.d.publisher || "") + (card.d.version ? " · Version " + card.d.version : ""); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                Text { Layout.fillWidth: true; Layout.fillHeight: true; wrapMode: Text.Wrap; elide: Text.ElideRight; text: card.d.description || ""; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; lineHeight: 1.3 }
                Repeater {
                    model: [
                        { k: "Lizenz", v: card.d.license || "" },
                        { k: "Installer", v: card.d.installer_type || "" },
                        { k: "Größe", v: card.d.size ? page.mb(card.d.size) : "" },
                        { k: "Webseite", v: card.d.homepage || "" }
                    ]
                    delegate: RowLayout {
                        required property var modelData
                        visible: modelData.v !== ""
                        Layout.fillWidth: true
                        Text { text: modelData.k; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; Layout.preferredWidth: 80 }
                        Text { Layout.fillWidth: true; elide: Text.ElideRight; text: modelData.v; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1 }
                    }
                }
                // Installieren: Knopf, der sich beim Installieren in einen Fortschrittsbalken
                // verwandelt; die Füllung läuft weich hinterher
                Rectangle {
                    id: ib
                    Layout.fillWidth: true; Layout.preferredHeight: 40; radius: 20
                    readonly property bool hov: im.containsMouse && !card.installing
                    color: card.installing ? Theme.colorSurfaceSunken : (card.done || card.blocked ? Qt.rgba(1, 1, 1, 0.06) : Theme.colorAccent)
                    border.width: card.installing || card.done || card.blocked ? 1 : 0; border.color: Theme.colorBorder
                    scale: hov ? 1.03 : 1
                    Behavior on scale { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    Behavior on color { ColorAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    clip: true
                    Rectangle {
                        visible: card.installing
                        height: parent.height; radius: parent.radius; color: Theme.colorAccentSubtle
                        width: parent.width * Math.max(0.06, page.src.progress)
                        Behavior on width { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    }
                    Text {
                        anchors.centerIn: parent
                        text: card.installing ? (page.stageText[page.src.stage] || "Bitte warten") + " · " + Math.round(page.src.progress * 100) + " %"
                            : card.done ? "Installiert" : card.blocked ? "Nicht installierbar" : "Installieren"
                        color: card.blocked ? Theme.colorTextTertiary : card.installing || card.done ? Theme.colorTextPrimary : Theme.colorTextOnAccent
                        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
                    }
                    Accessible.role: Accessible.Button; Accessible.name: "Installieren: " + (card.d.name || page.selected)
                    MouseArea { id: im; anchors.fill: parent; hoverEnabled: true; enabled: !page.src.busy && !card.done && !card.loading && !card.blocked
                        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onClicked: page.src.install(page.selected) }
                }
                Text {
                    visible: card.blocked && !!card.d.reason
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: card.d.reason || ""; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                }
                Text {
                    visible: page.src.error !== "" && page.src.target === page.selected
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: page.src.error; color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                }
            }
        }
    }
}

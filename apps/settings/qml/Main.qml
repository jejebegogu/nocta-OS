// Einstellungen: Seitenleiste + Seiten. Nur Einstellungen mit echtem Backend; fehlt eines, steht
// dort ehrlich, warum (SPEC: keine vorgetäuschten Funktionen).
import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Nocta.Design

Window {
    id: win
    width: 880; height: 580
    minimumWidth: 640; minimumHeight: 420
    visible: true
    title: qsTr("Einstellungen")
    color: "transparent" // Glas kommt vom Compositor

    property int page: 0
    // `nocta-settings --page NAME` öffnet direkt eine Seite (z. B. aus dem Leistenmenü)
    // (erst nach dem ersten Bild umschalten; direkt in onCompleted stürzt Qt 6.4 unter Wayland ab)
    Timer {
        running: startPage !== ""; interval: 1
        onTriggered: win.open(startPage, startFind)
    }
    // Auch für einen zweiten Start, der hierher weitergereicht wird (D-237); leer = Seite bleibt
    function open(page, find) {
        if (page !== "") go(page)
        if (find !== "") { jumpTimer.target = qsTr(find); jumpTimer.tries = 0; jumpTimer.restart() }
    }
    readonly property var st: ctl.state
    readonly property var sys: st.system || ({})
    // name ist auch die Kennung der Seite (--page, Suche) und bleibt deutsch, angezeigt wird qsTr(name)
    // section: beginnt einen Abschnitt, die Seitenleiste zieht davor einen Trennstrich
    readonly property var pages: [
        { name: "Netzwerk", glyph: "wifi", groups: ["Netzwerk"] },
        { name: "Bluetooth", glyph: "bluetooth" },
        { name: "Aussehen", section: true, glyph: "palette", tabs: ["Hintergrund", "Farben & Glas", "Mauszeiger", "Animationen"] },
        { name: "Ton", glyph: "sound" },
        { name: "Anzeige", glyph: "display" },
        { name: "Mitteilungen", glyph: "bell" },
        { name: "Energie", glyph: "battery", groups: ["Energie"] },
        { name: "System", section: true, glyph: "gear", groups: ["System", "Sitzung"] },
        { name: "Eingabe & Geräte", glyph: "keyboard", groups: ["Eingabe", "Geräte"] },
        { name: "Tastenkürzel", glyph: "shortcut" },
        { name: "Leistung", glyph: "chip", groups: ["Leistung", "Protokolle"] },
        { name: "Wiederherstellung", glyph: "history" },
        { name: "Boot-Manager", glyph: "boot" },
        { name: "Leiste", section: true, glyph: "panel" },
        { name: "Dock", glyph: "dock" },
        { name: "Widgets", glyph: "widgets" },
        { name: "Systemklänge", glyph: "audio" },
        { name: "Apps", section: true, glyph: "desktop" },
        { name: "Browser", glyph: "globe" },
        { name: "Terminal", glyph: "terminal" },
        { name: "Über dieses System", section: true, glyph: "info" }
    ]
    // tabs: Reiter einer Seite (D-232). Ein Reiter ist überall so ansprechbar wie eine Seite (--page, Suche,
    // objectName), sein Name darf deshalb nicht doppelt vorkommen. here = was gerade zu sehen ist.
    property var chosenTabs: ({})
    readonly property string here: tabOf(pages[page])
    function tabOf(p) { return p.tabs ? (chosenTabs[p.name] || p.tabs[0]) : p.name }
    function parentOf(name) { return pages.find(p => (p.tabs || []).indexOf(name) >= 0) || null }
    function go(name) {
        const same = n => n === name || qsTr(n) === name
        const i = pages.findIndex(p => same(p.name) || (p.tabs || []).some(same))
        if (i < 0) return
        const t = (pages[i].tabs || []).find(same)
        if (t) chosenTabs = Object.assign({}, chosenTabs, { [pages[i].name]: t })
        page = i
    }
    // Schalter von nocta-sysconf, die eine eigene Seite schon bedient (Bluetooth.qml)
    readonly property var hiddenKeys: ["hardware.bluetooth"]
    readonly property int aboutPage: pages.length - 1
    // Gruppen, die keiner Seite zugeordnet sind, landen unter „Leistung“ (nichts geht verloren,
    // wenn nocta-sysconf neue Gruppen bekommt).
    readonly property var extraGroups: {
        const known = ["Boot-Manager"].concat(...pages.map(p => p.groups || []));
        const out = [];
        for (const s of sysconf.settings) if (known.indexOf(s.group) < 0 && out.indexOf(s.group) < 0) out.push(s.group);
        return out;
    }

    function gb(b) { return b === undefined || b === null ? "–" : (b / 1073741824).toFixed(b >= 107374182400 ? 0 : 1).replace(".", Qt.locale().decimalPoint) + qsTr(" GB") }
    function pct(v) { return Math.round(v * 100) + " %" }

    // Suche (D-097): findet Seiten, jede Zeile (NRow-Titel und -Untertitel, von selbst aus dem
    // Inhalt gelesen), die Systemeinstellungen von nocta-sysconf und Alltagswörter aus
    // /usr/share/nocta/settings-search.json. Neue Seiten brauchen nur objectName = Seitenname
    // auf ihrem obersten Block, dann sind ihre Zeilen auffindbar.
    property string query: ""
    property int sel: 0
    readonly property var results: query.trim() === "" ? [] : search(query)
    onResultsChanged: sel = 0
    function fold(t) {
        return String(t || "").toLowerCase().replace(/ä/g, "a").replace(/ö/g, "o").replace(/ü/g, "u").replace(/ß/g, "ss")
    }
    function collect(item, page, out) {
        const ch = item.children || []
        for (let i = 0; i < ch.length; i++) {
            const c = ch[i]
            if (typeof c.title === "string" && c.title !== "" && c.subtitle !== undefined && c.control !== undefined)
                out.push({ page: page, title: c.title, sub: typeof c.subtitle === "string" ? c.subtitle : "", words: "" })
            else if (typeof c.title === "string" && c.title !== "" && c.rows !== undefined) // Gruppenüberschrift
                out.push({ page: page, title: c.title, sub: "", words: "" })
            collect(c, page, out)
        }
    }
    function buildIndex() {
        const out = [].concat(...pages.map(p => [p.name].concat(p.tabs || []))).map(n => ({ page: n, title: qsTr(n), sub: "", words: "", isPage: true }))
        for (let i = 0; i < content.children.length; i++) { const c = content.children[i]; if (c.objectName) collect(c, c.objectName, out) }
        for (const s of sysconf.settings) {
            if (hiddenKeys.indexOf(s.key) >= 0) continue
            const p = pages.find(p => p.name === s.group || (p.groups || []).indexOf(s.group) >= 0)
            out.push({ page: p ? p.name : "Leistung", title: s.label, sub: qsTr(s.group), words: s.key || "" })
        }
        // Doppelte (gleiche Seite und Titel) zusammenfassen
        const seen = {}, idx = []
        for (const e of out) {
            const k = e.page + "\u0000" + e.title
            if (seen[k]) { if (!seen[k].sub) seen[k].sub = e.sub; continue }
            seen[k] = e; idx.push(e)
        }
        for (const w of searchWords) {
            const title = w.title ? qsTr(w.title) : ""
            let t = null
            // zuerst auf der genannten Seite: „Körnung“ gibt es auch beim Browser
            if (title) t = idx.find(e => e.page === w.page && fold(e.title) === fold(title)) || idx.find(e => !e.isPage && fold(e.title) === fold(title)) || idx.find(e => fold(e.title) === fold(title))
            if (!t && title) { t = { page: w.page, title: title, sub: "", words: "" }; idx.push(t) }
            if (!t) t = idx.find(e => e.isPage && e.page === w.page)
            if (t) t.words += " " + w.words
        }
        return idx
    }
    function search(q) {
        const terms = fold(q).split(/\s+/).filter(t => t !== "")
        const hits = []
        for (const e of buildIndex()) {
            const up = parentOf(e.page), where = (up ? qsTr(up.name) + " · " : "") + qsTr(e.page)
            const title = fold(e.title), hay = title + " " + fold(e.sub) + " " + fold(where) + " " + fold(e.words)
            if (!terms.every(t => hay.indexOf(t) >= 0)) continue
            const q0 = terms.join(" ")
            const score = title.startsWith(q0) ? 0 : title.indexOf(q0) >= 0 ? 1 : terms.every(t => title.indexOf(t) >= 0) ? 2 : 3
            hits.push({ page: e.page, where: e.isPage ? (up ? qsTr(up.name) : "") : where, title: e.title, sub: e.sub, isPage: !!e.isPage, score: score })
        }
        hits.sort((a, b) => a.score - b.score || (a.isPage ? -1 : 0) - (b.isPage ? -1 : 0) || a.title.length - b.title.length)
        return hits.slice(0, 40)
    }
    // Zur Einstellung springen: Seite öffnen, Zeile suchen, hinscrollen und kurz aufleuchten lassen
    function openResult(r) {
        if (!r) return
        go(r.page)
        query = ""; searchField.text = ""
        flick.contentY = 0
        if (!r.isPage) jumpTimer.target = r.title, jumpTimer.tries = 0, jumpTimer.restart()
    }
    function findRow(item, title) {
        const ch = item.children || []
        for (let i = 0; i < ch.length; i++) {
            const c = ch[i]
            if (c.visible && typeof c.title === "string" && c.title === title && (c.control !== undefined || c.rows !== undefined)) return c
            const f = findRow(c, title)
            if (f) return f
        }
        return null
    }
    Timer { // Seite und Wiederholer brauchen einen Moment, bis die Zeilen stehen
        id: jumpTimer
        property string target: ""
        property int tries: 0
        interval: 60
        onTriggered: {
            const row = win.findRow(content, target)
            // erst springen, wenn das Layout die Zeile platziert hat (beim Start bis zu ~3 s)
            if (!row || row.width <= 0) { if (ctl.loading || ++tries < 50) restart(); return }
            const pos = row.mapToItem(content, 0, 0)
            flick.contentY = Math.max(0, Math.min(pos.y + content.y - flick.height / 3, flick.contentHeight - flick.height))
            flash.x = pos.x + Theme.spacingXl - 4; flash.y = pos.y + content.y - 2
            flash.width = row.width + 8; flash.height = row.height + 4
            flashAnim.restart()
        }
    }

    Timer { // Aufgeklapptes ins Bild holen, sobald das Layout seine Höhe kennt
        id: revealTimer
        property var target: null
        interval: 60
        onTriggered: {
            if (!target) return
            const bottom = target.mapToItem(content, 0, target.height).y + content.y + Theme.spacingXl
            if (bottom > flick.contentY + flick.height) revealAnim.to = Math.min(bottom, flick.contentHeight) - flick.height, revealAnim.restart()
        }
    }
    NumberAnimation { id: revealAnim; target: flick; property: "contentY"; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }

    // Wer gerade woanders arbeitet, schaut nicht auf Regler: Dann reicht ein Blick alle 15 s (D-237)
    readonly property bool front: Qt.application.state === Qt.ApplicationActive
    onFrontChanged: if (front) ctl.poll()
    Timer { interval: win.front ? 2000 : 15000; running: true; repeat: true; onTriggered: ctl.poll() }

    Item { id: overlayRoot; anchors.fill: parent; z: 10 }
    Shortcut { sequence: "Ctrl+Q"; onActivated: Qt.quit() }
    Shortcut { sequence: "Ctrl+F"; onActivated: { searchField.forceActiveFocus(); searchField.selectAll() } }
    Shortcut { sequence: "Ctrl+Down"; onActivated: win.page = Math.min(win.page + 1, win.pages.length - 1) }
    Shortcut { sequence: "Ctrl+Up"; onActivated: win.page = Math.max(win.page - 1, 0) }

    RowLayout {
        anchors.fill: parent
        spacing: 0

        // Seitenleiste: etwas dunkler als der Fensterkörper, Lichtkante rechts
        Rectangle {
            Layout.fillHeight: true
            Layout.preferredWidth: 224
            color: Qt.rgba(0, 0, 0, 0.14)
            Rectangle { anchors.right: parent.right; width: 1; height: parent.height; color: Theme.colorDivider }
            ColumnLayout {
                anchors.fill: parent; anchors.margins: Theme.spacingMd
                spacing: 2
                Text {
                    text: qsTr("Einstellungen"); color: Theme.colorTextPrimary
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold
                    Layout.leftMargin: Theme.spacingSm; Layout.topMargin: Theme.spacingXs; Layout.bottomMargin: Theme.spacingMd
                }
                NTextField {
                    id: searchField
                    Layout.fillWidth: true; Layout.bottomMargin: Theme.spacingSm
                    leftPadding: 34
                    placeholderText: qsTr("Suchen")
                    Accessible.name: qsTr("Einstellungen durchsuchen")
                    onTextChanged: win.query = text
                    Keys.onEscapePressed: text = ""
                    Keys.onDownPressed: win.sel = Math.min(win.sel + 1, win.results.length - 1)
                    Keys.onUpPressed: win.sel = Math.max(win.sel - 1, 0)
                    Keys.onReturnPressed: win.openResult(win.results[win.sel])
                    Keys.onEnterPressed: win.openResult(win.results[win.sel])
                    NGlyph { x: 11; anchors.verticalCenter: parent.verticalCenter; width: 15; height: 15; name: "search"; color: Theme.colorTextTertiary }
                }
                // Seitenliste scrollt, wenn das Fenster niedriger ist als alle Seiten
                Flickable {
                    id: sideList
                    Layout.fillWidth: true; Layout.fillHeight: true
                    contentHeight: sideCol.implicitHeight + 8
                    clip: true
                    boundsBehavior: Flickable.StopAtBounds
                    // Gewählten Eintrag ins Bild holen, wenn ein Sprung (--page, Suche, Strg+Pfeil) ihn verdeckt lässt
                    function reveal() {
                        const e = sideRep.itemAt(win.page)
                        if (!e || height <= 0) return
                        const top = e.y, bottom = e.y + e.height + 8
                        if (top < contentY) contentY = top
                        else if (bottom > contentY + height) contentY = Math.max(0, bottom - height)
                    }
                    readonly property int shownPage: win.page
                    onShownPageChanged: Qt.callLater(reveal)
                    Column {
                        id: sideCol
                        x: 4; y: 4; width: sideList.width - 8
                        spacing: 2
                Repeater {
                    id: sideRep
                    model: win.pages
                    delegate: Item {
                        id: entry
                        required property var modelData
                        required property int index
                        readonly property int gap: modelData.section === true ? 13 : 0
                        width: sideCol.width; height: 36 + gap
                        Rectangle { // Trennstrich vor einem neuen Abschnitt
                            visible: entry.gap > 0
                            x: 8; y: 5; width: parent.width - 16; height: 1; color: Theme.colorBorder
                        }
                    Rectangle {
                        id: item
                        y: entry.gap
                        readonly property var modelData: entry.modelData
                        readonly property int index: entry.index
                        readonly property bool sel: win.page === index
                        readonly property bool hov: ma.containsMouse
                        width: parent.width
                        height: 36; radius: Theme.radiusMd
                        color: sel ? Theme.colorStateSelected : "transparent"
                        border.width: sel ? 1 : 0; border.color: Theme.colorEdgeLightSoft
                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        // Hover (DESIGN.md, Bewegungsprinzipien): schwebt hoch und leicht nach
                        // rechts, die Füllung wächst von links unten ein – schnell, dann langsam.
                        transform: Translate {
                            x: item.hov ? 3 : 0; y: item.hov ? -2 : 0
                            Behavior on x { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            Behavior on y { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        }
                        // Weicher Schatten unter dem Eintrag (schwebt = Schatten, DESIGN.md): drei
                        // gestaffelte Lagen statt Weichzeichner; beim Hover tiefer und weiter
                        Item {
                            id: shade
                            z: -1; anchors.fill: parent
                            readonly property real depth: item.hov ? 1 : (item.sel ? 0.6 : 0)
                            opacity: depth > 0 ? 1 : 0
                            Behavior on opacity { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            Repeater {
                                model: 3
                                Rectangle {
                                    required property int index
                                    readonly property real grow: (index + 1) * 2 * (0.6 + 0.4 * shade.depth)
                                    x: -grow / 2 - 1; width: parent.width + grow
                                    y: 2 + 3 * shade.depth + index; height: parent.height + grow / 2
                                    radius: Theme.radiusMd + grow / 2
                                    color: Theme.colorBelly
                                    opacity: [0.55, 0.3, 0.15][index] * (0.5 + 0.5 * shade.depth)
                                    Behavior on y { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                                }
                            }
                        }
                        Rectangle { // Füllung, wächst aus der Ecke links unten
                            anchors.fill: parent; radius: parent.radius
                            color: Theme.colorSheen
                            border.width: 1; border.color: Theme.colorEdgeLightSoft
                            transformOrigin: Item.BottomLeft
                            scale: item.hov && !item.sel ? 1 : 0
                            opacity: item.hov && !item.sel ? 0.8 : 0
                            Behavior on scale { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            Behavior on opacity { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        }
                        Rectangle { // Glyph auf kleiner Glasplatte
                            id: chip
                            x: 8; anchors.verticalCenter: parent.verticalCenter
                            width: 24; height: 24; radius: Theme.radiusSm
                            color: item.sel ? Theme.colorAccent : Qt.rgba(1, 1, 1, 0.07)
                            Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            NGlyph { anchors.centerIn: parent; width: 16; height: 16; name: modelData.glyph; color: item.sel ? Theme.colorTextOnAccent : Theme.colorTextSecondary }
                        }
                        Text {
                            anchors.left: chip.right; anchors.leftMargin: 10; anchors.verticalCenter: parent.verticalCenter
                            text: qsTr(modelData.name); color: item.sel ? Theme.colorTextPrimary : Theme.colorTextSecondary
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: item.sel ? Font.DemiBold : Font.Medium
                        }
                        MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; onClicked: win.page = index }
                    }
                    }
                }
                    }
                }
            }
        }

        // Suchergebnisse statt der Seite, solange gesucht wird
        SearchResults {
            visible: win.query.trim() !== ""
            Layout.fillWidth: true; Layout.fillHeight: true
            query: win.query
            results: win.results
            selected: win.sel
            onChosen: (i) => win.openResult(win.results[i])
        }

        // Inhalt
        Flickable { id: flick
            visible: win.query.trim() === ""
            Layout.fillWidth: true; Layout.fillHeight: true
            contentHeight: content.y + content.implicitHeight + Theme.spacingXl
            clip: true
            Rectangle { // Aufleuchten der gefundenen Zeile
                id: flash
                z: 5; radius: Theme.radiusMd; opacity: 0
                color: Theme.colorAccentSubtle
                border.width: 1; border.color: Theme.colorAccent
                SequentialAnimation {
                    id: flashAnim
                    NumberAnimation { target: flash; property: "opacity"; to: 1; duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
                    PauseAnimation { duration: Theme.durationSlow * 3 }
                    NumberAnimation { target: flash; property: "opacity"; to: 0; duration: Theme.durationSlow * 2; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
                }
            }
            ColumnLayout { // Titel und Reiter: bleiben beim Wechsel des Reiters stehen
                id: head
                x: Theme.spacingXl; y: Theme.spacingXl
                width: parent.width - 2 * Theme.spacingXl
                spacing: Theme.spacingLg
                property int shownPage: win.page
                onShownPageChanged: headIn.restart()
                NumberAnimation { id: headIn; target: head; property: "opacity"; from: 0; to: 1; duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
                Text {
                    text: qsTr(win.pages[win.page].name); color: Theme.colorTextPrimary
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeHeadline; font.weight: Font.DemiBold
                }
                PageTabs {
                    visible: names.length > 0
                    names: win.pages[win.page].tabs || []
                    current: win.here
                    onPicked: (name) => win.go(name)
                    Layout.fillWidth: true
                }
            }
            ColumnLayout {
                id: content
                x: Theme.spacingXl; y: head.y + head.implicitHeight + Theme.spacingLg
                // Seitenwechsel: neue Seite gleitet 10 px hoch und blendet ein (ease-out)
                property string shownPage: win.here
                onShownPageChanged: { flick.contentY = 0; pageIn.restart() }
                transform: Translate { id: pageShift }
                ParallelAnimation {
                    id: pageIn
                    NumberAnimation { target: content; property: "opacity"; from: 0; to: 1; duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
                    NumberAnimation { target: pageShift; property: "y"; from: 10; to: 0; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
                }
                width: parent.width - 2 * Theme.spacingXl
                spacing: Theme.spacingLg

                Text { // Backend fehlt komplett
                    visible: !ctl.available && !ctl.loading
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: qsTr("nocta-ctl ist nicht erreichbar – ohne das Backend kann hier nichts angezeigt werden.")
                    color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                }

                // Netzwerk: Kabel, WLAN-Netze mit Passwort (Network.qml)
                Network {
                    objectName: "Netzwerk" // Seite für die Suche (D-097)
                    visible: win.here === "Netzwerk"
                    active: win.here === "Netzwerk" && win.visible
                    onReveal: (item) => { revealTimer.target = item; revealTimer.restart() }
                    Layout.fillWidth: true
                }

                // Bluetooth: an/aus, suchen, koppeln, verbinden (Bluetooth.qml)
                Bluetooth {
                    objectName: "Bluetooth" // Seite für die Suche (D-097)
                    visible: win.here === "Bluetooth"
                    active: visible && win.visible
                    Layout.fillWidth: true
                }

                // Ton: Geräte, Gesamtlautstärke bis 150 %, Mixer pro App, Mikrofon (Audio.qml)
                Audio {
                    objectName: "Ton" // Seite für die Suche (D-097)
                    visible: win.here === "Ton"
                    active: win.here === "Ton" && win.visible
                    Layout.fillWidth: true
                }

                // Systemklänge (D-062): Ton und Lautstärke je Aktion, eigene Dateien (Sounds.qml)
                NGroup {
                    objectName: "Ton" // Seite für die Suche (D-097)
                    visible: win.here === "Ton"
                    NRow {
                        title: qsTr("Systemklänge"); divider: false
                        subtitle: qsTr("Töne beim Herunterfahren, für Fenster, Mitteilungen und Fehler, auch eigene Dateien")
                        TextButton { text: qsTr("Klänge einstellen"); onClicked: win.go("Systemklänge") }
                    }
                }
                Sounds {
                    objectName: "Systemklänge" // Seite für die Suche (D-097)
                    visible: win.here === "Systemklänge"
                    active: visible && win.visible
                    overlay: overlayRoot
                    Layout.fillWidth: true
                }

                // Leiste: Bausteine anordnen
                PanelPage {
                    objectName: "Leiste" // Seite für die Suche (D-097)
                    visible: win.here === "Leiste"
                    active: visible && win.visible
                    Layout.fillWidth: true
                }

                // Dock: Größe, Lage, Verstecken, Inhalt, je Bildschirm (DockPage.qml)
                DockPage {
                    objectName: "Dock" // Seite für die Suche (D-097)
                    visible: win.here === "Dock"
                    active: visible && win.visible
                    Layout.fillWidth: true
                }

                // Insel, Desktop-Widgets, Wetter und Kalender
                WidgetsPage {
                    objectName: "Widgets" // Seite für die Suche (D-097)
                    visible: win.here === "Widgets"
                    active: visible && win.visible
                    Layout.fillWidth: true
                }

                // Hintergrundbild, auch je Bildschirm (WallpaperPage.qml)
                WallpaperPage {
                    objectName: "Hintergrund" // Seite für die Suche (D-097)
                    visible: win.here === "Hintergrund"
                    active: visible && win.visible
                    overlay: overlayRoot
                    Layout.fillWidth: true
                }

                // Animationen: Tempo, Bewegung reduzieren, einzelne aus (AnimationsPage.qml)
                AnimationsPage {
                    objectName: "Animationen" // Seite für die Suche (D-097)
                    visible: win.here === "Animationen"
                    Layout.fillWidth: true
                }

                // Tastenkürzel: eigene und umbelegte (Shortcuts.qml)
                Shortcuts {
                    objectName: "Tastenkürzel" // Seite für die Suche (D-097)
                    visible: win.here === "Tastenkürzel"
                    active: visible && win.visible
                    Layout.fillWidth: true
                }

                // Umbra: Glas-Tabs, Farbstich, Körnung (BrowserPage.qml, D-145)
                BrowserPage {
                    objectName: "Browser" // Seite für die Suche (D-097)
                    visible: win.here === "Browser"
                    active: visible && win.visible
                    look: win.st.look || null
                    Layout.fillWidth: true
                }

                // Nocta-Terminal: Tasten, Schrift, Aliase (TerminalPage.qml, D-197)
                TerminalPage {
                    objectName: "Terminal" // Seite für die Suche (D-097)
                    visible: win.here === "Terminal"
                    active: visible && win.visible
                    Layout.fillWidth: true
                }

                // Apps: Standard-Apps und Autostart (AppsPage.qml)
                AppsPage {
                    objectName: "Apps" // Seite für die Suche (D-097)
                    visible: win.here === "Apps"
                    active: visible && win.visible
                    Layout.fillWidth: true
                }

                // Anzeige: Bildschirme (Anordnung, Auflösung, Hz, Drehung, Identifizieren)
                Displays {
                    objectName: "Anzeige" // Seite für die Suche (D-097)
                    visible: win.here === "Anzeige"
                    active: win.here === "Anzeige" && win.visible
                    Layout.fillWidth: true
                }
                // Farbschema anderer Apps (Desktop-Portal, GSettings color-scheme)
                NGroup {
                    objectName: "Farben & Glas" // Seite für die Suche (D-097)
                    visible: win.here === "Farben & Glas" && !!win.st.color_scheme
                    title: qsTr("Erscheinungsbild")
                    Layout.fillWidth: true
                    NRow {
                        title: qsTr("Andere Apps")
                        subtitle: qsTr("Gilt für Apps, die das System fragen (Claude, Discord, Firefox, GNOME-Apps, Flatpaks). Nocta selbst bleibt dunkel. Ältere GTK-3-Apps übernehmen es erst nach einem Neustart der App.")
                        divider: false
                        NSelect {
                            model: [{ value: "dark", label: qsTr("Dunkel") }, { value: "light", label: qsTr("Hell") }, { value: "default", label: qsTr("Wie die App will") }]
                            current: win.st.color_scheme || "dark"
                            onPicked: (v) => ctl.set("color_scheme", v)
                        }
                    }
                }
                // Körnung des Mattglases (nocta-design::look, ~/.config/nocta/look)
                NGroup {
                    objectName: "Farben & Glas" // Seite für die Suche (D-097)
                    visible: win.here === "Farben & Glas" && !!win.st.look
                    title: qsTr("Glas")
                    Layout.fillWidth: true
                    NRow {
                        title: qsTr("Körnung")
                        subtitle: qsTr("Feines Rauschen auf Fenstern, Dock und Leiste. Ganz ohne bleibt im Hintergrund eine kaum sichtbare Restkörnung, sonst entstehen Farbringe.")
                        divider: false
                        Row {
                            spacing: 12
                            Text { anchors.verticalCenter: parent.verticalCenter; text: qsTr("Glatt"); color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
                            NSlider {
                                id: grainSl
                                anchors.verticalCenter: parent.verticalCenter
                                implicitWidth: 180
                                from: 0; to: 100; stepSize: 5
                                value: win.st.look ? win.st.look.grain : 100
                                onPressedChanged: if (!pressed) ctl.set("grain", Math.round(value).toString())
                                Accessible.name: qsTr("Körnung des Glases")
                            }
                            Text { anchors.verticalCenter: parent.verticalCenter; text: qsTr("Körnig"); color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
                            Text { anchors.verticalCenter: parent.verticalCenter; width: 40; horizontalAlignment: Text.AlignRight; text: Math.round(grainSl.value) + " %"; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                        }
                    }
                }
                NGroup {
                    objectName: "Anzeige" // Seite für die Suche (D-097)
                    visible: win.here === "Anzeige"
                    title: qsTr("Helligkeit")
                    NRow {
                        title: qsTr("Helligkeit"); divider: false
                        subtitle: win.st.brightness === null || win.st.brightness === undefined ? qsTr("Keine regelbare Hintergrundbeleuchtung (z. B. externer Monitor oder VM)") : win.pct(win.st.brightness)
                        NSlider {
                            id: bri
                            enabled: win.st.brightness !== null && win.st.brightness !== undefined
                            from: 0.02; to: 1
                            value: enabled ? win.st.brightness : 0
                            onMoved: briSet.restart()
                            Timer { id: briSet; interval: 60; onTriggered: ctl.set("brightness", bri.value.toFixed(2)) }
                        }
                    }
                }

                // Mitteilungen
                NGroup {
                    objectName: "Mitteilungen" // Seite für die Suche (D-097)
                    visible: win.here === "Mitteilungen"
                    NRow {
                        title: qsTr("Nicht stören"); divider: false
                        subtitle: qsTr("Keine Einblendungen außer kritischen Mitteilungen; der Verlauf läuft weiter.")
                        NSwitch { checked: !!win.st.dnd; onToggled: ctl.set("dnd", checked ? "on" : "off") }
                    }
                }

                // Technische Einstellungen aus nocta-sysconf (D-020), nach Gruppen
                // System: eigenes Konto (Account.qml)
                Account {
                    objectName: "System" // Seite für die Suche (D-097)
                    visible: win.here === "System"
                    active: visible && win.visible
                    Layout.fillWidth: true
                }
                Diagnose {
                    objectName: "System" // Seite für die Suche (D-097)
                    visible: win.here === "System"
                    active: visible && win.visible
                    Layout.fillWidth: true
                }
                ScreenshotFormat {
                    objectName: "System" // Seite für die Suche (D-097)
                    visible: win.here === "System"
                    active: visible && win.visible
                    Layout.fillWidth: true
                }
                SaveFolders {
                    objectName: "System" // Seite für die Suche (D-097)
                    visible: win.here === "System"
                    active: visible && win.visible
                    Layout.fillWidth: true
                }
                Text {
                    visible: !!win.pages[win.page].groups && !sysconf.available
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: qsTr("nocta-sysconf ist nicht erreichbar – Systemeinstellungen können nicht angezeigt werden.")
                    color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                }
                Repeater {
                    model: win.pages[win.page].groups || []
                    delegate: SysGroup { required property string modelData; group: modelData; hidden: win.hiddenKeys; title: modelData === win.pages[win.page].name ? "" : qsTr(modelData); Layout.fillWidth: true }
                }
                Repeater {
                    model: win.here === "Leistung" ? win.extraGroups : []
                    delegate: SysGroup { required property string modelData; group: modelData; hidden: win.hiddenKeys; title: modelData === win.pages[win.page].name ? "" : qsTr(modelData); Layout.fillWidth: true }
                }

                // Drucker (D-052): CUPS findet Netzwerk- und USB-Drucker selbst (treiberlos)
                // Logitech-Mäuse und -Tastaturen über Solaar (Logitech.qml)
                Logitech {
                    objectName: "Eingabe & Geräte" // Seite für die Suche (D-097)
                    visible: win.here === "Eingabe & Geräte"
                    active: visible && win.visible
                    Layout.fillWidth: true
                }

                NGroup {
                    title: qsTr("Drucker")
                    objectName: "Eingabe & Geräte" // Seite für die Suche (D-097)
                    visible: win.here === "Eingabe & Geräte"
                    Layout.fillWidth: true
                    NRow {
                        title: qsTr("Drucker")
                        subtitle: ctl.installed("system-config-printer")
                            ? qsTr("Netzwerk- und USB-Drucker werden meist automatisch erkannt. Hier lassen sie sich hinzufügen und verwalten.")
                            : qsTr("Druckerverwaltung (system-config-printer) ist nicht installiert.")
                        divider: false
                        Rectangle {
                            implicitWidth: pt.implicitWidth + 2 * Theme.spacingLg; implicitHeight: 30; radius: Theme.radiusMd
                            enabled: ctl.installed("system-config-printer")
                            opacity: enabled ? 1 : 0.45
                            color: pm.pressed ? Theme.colorStatePressed : pm.containsMouse ? Qt.rgba(1, 1, 1, 0.12) : Qt.rgba(1, 1, 1, 0.07)
                            border.width: 1; border.color: Theme.colorEdgeLightSoft
                            Text { id: pt; anchors.centerIn: parent; text: qsTr("Drucker verwalten"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                            MouseArea { id: pm; anchors.fill: parent; hoverEnabled: true; enabled: parent.enabled; cursorShape: Qt.PointingHandCursor; onClicked: ctl.launch("system-config-printer") }
                        }
                    }
                }

                // Ein Scrolltempo für alles (Compositor, scroll.rs)
                NGroup {
                    title: qsTr("Scrollen")
                    objectName: "Eingabe & Geräte" // Seite für die Suche (D-097)
                    visible: win.here === "Eingabe & Geräte" && !!win.st.touchpad
                    Layout.fillWidth: true
                    NRow {
                        title: qsTr("Scrollgeschwindigkeit"); divider: false
                        subtitle: qsTr("Für Touchpad und Mausrad, in allen Apps.")
                        ScrollSpeed {
                            speed: win.st.touchpad && win.st.touchpad.speed ? win.st.touchpad.speed : 1
                            name: qsTr("Scrollgeschwindigkeit")
                            onPicked: (v) => ctl.set("scroll_speed", v.toString())
                        }
                    }
                }

                // Touchpad: Scrollrichtung, Abbildung, Testfeld (Touchpad.qml); nur wenn eins da ist
                Touchpad {
                    objectName: "Eingabe & Geräte" // Seite für die Suche (D-097)
                    visible: win.here === "Eingabe & Geräte" && !!win.st.touchpad && win.st.touchpad.present === true
                    active: visible && win.visible
                    inverted: !!win.st.touchpad && win.st.touchpad.natural_scroll === true
                    onPicked: (on) => ctl.set("touchpad_natural_scroll", on ? "on" : "off")
                    gestures: !!win.st.touchpad && win.st.touchpad.gestures === true
                    tap: !win.st.touchpad || win.st.touchpad.tap !== false
                    onTapPicked: (on) => ctl.set("touchpad_tap", on ? "on" : "off")
                    onGesturesPicked: (on) => ctl.set("touchpad_gestures", on ? "on" : "off")
                    Layout.fillWidth: true
                }

                // Wegweiser: Der Zeiger liegt unter „Aussehen“ (ohne objectName, sonst doppelt in der Suche)
                NGroup {
                    visible: win.here === "Eingabe & Geräte"
                    title: qsTr("Mauszeiger")
                    Layout.fillWidth: true
                    NRow {
                        title: qsTr("Mauszeiger"); divider: false
                        subtitle: qsTr("Stil, Farbe, einzelne Zeiger und Zeiger finden stehen unter „Aussehen“.")
                        TextButton { text: qsTr("Mauszeiger einstellen"); onClicked: win.go("Mauszeiger") }
                    }
                }
                // Zeiger finden (Compositor, pointer_fx)
                NGroup {
                    objectName: "Mauszeiger" // Seite für die Suche (D-097)
                    visible: win.here === "Mauszeiger"
                    Layout.fillWidth: true
                    NRow {
                        title: qsTr("Zum Finden schütteln")
                        subtitle: !win.st.pointer_fx ? qsTr("Nur in einer Nocta-Sitzung verfügbar") : qsTr("Schnelles Hin- und Herbewegen macht den Zeiger kurz groß.")
                        NSwitch { enabled: !!win.st.pointer_fx; checked: !!win.st.pointer_fx && win.st.pointer_fx.shake; onToggled: ctl.set("shake_to_find", checked ? "on" : "off") }
                    }
                    NRow {
                        visible: !!win.st.pointer_fx && win.st.pointer_fx.shake
                        title: qsTr("Empfindlichkeit")
                        subtitle: qsTr("Groß ab dem ") + Math.round(wiggleSl.value) + qsTr(". Hin und Her. Weniger macht es empfindlicher.")
                        Row {
                            spacing: 12
                            Text { anchors.verticalCenter: parent.verticalCenter; text: qsTr("Empfindlich"); color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
                            NSlider {
                                id: wiggleSl
                                anchors.verticalCenter: parent.verticalCenter
                                implicitWidth: 160
                                from: 2; to: 6; stepSize: 1
                                value: win.st.pointer_fx && win.st.pointer_fx.shake_wiggles ? win.st.pointer_fx.shake_wiggles : 3
                                onPressedChanged: if (!pressed) ctl.set("shake_wiggles", Math.round(value).toString())
                                Accessible.name: qsTr("Wackler bis zum großen Zeiger")
                            }
                            Text { anchors.verticalCenter: parent.verticalCenter; text: qsTr("Träge"); color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
                        }
                    }
                    NRow {
                        title: qsTr("Zeiger-Stil")
                        subtitle: !win.st.pointer_fx ? qsTr("Nur in einer Nocta-Sitzung verfügbar") : qsTr("Nocta zeichnet den Zeiger sofort neu; Apps mit eigenen Zeigerbildern übernehmen ein anderes Theme nach der nächsten Anmeldung.")
                        NSelect {
                            enabled: !!win.st.pointer_fx
                            model: {
                                const out = [{ value: "nocta-zeiger", label: "Nocta" }];
                                for (const t of (win.st.pointer_fx && win.st.pointer_fx.themes) || [])
                                    if (t !== "nocta-zeiger") out.push({ value: t, label: t });
                                return out;
                            }
                            current: win.st.pointer_fx ? win.st.pointer_fx.theme : "nocta-zeiger"
                            onPicked: (v) => ctl.set("cursor_theme", v)
                        }
                    }
                    // Jeder Zeiger einzeln, auch aus einem Windows-Zeigerpaket (D-230)
                    PointerRoles {
                        fx: win.st.pointer_fx || null
                        overlay: overlayRoot
                    }
                    // Farbe der Nocta-Zeiger (cursor.rs Style; auch Wackel-Zeiger und XCursor-Theme)
                    NRow {
                        id: colorRow
                        visible: !!win.st.pointer_fx && win.st.pointer_fx.theme === "nocta-zeiger"
                        readonly property string cur: win.st.pointer_fx && win.st.pointer_fx.color ? win.st.pointer_fx.color : "nocta"
                        title: qsTr("Zeigerfarbe")
                        subtitle: qsTr("Gilt sofort für den Zeiger und den Wackel-Zeiger; Apps mit eigenen Zeigerbildern übernehmen sie beim nächsten Start.")
                        Row {
                            spacing: 10
                            Repeater {
                                model: [{ v: "nocta", n: "Nocta", a: "#f2f4f5", b: "#b9c3c8", ring: "#14181b" },
                                        { v: "white", n: qsTr("Weiß"), a: "#ffffff", b: "#ececee", ring: "#121214" },
                                        { v: "black", n: qsTr("Schwarz"), a: "#222226", b: "#060608", ring: "#fafafa" },
                                        { v: "contrast", n: qsTr("Hoher Kontrast"), a: "#000000", b: "#000000", ring: "#ffffff" }]
                                delegate: Swatch {
                                    required property var modelData
                                    fillTop: modelData.a; fillBottom: modelData.b; ring: modelData.ring
                                    thick: modelData.v === "contrast"
                                    selected: colorRow.cur === modelData.v
                                    label: modelData.n
                                    onPicked: ctl.set("cursor_color", modelData.v)
                                }
                            }
                        }
                    }
                    NRow {
                        visible: colorRow.visible
                        title: qsTr("Eigene Farbe")
                        subtitle: colorRow.cur.charAt(0) === "#" ? qsTr("Gewählt: ") + colorRow.cur : qsTr("Eine Farbe antippen oder als #RRGGBB eingeben.")
                        Row {
                            spacing: 10
                            Repeater {
                                model: ["#ff5a5f", "#ffb020", "#ffe14d", "#3ddc97", "#2ec4b6", "#4aa8ff", "#a77bff", "#ff6fb5"]
                                delegate: Swatch {
                                    required property string modelData
                                    fillTop: modelData; fillBottom: Qt.darker(modelData, 1.2)
                                    ring: (0.2126 * Qt.color(modelData).r + 0.7152 * Qt.color(modelData).g + 0.0722 * Qt.color(modelData).b) > 0.59 ? "#121214" : "#fafafa"
                                    selected: colorRow.cur === modelData
                                    label: modelData
                                    onPicked: ctl.set("cursor_color", modelData)
                                }
                            }
                            NTextField {
                                anchors.verticalCenter: parent.verticalCenter
                                implicitWidth: 96
                                placeholderText: "#RRGGBB"
                                committedText: colorRow.cur.charAt(0) === "#" ? colorRow.cur : ""
                                validator: RegularExpressionValidator { regularExpression: /#?[0-9a-fA-F]{0,6}/ }
                                onCommitted: (t) => {
                                    const hex = (t.charAt(0) === "#" ? t : "#" + t).toLowerCase();
                                    if (/^#[0-9a-f]{6}$/.test(hex)) ctl.set("cursor_color", hex);
                                }
                                Accessible.name: qsTr("Eigene Zeigerfarbe als Hex-Wert")
                            }
                        }
                    }
                    NRow {
                        title: qsTr("Strg zeigt den Zeiger"); divider: false
                        subtitle: !win.st.pointer_fx ? qsTr("Nur in einer Nocta-Sitzung verfügbar") : qsTr("Kurz Strg tippen: ein Tropfen fällt an der Zeigerstelle, Wellen laufen nach außen.")
                        NSwitch { enabled: !!win.st.pointer_fx; checked: !!win.st.pointer_fx && win.st.pointer_fx.ripple; onToggled: ctl.set("ctrl_ripple", checked ? "on" : "off") }
                    }
                }

                // Touch, Drehen, Bildschirmtastatur (Compositor, tablet.rs); nur mit Touchscreen
                NGroup {
                    title: qsTr("Touch und Stift")
                    objectName: "Eingabe & Geräte" // Seite für die Suche (D-097)
                    visible: win.here === "Eingabe & Geräte" && !!win.st.touch && win.st.touch.present === true
                    Layout.fillWidth: true
                    NRow {
                        title: qsTr("Berührungen anzeigen")
                        subtitle: qsTr("Ein Kreis zeigt, wo dein Finger den Bildschirm trifft.")
                        NSwitch { checked: !!win.st.touch && win.st.touch.dots === true; onToggled: ctl.set("touch_dots", checked ? "on" : "off") }
                    }
                    NRow {
                        title: qsTr("Bildschirm automatisch drehen")
                        subtitle: qsTr("Umgeklappt dreht sich das Bild mit dem Gerät. Aufgeklappt gilt wieder die Drehung aus „Anzeige“.")
                        NSwitch { checked: !!win.st.touch && win.st.touch.rotate === true; onToggled: ctl.set("auto_rotate", checked ? "on" : "off") }
                    }
                    NRow {
                        title: qsTr("Bildschirmtastatur"); divider: false
                        subtitle: qsTr("Erscheint beim Antippen eines Textfelds. In Apps, die das nicht melden, öffnet sie ein Knopf am Bildschirmrand. Er lässt sich an eine andere Stelle ziehen. Das Schloss daneben hält sie zu, bis du es gedrückt hältst. Die Größe änderst du am Griff und an den Ecken oben an der Tastatur, doppelt antippen stellt sie zurück.")
                        NSelect {
                            model: [
                                { value: "auto", label: qsTr("Nur umgeklappt") },
                                { value: "always", label: qsTr("Immer bei Touch") },
                                { value: "off", label: qsTr("Aus") }
                            ]
                            current: win.st.touch ? win.st.touch.osk : "auto"
                            onPicked: (v) => ctl.set("osk", v)
                        }
                    }
                }

                // Updates (nocta-update-check in der Sitzung, Einstellung pro Benutzer)
                NGroup {
                    title: qsTr("Updates")
                    objectName: "System" // Seite für die Suche (D-097)
                    visible: win.here === "System"
                    Layout.fillWidth: true
                    NRow {
                        title: qsTr("Automatisch nach Updates suchen"); divider: false
                        subtitle: qsTr("Meldet verfügbare Updates als Mitteilung. Installiert wird nur im Store.")
                        NSwitch { checked: win.st.update_check !== false; onToggled: ctl.set("update_check", checked ? "on" : "off") }
                    }
                }

                // Boot-Manager (D-110): Standard-System, Countdown, einmaliger Start (Boot.qml)
                Boot {
                    objectName: "Boot-Manager" // Seite für die Suche (D-097)
                    visible: win.here === "Boot-Manager"
                    Layout.fillWidth: true
                }
                Restore {
                    objectName: "Wiederherstellung" // Seite für die Suche (D-097)
                    visible: win.here === "Wiederherstellung"
                    Layout.fillWidth: true
                }

                // Energie: Leerlauf (Compositor, D-042)
                NGroup {
                    id: idleGroup
                    title: qsTr("Bildschirm und Sperre")
                    objectName: "Energie" // Seite für die Suche (D-097)
                    visible: win.here === "Energie"
                    property var cfg: ({})
                    onVisibleChanged: if (visible) cfg = ctl.run(["idle"])
                    readonly property var choices: [
                        { value: "60", label: qsTr("1 Minute") }, { value: "120", label: qsTr("2 Minuten") }, { value: "300", label: qsTr("5 Minuten") },
                        { value: "600", label: qsTr("10 Minuten") }, { value: "900", label: qsTr("15 Minuten") }, { value: "1800", label: qsTr("30 Minuten") },
                        { value: "3600", label: qsTr("1 Stunde") }, { value: "0", label: qsTr("Nie") }
                    ]
                    function set(key, v) {
                        const r = ctl.run(["idle", key + "=" + v])
                        if (r.ok) cfg = r
                    }
                    readonly property bool laptop: !!win.st.battery
                    NRow {
                        visible: idleGroup.laptop
                        title: qsTr("Bildschirm ausschalten (Akku)")
                        subtitle: qsTr("Ohne Eingabe im Akkubetrieb")
                        NSelect {
                            enabled: !!idleGroup.cfg.ok
                            model: idleGroup.choices
                            current: idleGroup.cfg.ok ? String(idleGroup.cfg.battery_screen_off) : ""
                            onPicked: (v) => idleGroup.set("battery_screen_off", v)
                        }
                    }
                    NRow {
                        visible: idleGroup.laptop
                        title: qsTr("Bereitschaft (Akku)")
                        subtitle: qsTr("Ohne Eingabe im Akkubetrieb. Bei Ton oder Video bleibt der Rechner wach.")
                        NSelect {
                            enabled: !!idleGroup.cfg.ok
                            model: idleGroup.choices
                            current: idleGroup.cfg.ok ? String(idleGroup.cfg.battery_suspend) : ""
                            onPicked: (v) => idleGroup.set("battery_suspend", v)
                        }
                    }
                    NRow {
                        title: idleGroup.laptop ? qsTr("Bildschirm ausschalten (Netzteil)") : qsTr("Bildschirm ausschalten")
                        subtitle: idleGroup.cfg.ok ? qsTr("nach dieser Zeit ohne Eingabe") : qsTr("Nur innerhalb der Nocta-Sitzung einstellbar")
                        NSelect {
                            enabled: !!idleGroup.cfg.ok
                            model: idleGroup.choices
                            current: idleGroup.cfg.ok ? String(idleGroup.cfg.screen_off) : ""
                            onPicked: (v) => idleGroup.set("screen_off", v)
                        }
                    }
                    NRow {
                        title: idleGroup.laptop ? qsTr("Bereitschaft (Netzteil)") : qsTr("Bereitschaft")
                        subtitle: qsTr("Legt den Rechner nach dieser Zeit ohne Eingabe schlafen, außer bei Ton oder Video")
                        NSelect {
                            enabled: !!idleGroup.cfg.ok
                            model: idleGroup.choices
                            current: idleGroup.cfg.ok ? String(idleGroup.cfg.suspend) : ""
                            onPicked: (v) => idleGroup.set("suspend", v)
                        }
                    }
                    NRow {
                        title: qsTr("Automatisch sperren")
                        subtitle: qsTr("Sperrt die Sitzung nach dieser Zeit ohne Eingabe")
                        divider: false
                        NSelect {
                            enabled: !!idleGroup.cfg.ok
                            model: idleGroup.choices
                            current: idleGroup.cfg.ok ? String(idleGroup.cfg.lock) : ""
                            onPicked: (v) => idleGroup.set("lock", v)
                        }
                    }
                }
                NGroup {
                    id: powerGroup
                    title: qsTr("Strom sparen")
                    objectName: "Energie" // Seite für die Suche (D-097)
                    visible: win.here === "Energie" && !!cfg.profile
                    property var cfg: ({})
                    readonly property bool shown: win.here === "Energie"
                    onShownChanged: if (shown) cfg = ctl.run(["power"])
                    function set(key, v) { cfg = ctl.run(["power", key + "=" + v]) }
                    NRow {
                        title: qsTr("Energiemodus")
                        subtitle: qsTr("„Ausgeglichen“ taktet im Akkubetrieb von selbst sparsamer")
                        divider: !!win.st.battery
                        NSelect {
                            model: [
                                { value: "power-saver", label: qsTr("Sparsam") }, { value: "balanced", label: qsTr("Ausgeglichen") },
                                { value: "performance", label: qsTr("Leistung") }
                            ].filter((m) => (powerGroup.cfg.profiles || []).indexOf(m.value) >= 0)
                            current: powerGroup.cfg.profile || ""
                            onPicked: (v) => powerGroup.set("profile", v)
                        }
                    }
                    NRow {
                        visible: !!win.st.battery
                        title: qsTr("Automatisch „Sparsam“")
                        subtitle: qsTr("Hält länger, der Prozessor ist dafür langsamer. Endet am Netzteil.")
                        divider: false
                        NSelect {
                            model: [
                                { value: "0", label: qsTr("Nie") }, { value: "20", label: qsTr("Unter 20 %") },
                                { value: "50", label: qsTr("Unter 50 %") }, { value: "100", label: qsTr("Immer im Akkubetrieb") }
                            ]
                            current: String(powerGroup.cfg.saver_below)
                            onPicked: (v) => powerGroup.set("saver_below", v)
                        }
                    }
                }
                NGroup {
                    title: qsTr("Akku")
                    objectName: "Energie" // Seite für die Suche (D-097)
                    visible: win.here === "Energie"
                    NRow {
                        title: qsTr("Akku"); divider: !!win.st.battery
                        subtitle: !win.st.battery ? qsTr("Kein Akku gefunden") : parts(win.st.battery).join(" · ")
                        function parts(b) {
                            const p = [b.charging ? qsTr("Wird geladen") : qsTr("Entlädt")]
                            if (b.watts) p.push(Number(b.watts).toLocaleString(Qt.locale(), "f", 1) + " W")
                            if (b.minutes) p.push(qsTr("noch etwa %1 h %2 min").arg(Math.floor(b.minutes / 60)).arg(b.minutes % 60))
                            if (b.health) p.push(qsTr("fasst noch %1 % vom Neuzustand").arg(b.health))
                            return p
                        }
                        Text {
                            visible: !!win.st.battery
                            text: win.st.battery ? win.st.battery.percent + " %" : ""
                            // Grenzen wie in der Leiste (D-253)
                            color: !win.st.battery || win.st.battery.charging || win.st.battery.percent > 25 ? Theme.colorTextPrimary
                                 : win.st.battery.percent > 10 ? Theme.colorWarning : Theme.colorDanger
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg; font.weight: Font.DemiBold
                        }
                    }
                    NRow {
                        visible: !!win.st.battery
                        title: qsTr("Warnung bei 25 %")
                        subtitle: qsTr("Meldung, sobald der Akku gelb wird")
                        NSwitch { checked: !!powerGroup.cfg.warn_low; onToggled: powerGroup.set("warn_low", checked ? "1" : "0") }
                    }
                    NRow {
                        visible: !!win.st.battery
                        title: qsTr("Warnung bei 10 %")
                        subtitle: qsTr("Meldung, sobald der Akku rot wird, auch bei „Nicht stören“")
                        divider: false
                        NSwitch { checked: !!powerGroup.cfg.warn_critical; onToggled: powerGroup.set("warn_critical", checked ? "1" : "0") }
                    }
                }

                // Über dieses System
                ColumnLayout {
                    objectName: "Über dieses System" // Seite für die Suche (D-097)
                    visible: win.page === win.aboutPage
                    Layout.fillWidth: true
                    spacing: Theme.spacingLg
                    Rectangle { // Kopfkarte mit großem Namen
                        Layout.fillWidth: true; height: 92; radius: Theme.radiusLg
                        gradient: Gradient {
                            orientation: Gradient.Horizontal
                            GradientStop { position: 0; color: Qt.rgba(0.16, 0.62, 0.56, 0.35) }
                            GradientStop { position: 1; color: Qt.rgba(0.77, 0.39, 0.30, 0.22) }
                        }
                        border.width: 1; border.color: Theme.colorEdgeLight
                        Column {
                            anchors.verticalCenter: parent.verticalCenter; x: Theme.spacingXl; spacing: 4
                            Text { text: "Nocta"; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeDisplay; font.weight: Font.DemiBold }
                            Text { text: win.sys.os || qsTr("Unbekanntes System"); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                        }
                    }
                    NGroup {
                        title: qsTr("Gerät")
                        NRow { title: qsTr("Gerätename"); Text { text: win.sys.host || "–"; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody } }
                        NRow { title: qsTr("Prozessor"); subtitle: (win.sys.cores || 0) + qsTr(" Threads"); Text { text: win.sys.cpu || "–"; color: Theme.colorTextSecondary; elide: Text.ElideRight; width: Math.min(implicitWidth, 320); font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody } }
                        NRow { title: qsTr("Arbeitsspeicher"); Text { text: win.gb(win.sys.memory_bytes); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody } }
                        NRow {
                            title: qsTr("Speicherplatz"); divider: false
                            subtitle: win.gb(win.sys.disk_free_bytes) + qsTr(" frei von ") + win.gb(win.sys.disk_total_bytes)
                            Rectangle { // Belegungsbalken
                                width: 180; height: 6; radius: 3; color: Theme.colorSurfaceSunken
                                Rectangle { height: 6; radius: 3; color: Theme.colorAccent; width: win.sys.disk_total_bytes ? parent.width * (1 - win.sys.disk_free_bytes / win.sys.disk_total_bytes) : 0 }
                            }
                        }
                    }
                    NGroup {
                        title: qsTr("Software")
                        NRow { title: qsTr("Kernel"); divider: false; Text { text: win.sys.kernel || "–"; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody } }
                    }
                }
            }
        }
    }
}

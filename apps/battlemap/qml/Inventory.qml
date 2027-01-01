// Links: alle Tokens in Ordnern, darüber die Gruppen
import QtQuick
import Nocta.Battlemap
import Nocta.Design
Item {
    id: inv
    property string groupEdit          // Gruppe, deren Mitglieder gerade gewählt werden
    readonly property var groupNow: { for (let i = 0; i < board.groups.count; ++i) { const g = board.groups.at(i); if (g.id === groupEdit) return g } return null }
    readonly property var tones: ["#ff4a3a", "#a347ff", "#4fd8ff", "#7ddc5a", "#ffb84a", "#ff6fd0", "#5b7bff", "#ffffff"]
    property int rev: 0                // Gruppen geändert
    Connections { target: board; function onChanged() { inv.rev++; Qt.callLater(inv.outline) } }
    function rows() { const l = []; rev; for (let i = 0; i < board.groups.count; ++i) l.push(board.groups.at(i)); return l }
    function newGroup() {
        const names = [qsTr("Rot"), qsTr("Lila"), qsTr("Blau"), qsTr("Grün"), qsTr("Orange"), qsTr("Pink"), qsTr("Indigo"), qsTr("Weiß")], i = board.groups.count % 8
        groupEdit = board.addGroup(names[i], tones[i]); board.inv = []
    }

    Column {
        id: top; width: parent.width; spacing: 8
        Row { width: parent.width; height: 30
            Txt { width: parent.width - 90; height: 30; text: qsTr("Inventar"); font { pixelSize: 15; weight: Font.DemiBold } }
            IconBtn { name: "plus"; size: 30; tip: qsTr("Tokens hinzufügen (PNG, JPG, GIF, WebP)"); onHit: win.chooseTokens(inv.folderNow()) }
            IconBtn { name: "folder"; size: 30; tip: qsTr("Neuer Ordner"); onHit: win.ask({ title: qsTr("Neuer Ordner"), input: "", placeholder: qsTr("z. B. Party"), yes: qsTr("Anlegen"), f: n => { const id = board.addFolder(n || qsTr("Ordner")); if (/^(party|helden|spieler|players)$/i.test(n)) board.setFolder(id, "flag", "party"); if (board.inv.length) board.toFolder(board.inv, id) } }) }
            IconBtn { name: "dots"; size: 30; tip: qsTr("Mehr"); onHit: win.menu(mapToItem(null, 0, 32), [{ n: qsTr("GIMP-Datei einlesen …"), g: "layers", f: () => win.chooseXcf() }, { n: qsTr("Alle Tokens auswählen"), g: "check", f: () => { const l = []; for (let i = 0; i < board.inventory.count; ++i) { const r = board.inventory.at(i); if (r.kind === "token") l.push(r.id) } board.inv = l } }]) } }
        Field { id: find; width: parent.width; placeholder: qsTr("Token suchen"); input.onTextChanged: Qt.callLater(inv.outline) }
        Flow { width: parent.width; spacing: 6
            Repeater { model: board.groups
                Rectangle { id: g
                    required property var row
                    width: gn.x + gn.width + 30; height: 28; radius: 14; color: inv.groupEdit === row.id ? Qt.alpha(row.color, 0.35) : gm.containsMouse ? "#22ffffff" : "#14ffffff"; border { width: 1.5; color: row.color }
                    Rectangle { x: 9; anchors.verticalCenter: parent.verticalCenter; width: 9; height: 9; radius: 5; color: g.row.color }
                    Txt { id: gn; x: 24; height: parent.height; text: g.row.name + "  " + g.row.n; font.pixelSize: 12; width: Math.min(120, implicitWidth); elide: Text.ElideRight }
                    MouseArea { id: gm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; acceptedButtons: Qt.LeftButton | Qt.RightButton
                        onClicked: e => { win.calm(); if (e.button === Qt.RightButton) inv.groupMenu(g.row, mapToItem(null, e.x, e.y)); else board.groupToMap(g.row.id, win.stage.middle.x, win.stage.middle.y) } }
                    Tip { on: gm.containsMouse; text: qsTr("Klick: diese Tokens auf die Map. Rechtsklick: bearbeiten") }
                    IconBtn { anchors { right: parent.right; rightMargin: 3; verticalCenter: parent.verticalCenter } size: 22; name: "dots"; tip: qsTr("Gruppe bearbeiten"); onHit: inv.groupMenu(g.row, mapToItem(null, 0, 24)) } } }
            Btn { small: true; glyph: "plus"; text: qsTr("Gruppe"); tip: qsTr("Tokens aus beliebigen Ordnern zusammenfassen"); onHit: inv.newGroup() } }
        Rectangle { visible: !!inv.groupNow; width: parent.width; height: 58; radius: Theme.radiusMd; color: inv.groupNow ? Qt.alpha(inv.groupNow.color, 0.2) : "transparent"
            Txt { x: 10; y: 6; width: parent.width - 20; height: 18; font { pixelSize: 12; weight: Font.DemiBold } elide: Text.ElideRight; text: qsTr("Tippe an, wer zu „%1“ gehört").arg(inv.groupNow ? inv.groupNow.name : "") }
            Btn { x: 10; y: 27; small: true; kind: "primary"; text: qsTr("Fertig"); onHit: inv.groupEdit = "" }
            Txt { x: 92; y: 27; height: 26; font.pixelSize: 12; color: Theme.colorTextSecondary; text: inv.groupNow ? inv.groupNow.n + qsTr(" gewählt") : "" } } }

    function groupMenu(g, at) {
        win.menu(at, [{ n: qsTr("Auf die Map"), g: "tomap", f: () => board.groupToMap(g.id, win.stage.middle.x, win.stage.middle.y) }, { n: qsTr("Tokens wählen"), g: "check", f: () => { board.inv = []; inv.groupEdit = g.id } }, { n: qsTr("Auf der Map verstecken"), g: "noeye", f: () => board.hideTokens(g.members, true) }, { n: qsTr("Auf der Map zeigen"), g: "eye", f: () => board.hideTokens(g.members, false) }, { n: qsTr("Von der Map nehmen"), g: "x", f: () => board.offMap(g.members) }, { sep: true },
            { n: qsTr("Umbenennen …"), g: "select", f: () => win.ask({ title: qsTr("Gruppe umbenennen"), input: g.name, yes: qsTr("Umbenennen"), f: n => board.setGroup(g.id, "name", n) }) },
            ...inv.tones.map((c, i) => ({ n: [qsTr("Rot"), qsTr("Lila"), qsTr("Blau"), qsTr("Grün"), qsTr("Orange"), qsTr("Pink"), qsTr("Indigo"), qsTr("Weiß")][i], dot: c, f: () => board.setGroup(g.id, "color", c) })),
            { sep: true }, { n: qsTr("Gruppe löschen"), g: "trash", danger: true, f: () => { if (inv.groupEdit === g.id) inv.groupEdit = ""; board.removeGroup(g.id) } }])
    }
    function folderNow() { const t = board.focus.kind === "tokens" ? board.focus.first.folder : ""; return t }
    function folderMenu(r, at) {
        const ids = board.folderTokens(r.id), flag = (k, n) => ({ n: n, g: r.flag === k ? "check" : "", f: () => board.setFolder(r.id, "flag", k) })
        win.menu(at, [{ n: qsTr("Tokens hinzufügen …"), g: "plus", f: () => win.chooseTokens(r.id) }, { n: qsTr("Alle auswählen"), g: "check", f: () => board.inv = ids }, { n: qsTr("Alle von der Map nehmen"), g: "x", f: () => board.offMap(ids) }, { sep: true },
            flag("party", qsTr("Party: HP für alle sichtbar")), flag("enemy", qsTr("Gegner: nur grün, rot, tot")), flag("", qsTr("Ohne Flagge: Gegenstände, NSC")), { sep: true },
            { n: qsTr("Umbenennen …"), g: "select", f: () => win.ask({ title: qsTr("Ordner umbenennen"), input: r.name, yes: qsTr("Umbenennen"), f: n => board.setFolder(r.id, "name", n) }) },
            { n: qsTr("Ordner auflösen"), g: "folder", f: () => board.removeFolder(r.id) }, { n: qsTr("Ordner mit Tokens löschen"), g: "trash", danger: true, f: () => { board.removeTokens(ids); board.removeFolder(r.id) } }])
    }
    function tokenMenu(r, at) {
        const ids = board.inv.indexOf(r.id) >= 0 ? board.inv : [r.id], fs = []
        for (let i = 0; i < board.inventory.count; ++i) { const f = board.inventory.at(i); if (f.kind === "folder" && f.id !== "-") fs.push(f) }
        win.menu(at, [{ n: qsTr("Auf die Map"), g: "tomap", f: () => board.dropOnMap(ids, win.stage.middle.x, win.stage.middle.y) }, { n: qsTr("Von der Map nehmen"), g: "x", f: () => board.offMap(ids) }, { n: qsTr("Status …"), g: "aoe", f: () => win.openStatus(ids) },
            ids.length === 1 ? { n: qsTr("Kopieren …"), g: "copy", f: () => win.askCopies(r.id, r.name) } : null, { n: qsTr("In die Initiative würfeln"), g: "dice", f: () => board.rollInit(ids) }, { sep: true },
            ...fs.map(f => ({ n: qsTr("In Ordner: ") + f.name, g: f.id === r.folder ? "check" : "folder", f: () => board.toFolder(ids, f.id) })), fs.length ? { sep: true } : null,
            { n: ids.length > 1 ? qsTr("%1 Tokens löschen").arg(ids.length) : qsTr("Token löschen"), g: "trash", danger: true, f: () => board.removeTokens(ids) }].filter(x => x))
    }

    // Umrandungen: Plätze der Kacheln einsammeln, sobald alles liegt
    function outline() {
        const at = {}, out = []
        for (let i = 0; i < tiles.count; ++i) { const t = tiles.itemAt(i); if (t && t.token && t.visible) at[t.row.id] = Qt.rect(t.x + 2, t.y + 2, t.width - 4, t.height - 6) }
        for (const g of rows()) { const r = g.members.filter(m => at[m]).map(m => at[m]); if (r.length) out.push({ color: g.color, rects: r }) }
        frames.groups = out
    }
    function folderAt(x, y) { // Ordner unter einem Punkt (Koordinaten des Fensters)
        const p = flow.mapFromItem(null, x, y); let id = ""
        if (p.y < flick.contentY || p.y > flick.contentY + flick.height || p.x < 0 || p.x > width) return ""
        for (let i = 0; i < tiles.count; ++i) { const t = tiles.itemAt(i); if (t && t.visible && t.y <= p.y && p.y <= t.y + t.height) id = t.token ? t.row.folder : t.row.id }
        return id
    }

    Flickable {
        id: flick
        anchors { top: top.bottom; topMargin: 10; left: parent.left; leftMargin: -4; right: parent.right; rightMargin: -4; bottom: parent.bottom } clip: true; contentHeight: flow.height + 30; boundsBehavior: Flickable.StopAtBounds
        MouseArea { width: parent.width; height: Math.max(flick.height, flow.height); onClicked: { win.calm(); board.inv = [] } }
        Flow {
            id: flow; x: 4; width: parent.width - 8; spacing: 0
            onPositioningComplete: Qt.callLater(inv.outline)
            Repeater { id: tiles; model: board.inventory
                Item {
                    id: it
                    required property var row
                    readonly property bool token: row.kind === "token"
                    visible: !token || (find.text === "" ? !row.shut : row.name.toLowerCase().indexOf(find.text.toLowerCase()) >= 0)
                    width: token ? Math.floor(flow.width / 4) : flow.width; height: token ? 80 : 36
                    Loader { anchors.fill: parent; sourceComponent: it.token ? tile : head }
                    Component { id: head
                        Item {
                            Rectangle { anchors { fill: parent; topMargin: 4; bottomMargin: 2 } radius: Theme.radiusSm; color: win.dropFolder === it.row.id ? Qt.alpha(Theme.colorAccent, 0.3) : hm.containsMouse ? "#1affffff" : "#0cffffff" }
                            MouseArea { id: hm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; acceptedButtons: Qt.LeftButton | Qt.RightButton; onClicked: e => { win.calm(); if (it.row.id === "-") return; if (e.button === Qt.RightButton) inv.folderMenu(it.row, mapToItem(null, e.x, e.y)); else board.setFolder(it.row.id, "open", !it.row.open) } }
                            Glyph { x: 6; y: 12; width: 13; height: 13; name: it.row.open ? "down" : "right"; color: Theme.colorTextTertiary }
                            Rectangle { x: 24; y: 15; width: 7; height: 7; radius: 4; visible: it.row.flag !== ""; color: it.row.flag === "party" ? Theme.colorAccent : Theme.colorDanger }
                            Txt { x: it.row.flag ? 37 : 24; y: 4; height: 30; width: parent.width - x - btns.width - 4; elide: Text.ElideRight; text: it.row.name + "  " + it.row.n; font.weight: Font.DemiBold; color: it.row.flag === "party" ? Theme.colorAccent : it.row.flag === "enemy" ? Theme.colorDanger : Theme.colorTextSecondary }
                            Row { id: btns; anchors { right: parent.right; rightMargin: 3 } y: 6
                                IconBtn { size: 26; name: "tomap"; tip: qsTr("Alle auf die Map"); onHit: board.folderToMap(it.row.id, win.stage.middle.x, win.stage.middle.y) }
                                IconBtn { visible: it.row.on > 0; size: 26; name: it.row.hidden ? "noeye" : "eye"; tip: it.row.hidden ? qsTr("Alle auf der Map zeigen") : qsTr("Alle auf der Map verstecken"); onHit: board.hideTokens(board.folderTokens(it.row.id), !it.row.hidden) }
                                IconBtn { visible: it.row.id !== "-"; size: 26; name: "dots"; tip: qsTr("Mehr"); onHit: inv.folderMenu(it.row, mapToItem(null, 0, 28)) } } } }
                    Component { id: tile
                        Item {
                            readonly property var r: it.row
                            Rectangle { anchors { fill: parent; margins: 3; bottomMargin: 5 } radius: Theme.radiusMd; color: it.row.sel ? Qt.alpha(Theme.colorAccent, 0.25) : tm.containsMouse ? "#22ffffff" : "transparent"; border { width: it.row.sel ? 1.5 : 0; color: Theme.colorAccent } }
                            Image { anchors.horizontalCenter: parent.horizontalCenter; y: 6; width: 44; height: 44; source: "image://token/" + it.row.img + "?" + (it.row.round ? "r" : "") + (it.row.dead ? "g" : ""); sourceSize: Qt.size(128, 128); fillMode: Image.PreserveAspectFit; mipmap: true; asynchronous: true; opacity: it.row.here && it.row.hidden ? 0.5 : 1 }
                            Row { x: 7; y: 7; spacing: -3; Repeater { model: it.row.st.slice(0, 4); Rectangle { required property var modelData; width: 9; height: 9; radius: 5; color: modelData.c; border { width: 1; color: "#101a20" } } } }
                            Rectangle { visible: it.row.here; anchors { right: parent.right; rightMargin: 7 } y: 7; width: 8; height: 8; radius: 4; color: it.row.hidden ? "#8fa4a9" : Theme.colorAccent; border { width: 1; color: "#101a20" } }
                            Rectangle { visible: it.row.max > 0; x: 9; y: 53; width: parent.width - 18; height: 4; radius: 2; color: "#90000000"
                                Rectangle { height: 4; radius: 2; width: parent.width * it.row.hp / Math.max(1, it.row.max + it.row.temp); color: it.row.bloodied ? "#e5483a" : "#36c26b"; Rectangle { x: parent.width; width: parent.parent.width * it.row.temp / Math.max(1, it.row.max + it.row.temp); height: 4; radius: 2; color: "#3d9bff" } } }
                            Txt { x: 4; y: 57; width: parent.width - 8; height: 16; horizontalAlignment: Text.AlignHCenter; elide: Text.ElideRight; font.pixelSize: 10; color: Theme.colorTextSecondary; text: it.row.name }
                            MouseArea {
                                id: tm
                                property point from
                                property bool finger
                                property bool dragging
                                anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; acceptedButtons: Qt.LeftButton | Qt.RightButton; preventStealing: !finger || dragging
                                onPressed: e => { win.calm(); finger = e.source !== Qt.MouseEventNotSynthesized; from = Qt.point(e.x, e.y); dragging = false }
                                onPositionChanged: e => {
                                    if (!(pressedButtons & Qt.LeftButton) || inv.groupEdit) return
                                    if (!dragging && (finger ? e.x - from.x > 14 : Math.hypot(e.x - from.x, e.y - from.y) > 6)) { dragging = true; win.dragTokens = it.row.sel ? board.inv : [it.row.id] }
                                    if (dragging) win.dragMove(mapToItem(null, e.x, e.y))
                                }
                                onReleased: e => { if (dragging) win.dragDrop(mapToItem(null, e.x, e.y)) }
                                onCanceled: { dragging = false; win.dragTokens = [] }
                                onClicked: e => {
                                    if (dragging) return
                                    if (e.button === Qt.RightButton) return inv.tokenMenu(it.row, mapToItem(null, e.x, e.y))
                                    if (inv.groupEdit) return board.toggleMember(inv.groupEdit, it.row.id)
                                    if (e.modifiers & Qt.ControlModifier) { const l = board.inv.slice(), k = l.indexOf(it.row.id); if (k >= 0) l.splice(k, 1); else l.push(it.row.id); board.inv = l }
                                    else if (e.modifiers & Qt.ShiftModifier && board.inv.length) inv.range(board.inv[board.inv.length - 1], it.row.id)
                                    else board.inv = [it.row.id]
                                }
                                onDoubleClicked: if (!inv.groupEdit) board.dropOnMap([it.row.id], win.stage.middle.x, win.stage.middle.y)
                            }
                            Tip { on: tm.containsMouse && !tm.pressed; text: it.row.name + (it.row.max ? "  " + it.row.hp + "/" + it.row.max : "") } } }
                } } }
        OutlineItem { id: frames; y: -4; width: flow.width + 8; height: flow.height + 8 } // ringsum 4 Platz für die Linie
    }
    function range(a, b) { const l = []; let on = false; for (let i = 0; i < board.inventory.count; ++i) { const r = board.inventory.at(i); if (r.kind !== "token") continue; const edge = r.id === a || r.id === b; if (edge || on) l.push(r.id); if (edge) on = !on && a !== b } board.inv = l }
    Txt { visible: board.inventory.count === 0; anchors.centerIn: flick; width: parent.width - 30; wrapMode: Text.Wrap; horizontalAlignment: Text.AlignHCenter; color: Theme.colorTextTertiary; text: qsTr("Zieh PNGs hierher oder nimm das Plus. Ordner mit Party-Flagge zeigen ihre HP.") }
    DropArea { anchors.fill: parent; onDropped: d => { if (d.hasUrls) { d.accept(); win.takeFiles(d.urls, "tokens", inv.folderAt(mapToItem(null, d.x, d.y).x, mapToItem(null, d.x, d.y).y)) } } }
}

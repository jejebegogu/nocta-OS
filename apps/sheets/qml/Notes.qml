import QtQuick
import Nocta.Design
import "Model.js" as M
Item {
    id: v
    readonly property var n: { Doc.srev; return Doc.open ? M.note() || null : null }
    readonly property string kind: n ? n.type : ""
    readonly property string nid: n ? n.id : ""
    readonly property real side: width < 820 ? 180 : 270
    readonly property var hits: { Doc.rev; return Doc.open ? M.noteHits() : [] }
    property bool prev: { Doc.srev; return !!M.ui.prev }
    Rectangle {
        width: v.side; height: parent.height; color: "#73141f28"
        Rectangle { anchors.right: parent.right; width: 1; height: parent.height; color: "#1fffffff" }
        Row { id: sr; x: 14; y: 14; width: parent.width - 28; spacing: 8
            Plain { id: q; width: parent.width - 44; implicitHeight: 32; placeholder: "Search all notes"; readonly property string now: { Doc.rev; return M.ui.q } onNowChanged: if (text !== now) text = now; onEdited: { M.ui.q = text; Doc.rev++ } }
            Btn { width: 36; kind: "primary"; text: "+"; tip: "New note"; onHit: Doc.top.pick(this, { items: () => [{ n: "Character sheet", s: "teammate", k: "sheet" }, { n: "Note", s: "Markdown", k: "md" }], cb: x => { M.newNote(x.k); first.restart() } }) } }
        Timer { id: first; interval: 60; onTriggered: { if (v.kind === "md" && body.item) body.item.start(); else if (Doc.page) { const f = Doc.page.firstField(Doc.page.flick.contentItem); if (f) f.focusIt() } } }
        Flow { id: tf; x: 14; y: 56; width: parent.width - 28; spacing: 5; Repeater { model: { Doc.srev; return Doc.open ? M.usedTags() : [] } Tag { required property string modelData; text: modelData; on: { Doc.rev; return M.ui.tag === modelData } onHit: { M.ui.tag = M.ui.tag === modelData ? "" : modelData; Doc.rev++ } } } }
        Scroller { x: 8; y: tf.y + tf.implicitHeight + 10; width: parent.width - 16; height: parent.height - y; contentHeight: nl.implicitHeight + 20
            Column { id: nl; width: parent.width; spacing: 3
                Repeater { model: v.hits; Rectangle {
                    required property var modelData
                    readonly property bool on: v.nid === modelData.id
                    width: nl.width; height: 48; radius: 10; color: on ? Qt.alpha(Theme.colorAccent, 0.19) : m.containsMouse ? "#14ffffff" : "transparent"
                    Txt { x: 10; y: 6; width: parent.width - 20; text: parent.modelData.t; font.weight: Font.DemiBold; elide: Text.ElideRight }
                    Text { x: 10; y: 25; width: parent.width - 20; text: parent.modelData.sub; textFormat: Text.StyledText; font { family: Theme.fontFamily; pixelSize: 11 } color: Theme.colorTextTertiary; elide: Text.ElideRight; maximumLineCount: 1 }
                    Accessible.role: Accessible.Button; Accessible.name: modelData.t
                    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: v.show(parent.modelData.id) } } }
                Txt { visible: !v.hits.length; width: parent.width; padding: 8; wrapMode: Text.Wrap; color: Theme.colorTextTertiary; text: { Doc.rev; return M.ui.q || M.ui.tag ? "Nothing found." : "Add a teammate’s sheet or a note with +." } } } }
    }
    function show(id) { M.ui.note = id; M.unfoldHits(); M.ui.prev = M.ui.prev && !M.ui.q; Doc.srev++; Doc.rev++; if (M.ui.q.trim()) hit.restart() }
    // Treffer der Suche im Text markieren und hinscrollen
    Timer { id: hit; interval: 120; onTriggered: { const q = M.ui.q.trim().toLowerCase(); if (!q) return; if (v.kind === "md") { if (body.item) body.item.find(q) } else if (Doc.page) v.findIn(Doc.page.flick.contentItem, q) } }
    function findIn(it, q) {
        for (let i = 0; i < it.children.length; i++) {
            const c = it.children[i]
            if (!c.visible) continue
            if (c.input && c.path && c.value !== undefined && c.value.toLowerCase().indexOf(q) >= 0) { const at = c.input.text.toLowerCase().indexOf(q); Doc.page.show(c); if (at >= 0) { c.input.forceActiveFocus(); c.input.select(at, at + q.length) } return true }
            if (findIn(c, q)) return true
        }
        return false
    }
    Item {
        x: v.side; width: parent.width - v.side; height: parent.height
        Txt { anchors.centerIn: parent; visible: !v.n; text: "Open a note or create one with +"; color: Theme.colorTextTertiary }
        Row { id: bar; visible: !!v.n; x: 20; y: 12; z: 2; width: parent.width - 40 - Doc.top.concRoom; spacing: 10
            Flow { width: parent.width - del.width - 10; spacing: 5
                Repeater { model: { Doc.srev; return Doc.open && v.n ? M.allTags() : [] } Tag { required property string modelData; text: modelData; on: { Doc.srev; return !!v.n && v.n.tags.indexOf(modelData) >= 0 } onHit: M.toggleTag(modelData) } }
                Tag { text: "+ flag"; onHit: Doc.top.ask({ title: "New flag", yes: "Add", input: "", cb: t => { t = t.trim(); if (t && v.n.tags.indexOf(t) < 0) M.toggleTag(t) } }) } }
            Btn { id: del; small: true; kind: "danger"; text: "Delete"; onHit: M.deleteNote() } }
        Repeater { id: rep; model: v.nid ? [v.nid] : []; Loader { id: ld; width: rep.parent.width; y: bar.y + bar.height + 10; height: rep.parent.height - y; sourceComponent: v.kind === "sheet" ? sheetC : mdC; Component.onCompleted: body.item = Qt.binding(() => ld.item) } }
        QtObject { id: body; property var item: null }
        Component { id: sheetC; SheetPage { topRoom: 20 } }
        Component { id: mdC; Scroller {
            id: md
            function start() { ti.focusIt() }
            function find(q) { const t = ta.input, i = t.text.toLowerCase().indexOf(q); if (i < 0) return; t.forceActiveFocus(); t.select(i, i + q.length); to(ta.y + t.positionToRectangle(i).y - 120) }
            function keep() {}
            function keepLine(t, r) { const y = t.mapToItem(mc, 0, r.y).y + mc.y; if (y + r.height > contentY + height - 10) contentY = Math.min(most, y + r.height - height + 20); else if (y < contentY) contentY = Math.max(0, y - 10) }
            Component.onCompleted: Doc.page = md
            Component.onDestruction: if (Doc.page === md) Doc.page = null
            readonly property int cursor: ta.input.cursorPosition
            contentHeight: mc.y + mc.implicitHeight + 40
            DropArea { width: md.width; height: Math.max(md.height, md.contentHeight); onDropped: x => { if (x.hasUrls) { for (const u of x.urls) Doc.top.addPicture("note", u); x.accept() } } }
            Column { id: mc; width: Math.min(900, md.width) - 48; x: (md.width - width) / 2; y: 14; spacing: 12
                Field { id: ti; width: parent.width; path: "title"; placeholder: "Title"; size: 24; bold: true; noNode: true }
                Row { spacing: 8
                    Rectangle { width: seg.width + 6; height: 34; radius: 17; color: "#38000000"; Row { id: seg; x: 3; y: 3; Repeater { model: ["Write", "Read"]; Rectangle { required property int index; required property string modelData; readonly property bool on: v.prev === (index === 1); width: sg.implicitWidth + 32; height: 28; radius: 14; color: on ? Qt.alpha(Theme.colorAccent, 0.22) : "transparent"; Txt { id: sg; anchors.centerIn: parent; text: parent.modelData; font.weight: Font.Medium; color: parent.on ? Theme.colorTextPrimary : Theme.colorTextSecondary } MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: { M.ui.prev = parent.index === 1; Doc.srev++ } } } } } }
                    Btn { text: "Insert image"; onHit: Doc.top.choose("note") } Btn { text: "Save as .md"; onHit: Doc.top.saveNote() } }
                Area { id: ta; visible: !v.prev; width: parent.width; path: "text"; mono: true; least: Math.max(200, md.height * 0.6); placeholder: "# Heading\n**bold**, *italic*, - list, [text](link)\nDrop or paste pictures here" }
                Rectangle { visible: v.prev; width: parent.width; height: Math.max(md.height * 0.6, rd.implicitHeight + 28); radius: 14; color: "#7314202a"; border { width: 1; color: "#1fffffff" }
                    Text { id: rd; x: 20; y: 12; width: parent.width - 40; wrapMode: Text.Wrap; textFormat: Text.RichText; color: Theme.colorTextPrimary; linkColor: Theme.colorAccent; font { family: Theme.fontFamily; pixelSize: 15 } baseUrl: "file:///"
                        text: { Doc.imgRev; const w = Math.floor(width); return v.prev && v.n ? M.md(v.n.text, i => { const u = store.imageUrl(i); return u ? { u: u, w: Math.min(w, Math.max(1, store.imageSize(i).width)) } : null }) : "" }
                        onLinkActivated: l => store.openUrl(l)
                        HoverHandler { cursorShape: rd.hoveredLink ? Qt.PointingHandCursor : Qt.ArrowCursor } } }
            }
        } }
    }
}

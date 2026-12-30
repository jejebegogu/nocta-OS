// Der ganze Bogen auf einer Seite, rechts das Inhaltsverzeichnis
import QtQuick
import Nocta.Design
import Nocta.Sheets
import "Model.js" as M
Item {
    id: page
    readonly property bool isSheet: true
    property var sections: ({})
    property bool ready: false
    property real topRoom: 66
    readonly property bool narrow: width < 820
    readonly property bool mid: width <= 1150
    readonly property real sheetW: Math.min(1500, width) - (narrow ? 20 : 40 + 178)
    readonly property real leftX: (width - Math.min(1500, width)) / 2 + (narrow ? 10 : 20)
    property alias flick: flick
    Component.onCompleted: { Doc.page = page; Qt.callLater(() => page.ready = true) }
    Component.onDestruction: if (Doc.page === page) Doc.page = null

    function yOf(it) { return it.mapToItem(body, 0, 0).y + body.y }
    function show(it) { flick.to(yOf(it) - Math.max(80, (flick.height - it.height) / 2)) }
    function near(it) { const y = yOf(it); if (y < flick.contentY + 90) flick.to(y - 110); else if (y + it.height > flick.contentY + flick.height - 40) flick.to(Math.min(y - 110, y + it.height - flick.height + 60)) }
    function keep(it) { const y = yOf(it); if (y < flick.contentY + 40) flick.to(y - 100); else if (y + Math.min(60, it.height) > flick.contentY + flick.height - 10) flick.to(y - flick.height / 2) }
    function keepLine(it, r) { const y = yOf(it) + r.y; if (y + r.height > flick.contentY + flick.height - 16) flick.contentY = Math.min(flick.most, y + r.height - flick.height + 24); else if (y < flick.contentY) flick.contentY = Math.max(0, y - 20) }
    function firstField(it) { for (let i = 0; i < it.children.length; i++) { const c = it.children[i]; if (c.focusIt && c.visible) return c; const r = firstField(c); if (r) return r } return null }
    function toSection(id) { const s = sections[id]; if (s && s.parent) flick.to(yOf(s) - 66) }
    readonly property string here: {
        const top = flick.contentY + 90; Doc.srev
        // Eine Karte kann schon weg sein (Creatures nach dem Rückgängigmachen), dann fehlt ihr das Elternteil
        let best = "ab", by = -1e9
        for (const t of toc.list) { const s = sections[t[0]]; if (!s || !s.parent) continue; const y = yOf(s); if (y <= top && y > by) { by = y; best = t[0] } }
        return best
    }

    component Head: Labeled { property string path; property string ph; property bool num; Field { width: parent.width; path: parent.path; placeholder: parent.ph; size: 17; bold: true; number: parent.num } }
    component Lines: Panel { id: ln; property string list; sec: list; EntryList { width: parent.width; list: ln.list; kind: "line"; entry: Component { LineEntry {} } } }
    component Feats: Panel { id: ft; property string list; drop: !!Doc.top && Doc.top.dropTo === list; tools: [Icon { visible: ft.list === "senses"; name: "link"; tip: "Insert an entry from the sheet: click it, or drag it in here"; onHit: Doc.top.sensesMenu(this) }, FoldAll { list: ft.list }] EntryList { width: parent.width; list: ft.list; kind: "feat"; entry: Component { Feature {} } } }
    component Things: Panel { id: th; property string list; EntryList { width: parent.width; list: th.list; kind: "thing"; entry: Component { Thing {} } } }
    component Level: Panel { id: lv; property int n; title: M.ORD[n] + " level"; sec: "l" + n; tools: FoldAll { list: "spells"; level: lv.n } EntryList { width: parent.width; list: "spells"; level: lv.n; kind: "spell" + lv.n; entry: Component { Spell {} } } }
    component Pair: Grid { id: pr; columns: 2; spacing: 16; readonly property real cw: (width - 16) / 2 }
    component Kv: Row { property string label; property alias path: kf.path; property alias placeholder: kf.placeholder; property alias center: kf.center; spacing: 8; Txt { width: 82; height: 30; text: parent.label; color: Theme.colorTextSecondary } Field { id: kf; width: parent.width - 90 } }

    Scroller {
        id: flick
        anchors.fill: parent; contentHeight: body.y + body.implicitHeight + height * 0.3
        MouseArea { width: flick.width; height: Math.max(flick.height, flick.contentHeight); onPressed: forceActiveFocus() }
        Column {
            id: body
            x: page.leftX; y: page.topRoom; width: page.sheetW; spacing: 28

            // ---- Seite 1 ----
            Item {
                id: p1
                width: parent.width; height: Math.max(a.y + a.height, b.y + b.height, c.y + c.height)
                readonly property real cy: top.height + 16
                readonly property real aw: page.narrow ? width : page.mid ? Math.max(240, (width - 16) / 2.5) : Math.max(250, (width - 32) / 3.7)
                readonly property real bw: page.narrow ? width : page.mid ? width - aw - 16 : (width - 32 - aw) / 2
                Panel { id: top; width: parent.width
                    Row { width: parent.width; spacing: 12
                        readonly property real u: (width - 114) / 2
                        Head { width: parent.u; label: "Name"; path: "name"; ph: "Character name" }
                        Head { width: parent.u; label: "Class"; path: "cls"; ph: "Class" }
                        Head { width: 90; label: "Level"; path: "level"; num: true } } }
                Stack {
                    id: a; y: p1.cy; width: p1.aw
                    Panel { width: parent.width; title: "Skills + abilities"; sec: "ab"; tools: Btn { small: true; text: "Point buy"; tip: "Buy ability scores with points and add your race"; onHit: Doc.top.pointBuy() }
                        Row { width: parent.width; Txt { width: parent.width - 62; height: 30; text: "Proficiency bonus" } Field { width: 62; path: "prof"; number: true; placeholder: { Doc.rev; return Doc.open ? M.sg(2 + Math.floor((Math.min(20, M.lvl()) - 1) / 4)) : "" } tip: "Calculated from level. Type to override" } }
                        Rectangle { width: parent.width; height: abl.height; radius: 14; color: "#33080e12"; border { width: 1; color: "#1fffffff" }
                            Column { id: abl; width: parent.width
                                Repeater { model: Object.keys(M.AB); Rectangle {
                                    id: ar
                                    required property string modelData
                                    required property int index
                                    readonly property bool cast: { Doc.srev; return Doc.open && M.S().castAb === modelData }
                                    width: parent.width; height: Math.max(66, sks.implicitHeight) + 20; color: cast ? Qt.alpha(Theme.colorAccent, 0.09) : "transparent"; radius: 14
                                    Rectangle { visible: ar.index < 5; y: parent.height - 1; width: parent.width; height: 1; color: "#1fffffff" }
                                    Field { x: 10; y: 10; width: 62; path: "ab." + ar.modelData + ".score"; number: true; size: 15; bold: true; tip: M.AB[ar.modelData] }
                                    Txt { x: 10; y: 46; width: 62; horizontalAlignment: Text.AlignHCenter; font { pixelSize: 22; weight: Font.DemiBold } text: { Doc.rev; return Doc.open ? M.sg(M.mod(ar.modelData)) : "" } HoverHandler { id: mh } Why { on: mh.hovered; what: () => M.whyMod(ar.modelData) } }
                                    Column { id: sks; x: 82; y: 10; width: parent.width - 92
                                        Item { width: parent.width; height: 24
                                            Txt { text: M.AB[ar.modelData]; font { pixelSize: 12; weight: Font.DemiBold } height: 20 }
                                            Tag { anchors.right: parent.right; text: ar.cast ? "Spellcasting" : "Spell"; size: 10.5; implicitHeight: 18; on: ar.cast; tip: "Use as spellcasting ability"; onHit: M.setCast(ar.modelData) } }
                                        SkillRow { width: parent.width; ab: ar.modelData }
                                        Repeater { model: M.SK[ar.modelData]; SkillRow { required property string modelData; width: sks.width; ab: ar.modelData; skill: modelData } } }
                                } } } } }
                    Panel { width: parent.width; Row { width: parent.width; Txt { width: parent.width - 62; height: 30; text: "Passive perception" } Field { width: 62; path: "passive"; number: true; placeholder: { Doc.rev; return Doc.open ? String(M.autoPassive()) : "" } } } }
                    Panel { width: parent.width; Area { width: parent.width; label: "Tool proficiencies"; path: "pTool" } Area { width: parent.width; label: "Weapon proficiencies"; path: "pWeapon" } Area { width: parent.width; label: "Armor proficiencies"; path: "pArmor" } }
                    Panel { width: parent.width; title: "Currency"; sec: "money"; spacing: 5; Repeater { model: M.MONEY; Kv { required property var modelData; width: parent.width; label: modelData[1]; path: "money." + modelData[0]; placeholder: "0"; center: true } } }
                }
                Stack {
                    id: b; x: page.narrow ? 0 : p1.aw + 16; y: page.narrow ? a.y + a.height + 16 : p1.cy; width: p1.bw
                    Panel { width: parent.width; title: "Armor class"; sec: "ac"; spacing: 5
                        Repeater { model: KeyModel { keys: Doc.ids("ac") } Row { required property string key; width: parent.width; spacing: 6
                            Field { width: parent.width - 96; path: "ac.#" + key + ".n"; placeholder: "Armor" } Field { width: 60; path: "ac.#" + key + ".v"; placeholder: "AC"; number: true; bold: true } Icon { name: "x"; danger: true; tip: "Delete"; anchors.verticalCenter: parent.verticalCenter; onHit: M.remove("ac", parent.key) } } }
                        Add { width: parent.width; onHit: M.add("ac", "ac") } }
                    Panel { width: parent.width; Row { width: parent.width; readonly property real u: width / 3
                        Item { width: parent.u; height: sp.height; Labeled { id: sp; anchors.horizontalCenter: parent.horizontalCenter; label: "Speed"; Field { width: 64; path: "speed"; placeholder: "30"; center: true; size: 15; bold: true } } }
                        Item { width: parent.u; height: sp.height; Labeled { anchors.horizontalCenter: parent.horizontalCenter; label: "Initiative"
                            Rectangle { width: 64; height: 33; radius: 12; color: "#33080e12"; border { width: 1; color: "#1fffffff" } HoverHandler { id: ih } Txt { anchors.centerIn: parent; font { pixelSize: 15; weight: Font.DemiBold } text: { Doc.rev; return Doc.open ? M.sg(M.init()) : "" } } Why { on: ih.hovered; what: () => M.whyInit() } Node { node: "f:init"; near: ih.hovered } } } }
                        Item { width: parent.u; height: sp.height; Labeled { anchors.horizontalCenter: parent.horizontalCenter; label: "Init. extra"; Field { width: 64; path: "initM"; placeholder: "+0"; center: true; size: 15; bold: true } } } } }
                    Pair { id: tb; width: parent.width
                        Lines { width: tb.cw; title: "Resistances"; list: "res" } Lines { width: tb.cw; title: "Advantages"; list: "adv" }
                        Lines { width: tb.cw; title: "Disadvantages"; list: "dis" } Lines { width: tb.cw; title: "Immunities"; list: "imm" } }
                    Lines { width: parent.width; title: "Vulnerabilities"; list: "vul" }
                    Panel { width: parent.width; title: "Hit points"; sec: "hp"
                        Row { width: parent.width; spacing: 8; readonly property real u: (width - 16) / 3
                            Field { id: cur; property int was; width: parent.u; label: "Current"; path: "hp.cur"; number: true; size: 24; bold: true; onActiveChanged: { if (active) was = M.N(value); else { const d = was - M.N(value); if (d > 0) Doc.top.hurt(d) } } }
                            Field { width: parent.u; label: "Max"; path: "hp.max"; number: true } Field { width: parent.u; label: "Temp"; path: "hp.temp"; number: true } }
                        Row { width: parent.width; spacing: 8
                            Plain { id: dmg; width: parent.width - 16 - db.width - hb.width; implicitHeight: 32; placeholder: "Amount"; center: true; readonly property string now: { Doc.rev; return M.ui.dmg } onNowChanged: if (text !== now) text = now; onEdited: { M.ui.dmg = text; Doc.rev++ } onEnter: act(-1); function act(d) { if (!M.applyHp(d)) focusIt() } }
                            Btn { id: db; kind: "danger"; text: "Damage"; onHit: dmg.act(-1) } Btn { id: hb; text: "Heal"; onHit: dmg.act(1) } }
                        Item { width: parent.width; height: dtf.implicitHeight
                            Flow { id: dtf; width: parent.width - (dpv.text ? dpv.implicitWidth + 10 : 0); spacing: 5
                                readonly property var own: { Doc.rev; return Doc.open ? M.owned() : [] }
                                readonly property var names: { Doc.rev; const a = own.map(o => o.t); return M.ui.dt && a.indexOf(M.ui.dt) < 0 ? a.concat([M.ui.dt]) : a }
                                Txt { text: "Type"; color: Theme.colorTextSecondary; height: 24; rightPadding: 3 }
                                Repeater { model: dtf.names; Tag { required property string modelData; text: { Doc.rev; return Doc.open ? (modelData + " " + M.dmod(modelData)).trim() : "" } on: { Doc.rev; return M.ui.dt === modelData } onHit: { M.ui.mag = false; M.ui.dt = M.ui.dt === modelData ? "" : modelData; Doc.rev++ } } }
                                Tag { visible: { Doc.rev; return dtf.own.some(o => o.t === M.ui.dt && o.nm) } text: (on ? "☑" : "☐") + " magical"; on: { Doc.rev; return !!M.ui.mag } tip: "Magical damage ignores nonmagical entries"; onHit: { M.ui.mag = !M.ui.mag; Doc.rev++ } }
                                Tag { text: (dtf.own.length ? "other" : "optional") + "…"; onHit: Doc.top.pick(this, { search: true, items: () => { const a = M.owned().map(o => o.t); return a.concat(M.DT.filter(t => a.indexOf(t) < 0)).map(n => ({ n: n, s: M.dmod(n), on: M.ui.dt === n })) }, cb: x => { M.ui.mag = false; M.ui.dt = x.n; Doc.rev++ } }) } }
                            Txt { id: dpv; anchors { right: parent.right; verticalCenter: parent.verticalCenter } font.weight: Font.Bold; color: Theme.colorAccent; text: { Doc.rev; return Doc.open ? M.dprev() : "" } } }
                        Item { width: parent.width; height: 24
                            Txt { text: "Death saves"; height: 24; color: Theme.colorTextSecondary }
                            Row { anchors.right: parent.right; spacing: 8; height: 24
                                Txt { text: "Save"; height: 24; color: Theme.colorTextSecondary } Repeater { model: 3; Dot { required property int index; anchors.verticalCenter: parent.verticalCenter; tip: "Save " + (index + 1); on: { Doc.srev; return Doc.open && M.S().ds.s > index } onHit: M.setDeath("s", index + 1) } }
                                Txt { text: "Fail"; height: 24; leftPadding: 8; color: Theme.colorTextSecondary } Repeater { model: 3; Dot { required property int index; bad: true; anchors.verticalCenter: parent.verticalCenter; tip: "Fail " + (index + 1); on: { Doc.srev; return Doc.open && M.S().ds.f > index } onHit: M.setDeath("f", index + 1) } } } } }
                    Panel { width: parent.width; title: "Attacks + cantrips"; sec: "atk"; tools: FoldAll { list: "atk" }
                        Row { width: parent.width; Txt { width: parent.width - 62; height: 30; text: "Attacks per action" } Field { width: 62; path: "apa"; number: true; placeholder: "1" } }
                        EntryList { width: parent.width; list: "atk"; kind: "atk"; more: "+ attack"; entry: Component { Attack {} } } }
                    TextPanel { width: parent.width; title: "Other attacks"; sec: "oatk"; path: "otherAtk" }
                }
                Stack {
                    id: c; x: page.mid ? 0 : b.x + b.width + 16; y: page.mid ? Math.max(a.y + a.height, b.y + b.height) + 16 : p1.cy; width: page.mid ? p1.width : p1.bw
                    Feats { width: parent.width; title: "Senses"; sec: "senses"; list: "senses" }
                    Panel { width: parent.width; Row { width: parent.width; spacing: 10; Repeater { model: [["Race", "race"], ["Subrace", "subrace"], ["Subclass", "subclass"]]; Field { required property var modelData; width: (parent.width - 20) / 3; label: modelData[0]; path: modelData[1]; placeholder: modelData[0] } } } }
                    Row { id: fr; width: parent.width; spacing: 16; readonly property real cw: (width - 16) / 2
                        Column { width: fr.cw; spacing: 16; Feats { width: parent.width; title: "Race features"; sec: "racef"; list: "raceF" } Feats { width: parent.width; title: "Subrace features"; sec: "subf"; list: "subF" } }
                        Column { width: fr.cw; spacing: 16; Feats { width: parent.width; title: "Class features"; sec: "clsf"; list: "clsF" } Feats { width: parent.width; title: "Subclass features"; sec: "sclf"; list: "sclF" } } }
                    Panel { width: parent.width; title: "Benefits of a short rest"; sec: "short"; tools: Btn { small: true; text: "Take short rest"; onHit: M.rest("short") }
                        Flow { width: parent.width; spacing: 5; Txt { text: "Spell slots refill on"; color: Theme.colorTextSecondary; height: 24; rightPadding: 3 } Repeater { model: [["short", "Short rest"], ["long", "Long rest"], ["both", "Both"]]; Tag { required property var modelData; text: modelData[1]; on: { Doc.srev; return Doc.open && M.S().rest.slots === modelData[0] } onHit: M.put("rest.slots", modelData[0]) } } }
                        Area { width: parent.width; path: "rest.short" }
                        Row { width: parent.width; spacing: 8; readonly property real u: (width - ub.width - rb.width - 32) / 3
                            Field { width: parent.u; label: "Hit dice per level"; path: "hd.die"; placeholder: "1d8" } Field { width: parent.u; label: "Max"; path: "hd.max"; number: true; placeholder: { Doc.rev; return Doc.open ? String(M.autoHd()) : "" } tip: "Dice per level times level. Type to override" }
                            Labeled { width: parent.u; label: "Used"; spacing: 0; Item { width: parent.width; height: 30; HoverHandler { id: uh } Txt { anchors.fill: parent; horizontalAlignment: Text.AlignHCenter; font.weight: Font.Bold; text: { Doc.srev; return Doc.open ? M.N(M.S().hd.used) : 0 } } Node { node: "f:hd.used"; near: uh.hovered } } }
                            Btn { id: ub; kind: "primary"; text: "Use"; anchors.bottom: parent.bottom; onHit: M.hitDie(false) } Btn { id: rb; text: "Reset"; anchors.bottom: parent.bottom; onHit: M.hitDie(true) } } }
                    TextPanel { width: parent.width; title: "Benefits of a long rest"; sec: "long"; path: "rest.long"; tools: Btn { small: true; text: "Take long rest"; tip: "Sets HP to max and refills what is set to refill"; onHit: M.rest("long") } }
                }
            }

            // ---- Seite 2: Charakter ----
            Item {
                id: p2
                width: parent.width; height: Math.max(d.y + d.height, e.y + e.height)
                Stack { id: d; width: page.narrow ? p2.width : (p2.width - 16) / 2.5
                    TextPanel { width: parent.width; title: "Character appearance"; sec: "look"; path: "appearance" } TextPanel { width: parent.width; title: "Character backstory"; sec: "story"; path: "backstory" } }
                Stack { id: e; x: page.narrow ? 0 : d.width + 16; y: page.narrow ? d.height + 16 : 0; width: page.narrow ? p2.width : p2.width - d.width - 16
                    Panel { width: parent.width; title: "Character details"; sec: "det"
                        Row { width: parent.width; spacing: 12
                            Column { id: kvs; width: (parent.width - 12) / 2; spacing: 5; Repeater { model: M.DET; Item { id: kv; required property string modelData; width: kvs.width; height: 30
                                Kv { width: parent.width; label: kv.modelData; path: "det." + kv.modelData; placeholder: kv.modelData === "Alignment" ? "Pick or type" : "" }
                                Icon { visible: kv.modelData === "Alignment"; name: "down"; size: 22; tip: "Show all alignments"; x: kv.width - 27; y: 4; z: 6; onHit: Doc.top.alignMenu(this) } } } }
                            Item { id: port; width: (parent.width - 12) / 2; height: kvs.height; readonly property string id: { Doc.srev; return Doc.open ? M.S().portrait || "" : "" }
                                Dashes { anchors.fill: parent; radius: 12; color: pm.containsMouse ? Theme.colorAccent : "#3dffffff" }
                                Image { id: pimg; anchors { fill: parent; margins: 2 } fillMode: Image.PreserveAspectFit; source: Doc.pic(port.id); asynchronous: true; mipmap: true }
                                Txt { anchors.centerIn: parent; visible: !port.id || pimg.status === Image.Error; text: port.id ? "Picture missing" : "+ Portrait"; color: Theme.colorTextTertiary }
                                MouseArea { id: pm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: port.id ? Doc.top.menu(port, [{ n: "Choose another picture…", f: () => Doc.top.choose("portrait") }, { n: "Remove the picture", f: () => M.put("portrait", "") }]) : Doc.top.choose("portrait") }
                                DropArea { anchors.fill: parent; onDropped: x => { if (x.hasUrls) { Doc.top.addPicture("portrait", x.urls[0]); x.accept() } } } } } }
                    Pair { id: q1; width: parent.width; TextPanel { width: q1.cw; title: "Additional features & traits"; sec: "feat"; path: "feat" } TextPanel { width: q1.cw; title: "Languages"; sec: "lang"; path: "lang" } }
                    Pair { id: q2; width: parent.width; Repeater { model: [["traits", "Personality traits"], ["bonds", "Bonds"], ["ideals", "Ideals"], ["flaws", "Flaws"]]; TextPanel { required property var modelData; width: q2.cw; title: modelData[1]; sec: modelData[0]; path: modelData[0] } } }
                    TextPanel { width: parent.width; title: "Allies & organisations"; sec: "ally"; path: "allies" } }
            }

            // ---- Seite 3: Inventar ----
            Item {
                id: p3
                width: parent.width; height: poss.y + poss.height
                readonly property real cw: page.narrow ? width : (width - 32) / 3
                Panel { id: load; width: parent.width; Row { width: parent.width; spacing: 8; readonly property real u: (width - 16) / 3; Field { width: parent.u; label: "Carrying capacity"; path: "carry" } Field { width: parent.u; label: "Total weight"; path: "tw" } Field { width: parent.u; label: "Total worth"; path: "tworth" } } }
                Stack { id: i1; y: load.height + 16; width: p3.cw; Things { width: parent.width; title: "Magic items"; sec: "magic"; list: "magic" } }
                Stack { id: i2; x: page.narrow ? 0 : p3.cw + 16; y: page.narrow ? i1.y + i1.height + 16 : i1.y; width: p3.cw; Things { width: parent.width; title: "Potions & scrolls"; sec: "pot"; list: "potions" } Things { width: parent.width; title: "Components"; sec: "comp"; list: "comps" } }
                Stack { id: i3; x: page.narrow ? 0 : 2 * p3.cw + 32; y: page.narrow ? i2.y + i2.height + 16 : i1.y; width: p3.cw; TextPanel { width: parent.width; title: "Valuables"; sec: "val"; path: "valuables" } Things { width: parent.width; title: "Tools & equipment"; sec: "tools"; list: "tools" } }
                TextPanel { id: poss; y: Math.max(i1.y + i1.height, i2.y + i2.height, i3.y + i3.height) + 16; width: parent.width; title: "Other possessions"; sec: "poss"; path: "poss" }
            }

            // ---- Seite 4: Spellcasting ----
            Item {
                id: p4
                width: parent.width; height: Math.max(s1.height, s2.height)
                readonly property real cw: (width - 16) / 2
                Stack { id: s1; width: p4.cw
                    Panel { width: parent.width; title: "Cantrips"; sec: "can"; tools: FoldAll { list: "cantrips" } EntryList { width: parent.width; list: "cantrips"; kind: "spell0"; entry: Component { Spell {} } } }
                    Panel { width: parent.width; title: "Spells prepared"; sec: "prep"
                        Flow { width: parent.width; spacing: 5
                            readonly property var list: { Doc.srev; return Doc.open ? M.S().spells.filter(e => e.prep) : [] }
                            Repeater { model: parent.list; Tag { required property var modelData; text: { Doc.rev; return (modelData.name || "Unnamed") + " · " + modelData.lvl } onHit: Doc.go(modelData.id) } }
                            Txt { visible: !parent.list.length; width: parent.width; wrapMode: Text.Wrap; color: Theme.colorTextTertiary; text: "Mark a spell below as prepared and it shows up here." } } } }
                Stack { id: s2; x: p4.cw + 16; width: p4.cw
                    Panel { width: parent.width; title: "Resources"; sec: "rsc"; EntryList { width: parent.width; list: "resources"; kind: "rsc"; entry: Component { Resource {} } } }
                    Pair { id: q4; width: parent.width
                        Panel { width: q4.cw; title: "Spell slots"; sec: "slots"; spacing: 2; tools: Icon { name: "reset"; tip: "Set all used to 0"; onHit: M.resetSlots() }
                            Row { width: parent.width; Item { width: 30; height: 20 } Txt { width: (parent.width - 30) * 0.35; height: 20; text: "Max"; font.pixelSize: 11; color: "#b4c6ca"; horizontalAlignment: Text.AlignHCenter } Txt { width: (parent.width - 30) * 0.65; height: 20; text: "Used"; font.pixelSize: 11; color: "#b4c6ca"; horizontalAlignment: Text.AlignHCenter } }
                            Repeater { model: M.L9; Row { id: sr; required property int modelData; width: parent.width; height: 27; readonly property int most: { Doc.rev; return Doc.open ? M.slots(modelData) : 0 }
                                Item { width: 30; height: 27; HoverHandler { id: sh } Txt { anchors.fill: parent; text: sr.modelData; font.weight: Font.Bold; horizontalAlignment: Text.AlignHCenter } Node { node: "f:used." + sr.modelData; near: sh.hovered } }
                                Txt { width: (parent.width - 30) * 0.35; height: 27; text: sr.most; horizontalAlignment: Text.AlignHCenter; color: sr.most ? Theme.colorTextPrimary : Theme.colorTextTertiary; HoverHandler { id: xh } Why { on: xh.hovered; what: () => M.whySlots(sr.modelData) } }
                                Item { width: (parent.width - 30) * 0.65; height: 27; Counter { anchors.centerIn: parent; path: "used." + sr.modelData; max: sr.most } } } } }
                        Panel { width: q4.cw; title: "Spellcasting"; sec: "sc"
                            Labeled { width: parent.width; label: "Spellcasting ability"; Rectangle { width: parent.width; height: 36; radius: 12; color: "#33080e12"; border { width: 1; color: "#1fffffff" } HoverHandler { id: ch } Txt { x: 10; width: parent.width - 20; height: 36; elide: Text.ElideRight; font.weight: Font.DemiBold; text: { Doc.srev; return Doc.open && M.AB[M.S().castAb] || "Pick one under abilities" } } Node { node: "f:castAb"; near: ch.hovered } } }
                            Field { width: parent.width; label: "Spellcasting focus"; path: "focus"; placeholder: "Orb, wand, holy symbol…" }
                            Field { width: parent.width; label: "Spell save DC"; path: "dc"; placeholder: { Doc.rev; return Doc.open ? String(M.autoDc()) : "" } }
                            Field { width: parent.width; label: "Spell attack bonus"; path: "satk"; placeholder: { Doc.rev; return Doc.open ? M.sg(M.autoSatk()) : "" } }
                            Field { width: parent.width; label: "Max. spells prepared"; path: "maxPrep" } } }
                    Panel { width: parent.width; title: "Slots per level"; sec: "table"; node: "f:table"; tools: Btn { small: true; text: { Doc.srev; return M.ui.table ? "Hide" : "Edit table" } onHit: { M.ui.table = !M.ui.table; Doc.srev++ } }
                        Loader { width: parent.width; active: { Doc.srev; return !!M.ui.table } visible: active; sourceComponent: SlotTable {} } } }
            }

            // ---- Seite 5: Spells nach Grad ----
            Item {
                id: p5
                width: parent.width; height: Math.max(l1.height, l2.y + l2.height, l3.y + l3.height)
                readonly property real cw: page.narrow ? width : (width - 32) / 3
                Stack { id: l1; width: p5.cw; Level { width: parent.width; n: 1 } Level { width: parent.width; n: 2 } }
                Stack { id: l2; x: page.narrow ? 0 : p5.cw + 16; y: page.narrow ? l1.height + 16 : 0; width: p5.cw; Level { width: parent.width; n: 3 } Level { width: parent.width; n: 4 } Level { width: parent.width; n: 5 } }
                Stack { id: l3; x: page.narrow ? 0 : 2 * p5.cw + 32; y: page.narrow ? l2.y + l2.height + 16 : 0; width: p5.cw; Level { width: parent.width; n: 6 } Level { width: parent.width; n: 7 } Level { width: parent.width; n: 8 } Level { width: parent.width; n: 9 } }
            }

            Loader { width: parent.width; readonly property bool any: { Doc.srev; return Doc.open && M.S().creatures.length > 0 }
                sourceComponent: any ? some : none
                Component { id: some; Panel { title: "Creatures"; sec: "cre"
                    Grid { id: cg; width: parent.width; columns: page.narrow ? 1 : 2; spacing: 16; Repeater { model: KeyModel { keys: Doc.ids("creatures") } Creature { required property string key; Binding on key { value: key } width: cg.columns < 2 ? cg.width : (cg.width - 16) / 2; list: "creatures" } } }
                    Add { width: parent.width; text: "+ creature"; onHit: Doc.fresh(M.add("creatures", "cre")) } } }
                Component { id: none; Add { text: "+ creature feature"; onHit: Doc.fresh(M.add("creatures", "cre")) } } }
        }
    }

    Item {
        id: toc
        visible: !page.narrow
        readonly property var list: { Doc.rev; return Doc.open ? M.toc() : [] }
        x: page.leftX + page.sheetW + 20; y: page.topRoom; width: 158; height: Math.min(tcol.implicitHeight + 16, page.height - page.topRoom - 24)
        Glass {}
        Scroller { x: 8; y: 8; width: 142; height: parent.height - 16; contentHeight: tcol.implicitHeight; bar: false
            Column { id: tcol; width: parent.width
                Repeater { model: toc.list.length; Rectangle {
                    required property int index
                    readonly property var t: toc.list[index] || ["", "", 0]
                    readonly property bool on: page.here === t[0]
                    width: tcol.width; height: t[2] ? 26 : 28; radius: 8; color: on ? Qt.alpha(Theme.colorAccent, 0.15) : tm.containsMouse ? "#14ffffff" : "transparent"
                    Txt { x: (parent.t[2] ? 20 : 10) + (tm.containsMouse ? 3 : 0); height: parent.height; text: parent.t[1]; font.pixelSize: parent.t[2] ? 12 : 13; color: parent.on ? Theme.colorAccent : parent.t[2] ? "#b4c6ca" : Theme.colorTextSecondary; Behavior on x { NumberAnimation { duration: Theme.durationHover } } }
                    Accessible.role: Accessible.Link; Accessible.name: t[1]
                    MouseArea { id: tm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: page.toSection(parent.t[0]) } } } } }
    }
}

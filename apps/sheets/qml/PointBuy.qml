// Point-Buy-Rechner: schwebt im Fenster über dem Bogen, an der Kopfzeile verschiebbar; der Bogen bleibt bedienbar. Arbeitet auf einer Kopie (d); erst „Apply“ schreibt die Werte, als ein Schritt zum Rückgängigmachen
import QtQuick
import Nocta.Design
import Nocta.Sheets
import "Model.js" as M
Item {
    id: pb
    property var d: null
    property int rev: 0
    property bool names: true       // Rasse auch in den Bogen schreiben
    readonly property int spare: { rev; return d ? M.pbLeft(d) : 0 }
    readonly property var bonus: { rev; return d ? M.pbBonus(d) : ({}) }
    readonly property var free: { rev; return d ? M.pbFree(d) : [] }
    readonly property var race: { rev; return d ? M.race(d.race) || null : null }
    readonly property bool ownRules: { rev; return !!d && d.mode === "custom" }
    readonly property bool ownRace: { rev; return !!d && d.race === "custom" }
    readonly property var keys: Object.keys(M.AB)
    property string sheet: ""        // Bogen, für den gerade gerechnet wird
    readonly property string now: { Doc.srev; const n = Doc.open && M.note(); return !Doc.open ? "" : M.ui.tab !== "notes" ? M.C.id : n && n.type === "sheet" ? n.id : "" }
    property point spot: Qt.point(-1, -1)    // zuletzt hingeschobene Ecke
    property bool shown: false
    visible: shown && now === sheet
    width: Math.min(620, parent.width - 32); height: Math.min(parent.height - 24, hd.height + col.implicitHeight + foot.height + 58)
    x: Math.max(8, Math.min(parent.width - width - 8, spot.x < 0 ? (parent.width - width) / 2 : spot.x))
    y: Math.max(8, Math.min(parent.height - height - 8, spot.y < 0 ? (parent.height - height) / 2 : spot.y))
    HoverHandler {}
    function show() { if (visible) { forceActiveFocus(); return } sheet = now; d = M.pbDraft(M.S()); names = M.pbNameFits(d); rev++; list.contentY = 0; shown = true; forceActiveFocus() }
    function hide() { Doc.top.closePop(); shown = false; d = null; parent.forceActiveFocus() }
    function set(f) { f(d); M.pbFit(d); rev++ }
    function apply() { forceActiveFocus(); if (spare < 0) return; const x = d; hide(); M.pbApply(x, names); Doc.top.toast("Ability scores set. Ctrl+Z undoes it") }
    function pickRace(a) {
        Doc.top.pick(a, { search: true, own: true, w: 340, placeholder: "Search races…", items: q => M.raceRows(d, q), gone: () => { if (visible) forceActiveFocus() },
            cb: x => { set(d => M.pbSetRace(d, x.r)); names = M.pbNameFits(d) } })
    }
    Keys.onEscapePressed: hide()
    component Step: Rectangle {
        id: st
        property string sign
        property string tip
        signal hit()
        width: 26; height: 26; radius: 13; opacity: enabled ? 1 : 0.3; anchors.verticalCenter: parent ? parent.verticalCenter : undefined
        color: sm.containsMouse && enabled ? Qt.alpha(Theme.colorAccent, 0.3) : "#1fffffff"
        Behavior on color { ColorAnimation { duration: Theme.durationHover } }
        border { width: activeFocus ? 2 : 0; color: Theme.colorFocusRing } activeFocusOnTab: enabled
        Accessible.role: Accessible.Button; Accessible.name: tip; Accessible.onPressAction: hit()
        Keys.onSpacePressed: hit()
        Keys.onReturnPressed: hit()
        Txt { anchors.centerIn: parent; text: st.sign; font { pixelSize: 16; weight: Font.DemiBold } }
        MouseArea { id: sm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: st.hit() }
    }
    // Zahl aus dem Entwurf; done erst bei Enter oder beim Verlassen, typed sofort
    component Num: Plain {
        id: nu
        property string value
        signal typed(int n)
        signal done(int n)
        center: true
        Component.onCompleted: text = value
        onValueChanged: if (!input.activeFocus) text = value
        onEdited: if (/^\s*[-−+]?\d+\s*$/.test(text)) typed(M.N(text.replace("−", "-")))
        onEnter: pb.forceActiveFocus()
        onEsc: pb.forceActiveFocus()
        Connections { target: nu.input; function onEditingFinished() { if (!pb.d) return; if (/^\s*[-−+]?\d+\s*$/.test(nu.text)) nu.done(M.N(nu.text.replace("−", "-"))); nu.text = nu.value } }
    }
    component Head: Txt { font { pixelSize: 11; weight: Font.Medium } color: "#b4c6ca"; height: 20; horizontalAlignment: Text.AlignHCenter }

    Item {
        id: card
        anchors.fill: parent
        GlassCard { x: -pad; y: -pad; width: parent.width + 2 * pad; height: parent.height + 2 * pad; tint: "#fa263642"; shine: 0.4 }
        MouseArea { anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.AllButtons; onClicked: pb.forceActiveFocus(); onWheel: e => e.accepted = true }
        Rectangle { y: 7; anchors.horizontalCenter: parent.horizontalCenter; width: 38; height: 4; radius: 2; color: grip.containsMouse || grip.pressed ? "#80ffffff" : "#33ffffff" }
        MouseArea { id: grip; objectName: "pbGrip"; property point from; width: parent.width; height: hd.y + hd.height; hoverEnabled: true; preventStealing: true; cursorShape: pressed ? Qt.ClosedHandCursor : Qt.OpenHandCursor
            onPressed: e => { from = Qt.point(e.x, e.y); pb.forceActiveFocus() }
            onPositionChanged: e => { if (pressed) pb.spot = Qt.point(Math.max(8, pb.x + e.x - from.x), Math.max(8, pb.y + e.y - from.y)) } }
        Item {
            id: hd; x: 22; y: 18; width: parent.width - 44; height: 44
            Txt { height: parent.height; text: "Point buy"; font { pixelSize: 17; weight: Font.DemiBold } }
            Row { anchors { right: parent.right; verticalCenter: parent.verticalCenter } spacing: 7
                Txt { objectName: "pbLeft"; text: Math.abs(pb.spare); font { pixelSize: 26; weight: Font.Bold } color: pb.spare < 0 ? Theme.colorDanger : Theme.colorAccent; anchors.verticalCenter: parent.verticalCenter }
                Txt { text: { pb.rev; return pb.d ? (pb.spare < 0 ? "over " : "of ") + M.pbRules(pb.d).budget + (pb.spare < 0 ? "" : " points left") : "" } color: Theme.colorTextSecondary; anchors.verticalCenter: parent.verticalCenter } }
        }
        Scroller {
            id: list; x: 14; y: hd.y + hd.height + 8; width: parent.width - 28; height: foot.y - y - 10; contentHeight: col.implicitHeight
            Column {
                id: col; x: 8; width: list.width - 16; spacing: 12

                // ---- Kosten ----
                Flow { width: parent.width; spacing: 5
                    Txt { text: "Cost"; height: 24; width: 60; color: Theme.colorTextSecondary }
                    Tag { text: "Standard cost"; tip: "27 points, scores 8 to 15"; on: !pb.ownRules; onHit: pb.set(d => d.mode = "std") }
                    Tag { text: "Custom cost"; tip: "Your own budget, limits and costs"; on: pb.ownRules; onHit: pb.set(d => d.mode = "custom") } }
                Rectangle { visible: pb.ownRules; width: parent.width; height: visible ? rules.implicitHeight + 20 : 0; radius: 14; color: "#33080e12"; border { width: 1; color: "#1fffffff" }
                    Column { id: rules; x: 12; y: 10; width: parent.width - 24; spacing: 10
                        Row { spacing: 10
                            Labeled { label: "Points"; Num { width: 72; value: { pb.rev; return pb.d ? pb.d.rules.budget : "" } onTyped: n => pb.set(d => d.rules.budget = n) } }
                            Labeled { label: "Lowest score"; Num { width: 84; value: { pb.rev; return pb.d ? pb.d.rules.min : "" } onDone: n => pb.set(d => d.rules.min = Math.min(n, d.rules.max)) } }
                            Labeled { label: "Highest score"; Num { width: 84; value: { pb.rev; return pb.d ? pb.d.rules.max : "" } onDone: n => pb.set(d => d.rules.max = n) } }
                            Btn { small: true; anchors.bottom: parent.bottom; anchors.bottomMargin: 3; text: "Reset to standard"; onHit: { pb.forceActiveFocus(); pb.set(d => d.rules = { budget: M.STD.budget, min: M.STD.min, max: M.STD.max, cost: {} }) } } }
                        Txt { text: "Total cost of each score"; font { pixelSize: 11; weight: Font.Medium } color: "#b4c6ca" }
                        Flow { width: parent.width; spacing: 6
                            Repeater { model: { pb.rev; return pb.d ? pb.d.rules.max - pb.d.rules.min + 1 : 0 }
                                Column { id: cc; required property int index; readonly property int n: { pb.rev; return pb.d ? pb.d.rules.min + index : 0 } spacing: 2
                                    Txt { width: 48; text: cc.n; font.weight: Font.DemiBold; horizontalAlignment: Text.AlignHCenter }
                                    Num { objectName: "pbCost" + cc.n; width: 48; value: { pb.rev; return pb.d ? M.pbCost({ mode: "custom", rules: pb.d.rules }, cc.n) : "" } onTyped: n => pb.set(d => d.rules.cost[cc.n] = n) } } } } } }

                // ---- Rasse ----
                Flow { width: parent.width; spacing: 5
                    Txt { text: "Race"; height: 25; width: 60; color: Theme.colorTextSecondary }
                    Btn { id: rb; objectName: "pbRace"; small: true; text: { pb.rev; return (!pb.d || !pb.d.race ? "Choose a race" : pb.ownRace ? "Custom race" : M.pbNames(pb.d).filter(Boolean).join(" · ")) + "  ▾" } onHit: pb.pickRace(rb) }
                    Txt { height: 25; leftPadding: 5; color: Theme.colorTextTertiary; text: pb.race ? M.raceTxt(pb.race) : "" } }
                Plain { visible: pb.ownRace; width: parent.width; placeholder: "Name of your race"; onVisibleChanged: if (visible && pb.d) text = pb.d.custom.name; onEdited: { pb.d.custom.name = text; pb.rev++ } onEnter: pb.forceActiveFocus(); onEsc: pb.forceActiveFocus() }
                Txt { visible: pb.ownRace; text: "Set its bonuses in the Race column below."; color: Theme.colorTextTertiary }
                Flow { id: bk; readonly property var all: { pb.rev; return pb.d ? M.books(pb.d) : [] } visible: all.length > 1; width: parent.width; spacing: 5
                    Txt { text: "Book"; height: 24; width: 60; color: Theme.colorTextSecondary }
                    Repeater { model: bk.all; Tag { required property var modelData; text: modelData.src; tip: M.raceTxt(modelData); on: { pb.rev; return !!pb.d && pb.d.race === M.raceId(modelData) } onHit: if (!on) pb.set(d => M.pbSetRace(d, M.raceId(modelData))) } } }
                Flow { visible: !!pb.race && !!pb.race.flex; width: parent.width; spacing: 5
                    Txt { text: "Bonuses"; height: 24; width: 60; color: Theme.colorTextSecondary }
                    Repeater { model: M.FLEX; Tag { required property var modelData; required property int index; text: modelData.map(M.sg).join(" / "); on: { pb.rev; return !!pb.d && pb.d.alt === index } onHit: if (!on) pb.set(d => M.pbSetRace(d, d.race, index)) } } }
                Repeater { model: pb.free.length
                    Flow { id: fr; required property int index; width: col.width; spacing: 5
                        Txt { text: M.sg(pb.free[fr.index] || 0) + " to"; height: 24; width: 60; font.weight: Font.DemiBold; color: Theme.colorAccent }
                        Repeater { model: { pb.rev; return pb.d ? pb.keys.filter(k => !M.pbFixed(pb.d, k)) : [] } Tag { required property string modelData; text: M.AB[modelData]; on: { pb.rev; return !!pb.d && pb.d.pick[fr.index] === modelData } onHit: pb.set(d => M.pbPick(d, fr.index, modelData)) } } } }

                Tag { visible: { pb.rev; return !!pb.d && !!M.pbNames(pb.d)[0] } text: { pb.rev; return (pb.names ? "☑" : "☐") + " Also fill in race" + (pb.d ? ": " + M.pbNames(pb.d).filter(Boolean).join(", ") : "") } on: pb.names; onHit: pb.names = !pb.names }

                // ---- Werte ----
                Rectangle {
                    id: tab
                    width: parent.width; height: rows.height + 28; radius: 14; color: "#33080e12"; border { width: 1; color: "#1fffffff" }
                    readonly property real c0: Math.max(76, width * 0.2)
                    readonly property real cw: (width - 24 - c0) / 4.6
                    Row { x: 12; y: 6
                        Item { width: tab.c0; height: 1 } Head { width: tab.cw * 1.4; text: "Bought" } Head { width: tab.cw * 0.7; text: "Cost" } Head { width: tab.cw * 1.3; text: "Race" } Head { width: tab.cw * 1.2; text: "Score" } }
                    Column { id: rows; y: 28; width: parent.width
                        Repeater { model: pb.keys; Item {
                            id: r
                            required property string modelData
                            required property int index
                            readonly property int base: { pb.rev; return pb.d ? pb.d.base[modelData] : 0 }
                            readonly property int plus: pb.bonus[modelData] || 0
                            width: rows.width; height: 42
                            Rectangle { width: parent.width; height: 1; color: "#1fffffff" }
                            Row { x: 12; height: parent.height
                                Txt { width: tab.c0; height: parent.height; text: M.AB[r.modelData]; font.weight: Font.DemiBold; elide: Text.ElideRight }
                                Item { width: tab.cw * 1.4; height: parent.height; Row { anchors.centerIn: parent; height: parent.height; spacing: 4
                                    Step { sign: "−"; tip: "Lower " + M.AB[r.modelData]; enabled: { pb.rev; return !!pb.d && M.pbCan(pb.d, r.modelData, -1) } onHit: pb.set(d => d.base[r.modelData]--) }
                                    Txt { width: 28; height: parent.height; text: r.base; horizontalAlignment: Text.AlignHCenter; font { pixelSize: 15; weight: Font.DemiBold } }
                                    Step { sign: "+"; tip: "Raise " + M.AB[r.modelData]; enabled: { pb.rev; return !!pb.d && M.pbCan(pb.d, r.modelData, 1) } onHit: pb.set(d => d.base[r.modelData]++) } } }
                                Txt { width: tab.cw * 0.7; height: parent.height; horizontalAlignment: Text.AlignHCenter; color: Theme.colorTextSecondary; text: { pb.rev; return pb.d ? M.pbCost(pb.d, r.base) : "" } }
                                Item { width: tab.cw * 1.3; height: parent.height
                                    Txt { visible: !pb.ownRace; anchors.fill: parent; horizontalAlignment: Text.AlignHCenter; text: r.plus ? M.sg(r.plus) : "–"; color: r.plus ? Theme.colorAccent : Theme.colorTextTertiary; font.weight: r.plus ? Font.DemiBold : Font.Normal }
                                    Row { visible: pb.ownRace; anchors.centerIn: parent; height: parent.height; spacing: 2
                                        Step { sign: "−"; tip: "Lower the race bonus for " + M.AB[r.modelData]; enabled: r.plus > -10; onHit: pb.set(d => d.custom.b[r.modelData]--) }
                                        Txt { width: 28; height: parent.height; horizontalAlignment: Text.AlignHCenter; text: M.sg(r.plus); color: r.plus ? Theme.colorAccent : Theme.colorTextTertiary; font.weight: Font.DemiBold }
                                        Step { sign: "+"; tip: "Raise the race bonus for " + M.AB[r.modelData]; enabled: r.plus < 10; onHit: pb.set(d => d.custom.b[r.modelData]++) } } }
                                Row { width: tab.cw * 1.2; height: parent.height
                                    Txt { width: parent.width / 2; height: parent.height; rightPadding: 5; horizontalAlignment: Text.AlignRight; text: r.base + r.plus; font { pixelSize: 18; weight: Font.Bold } }
                                    Txt { width: parent.width / 2; height: parent.height; leftPadding: 5; text: M.sg(Math.floor((r.base + r.plus - 10) / 2)); color: Theme.colorTextSecondary } } } } } }
                }
            }
        }
        Item {
            id: foot; x: 22; y: parent.height - height - 18; width: parent.width - 44; height: 34
            Btn { text: "Reset scores"; onHit: pb.set(d => { for (const k in d.base) d.base[k] = 0 }) }
            Row { anchors.right: parent.right; spacing: 8
                Txt { height: 32; color: pb.spare < 0 ? Theme.colorDanger : Theme.colorTextTertiary; font.pixelSize: 12; text: { pb.rev; const n = pb.d ? M.pbOpen(pb.d) : 0; return pb.spare < 0 ? "Too many points spent" : n ? "Pick " + n + " more bonus" + (n > 1 ? "es" : "") : "" } }
                Btn { text: "Cancel"; onHit: pb.hide() }
                Btn { kind: "primary"; text: "Apply"; tip: "Replaces the six ability scores"; enabled: pb.spare >= 0; onHit: pb.apply() } }
        }
    }
}

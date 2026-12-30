// Läuft in der Testfassung von nocta-sheets (NOCTA_SHEETS_TEST): liest eine .dnd ein, gibt alle Rechenwerte aus und bedient die App mit Maus und Tasten
import QtQuick
import QtTest
import "qrc:/qml"
import "qrc:/qml/Model.js" as M
import "qrc:/qml/Pdf.js" as Pdf
Item {
    id: host
    property var win
    parent: win ? win.contentItem : null
    // Der Testfall von Qt will seinen eigenen Starter; Maus, Tasten und Warten gibt es auch einzeln
    TestEvent { id: ev }
    TestResult { id: res }
    QtObject {
        id: t
        function wait(ms) { res.wait(ms) }
        function verify(x, why) { if (!x) throw new Error("verify: " + (why || "")) }
        function compare(a, b, why) { if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error("got " + JSON.stringify(a) + ", expected " + JSON.stringify(b) + (why ? " (" + why + ")" : "")) }
        function keyClick(k, mod) { if (typeof k === "string") ev.keyClickChar(k, mod || Qt.NoModifier, -1); else ev.keyClick(k, mod || Qt.NoModifier, -1) }
        function mouseClick(it, x, y, b, mod) { ev.mouseMove(it, x, y, -1, Qt.NoButton, Qt.NoModifier); res.wait(30); ev.mouseClick(it, x, y, b, mod, -1) }
        function mousePress(it, x, y) { ev.mousePress(it, x, y, Qt.LeftButton, Qt.NoModifier, -1) }
        function mouseMove(it, x, y) { ev.mouseMove(it, x, y, -1, Qt.LeftButton, Qt.NoModifier) }
        function mouseRelease(it, x, y) { ev.mouseRelease(it, x, y, Qt.LeftButton, Qt.NoModifier, -1) }
        function find(ok, it) { // tiefste sichtbare Übereinstimmung, vorn zuerst
            it = it || win.contentItem
            for (let i = it.children.length - 1; i >= 0; i--) { const c = it.children[i]; if (!c.visible) continue; const r = find(ok, c); if (r) return r }
            return ok(it) ? it : null
        }
        function btn(text, within) { const r = find(i => i.hit !== undefined && (i.text === text || i.tip === text), within); verify(r, "button " + text); return r }
        function field(path) { const r = find(i => i.path === path && i.input !== undefined); verify(r, "field " + path); return r }
        function toks(path) { const r = find(i => i.path === path && i.near !== undefined && i.busy !== undefined); verify(r, "toks " + path); return find(i => i.enter !== undefined && i.input !== undefined, r) }
        function seen(it) { if (Doc.page && Doc.page.flick && has(Doc.page.flick, it)) { const y = Doc.page.yOf(it), f = Doc.page.flick; f.contentY = Math.max(0, Math.min(f.most, y - f.height / 2)); wait(30) } }
        function has(a, b) { while (b) { if (b === a) return true; b = b.parent } return false }
        function click(it, mod, b) { seen(it); mouseClick(it, it.width / 2, it.height / 2, b || Qt.LeftButton, mod || Qt.NoModifier); wait(60) }
        function far(it, mod) { seen(it); mouseClick(it, it.width - 12, it.height / 2, Qt.LeftButton, mod || Qt.NoModifier); wait(60) } // rechts, neben dem Fenster mit der Liste
        function row(text) { const r = find(i => i.modelData && i.modelData.n === text && i.index !== undefined); verify(r, "row " + text); return r }
        function write(s) { for (const c of s) keyClick(c); wait(40) }
        function pop() { return find(i => i.shown === true && i.rows !== undefined) }
        function said() { const n = find(i => i.b !== undefined && i.show !== undefined && i.room !== undefined); return n ? n.children[1].children[0].text : "" }

        function values() {
            const o = {}, s = M.S(), put = (k, v) => o[k] = v
            for (const k in M.AB) { put("mod " + k, M.mod(k)); for (const n of M.SK[k]) put("skill " + n, M.skill(k, n)) }
            put("prof", M.prof()); put("dc", M.dc()); put("satk", M.satk()); put("passive", M.autoPassive()); put("hd", M.hdMax()); put("slots", M.L9.map(M.slots))
            put("own", M.owned().map(x => x.t + M.dmod(x.t))); put("toc", M.toc().map(x => x[0]))
            for (const l of ["atk", "cantrips", "spells"]) for (const e of s[l]) {
                const p = l + ".#" + e.id
                put(e.id, [M.hit(p), M.tot(p + ".dmg"), M.tot(p + ".dmg", 5), e.fx.map(M.fxT), e.bonus.concat(e.dmg).map(M.pn), M.costOf(e, l)])
            }
            for (const x of M.fols(s)) put("fol " + x.e.id, [M.folName(x.e), M.folTxt(x.p)])
            for (const l of M.LK) for (const e of s[l[0]]) put("badge " + e.id, M.badge(e.id) ? [M.badge(e.id).web, M.badge(e.id).src, M.badge(e.id).to.map(x => x.n)] : null)
            for (const l of s.links) put("name " + l.a + l.b, [l.n, M.nodeName(l.a), M.nodeName(l.b)])
            return o
        }
        function test_all() {
            const file = Qt.application.arguments[1]
            win.width = 1500; win.height = 950; wait(500)
            verify(Doc.open, "opened"); compare(M.C.name, "Curse of Strahd")
            console.log("VALUES " + JSON.stringify(values()))
            // jedes Feld zeigt seinen Wert, jeder Knoten eines Links ist im Bogen da
            M.ui.table = true; Doc.srev++; wait(200)
            for (const l of M.S().links) for (const n of [l.a, l.b]) { if (Doc.items[n]) continue; Doc.go(n); wait(150); verify(Doc.items[n] || Doc.items[n.slice(2).split(".")[0]], "node " + n) }
            M.ui.table = false; Doc.srev++
            // unverändert gespeichert
            Doc.saved = "x"; Doc.flush(); compare(Doc.saved, "Saved")

            // ---- tippen, rechnen, rückgängig ----
            click(field("name")); keyClick("a", Qt.ControlModifier); write("Zora"); compare(M.S().name, "Zora")
            keyClick("z", Qt.ControlModifier); compare(M.S().name, "Mira Ä. O’Neill"); keyClick("y", Qt.ControlModifier); compare(M.S().name, "Zora"); keyClick("z", Qt.ControlModifier); keyClick(Qt.Key_Escape)
            click(field("ab.str.score")); keyClick("a", Qt.ControlModifier); write("16"); compare(M.hit("atk.#at3"), "+7 to hit"); keyClick("z", Qt.ControlModifier); keyClick(Qt.Key_Escape)

            // ---- Einträge: neu, Vorschlag, löschen ----
            const n0 = M.S().vul.length, vul = Doc.page.sections.vul
            click(btn("+", vul)); wait(200); compare(M.S().vul.length, n0 + 1)
            write("col"); verify(pop(), "hints"); click(row("Cold")); compare(M.S().vul[n0].name, "Cold")
            keyClick(Qt.Key_Escape); click(btn("Delete", Doc.items[M.S().vul[n0].id].parent)); compare(M.S().vul.length, n0)

            // ---- Bausteine: „1d10 lvl 5“ + Enter, Rücktaste ----
            let e = M.S().atk[2], k = toks("atk.#at3.dmg")
            click(k); write("2d4 lvl 5"); keyClick(Qt.Key_Return); wait(80); compare(e.dmg.length, 4); compare(e.dmg[3].l, 5); compare(M.tot("atk.#at3.dmg"), "= 1d6 + 2d4")
            k = toks("atk.#at3.dmg"); verify(k.input.activeFocus, "stays in the field"); keyClick(Qt.Key_Backspace); wait(50); compare(M.S().atk[2].dmg.length, 3); keyClick(Qt.Key_Escape)
            k = toks("atk.#at3.fx"); click(k); write("prone on fail"); keyClick(Qt.Key_Return); wait(80); compare(M.fxT(M.S().atk[2].fx[0]), "Prone on fail"); keyClick(Qt.Key_Escape)

            // ---- Links: Kette, Klick auf einen Eintrag im Bogen, mit Strg mehrere, Website ----
            const links = M.S().links.length
            Doc.page.flick.contentY = 0; wait(50)
            win.linkMenu("f:speed", field("speed")); wait(100); compare(pop().mode, "link")
            const sense = Doc.items.se1; far(sense, Qt.ControlModifier); compare(M.S().links.length, links + 1); verify(pop(), "Ctrl keeps it open")
            far(Doc.items.se2); compare(M.S().links.length, links + 2); verify(!pop(), "closed"); verify(!Doc.link)
            compare(M.badge("f:speed").to.length, 2)
            win.linkMenu("f:race", field("race")); wait(100); write("example.org/dwarf"); keyClick(Qt.Key_Return); wait(50); compare(M.S().src.race, "example.org/dwarf"); verify(!pop())

            // ---- Eintrag auf Senses ziehen ----
            const c = Doc.items.rf2, s0 = M.S().senses.length; seen(Doc.items.rf2); Doc.page.flick.contentY = 60; wait(80)
            const from = c.mapToItem(win.contentItem, c.width - 60, 4), to = Doc.page.sections.senses.mapToItem(win.contentItem, 80, 40)
            mousePress(win.contentItem, from.x, from.y); mouseMove(win.contentItem, from.x + 5, from.y - 20); wait(30); verify(win.dragging, "drag"); mouseMove(win.contentItem, to.x, to.y + 60); wait(30); verify(win.dropOn, "over senses"); mouseRelease(win.contentItem, to.x, to.y + 60); wait(150)
            compare(M.S().senses.length, s0 + 1); compare(M.S().senses[s0].name, "Stonecunning")

            // ---- Schaden mit Resistenz, Concentration ----
            Doc.page.toSection("hp"); wait(400)
            const dmg = find(i => i.placeholder === "Amount" && i.input); click(dmg); write("9"); click(btn("Poison ½")); compare(M.dprev(), "9 → 4"); click(btn("Damage"))
            compare(M.S().hp.temp, "1"); compare(M.S().hp.cur, "31")

            // ---- Zug: Use, Slot wählen, überschreiben, Folgeaktion, End turn ----
            M.open("vollcamp1"); wait(300)
            const spell = Doc.items.sp3; click(btn("Use", spell.parent)); verify(pop(), "slots"); click(row("Level 1")); compare(M.S().used[1], 3); compare(M.S().turn.r, 1); compare(M.S().res[1].up, true, "Absorb Elements switches the resistance on")
            const hm = Doc.items.sp1; click(btn("Use", hm.parent)); click(pop() && find(i => i.modelData && /^Level 3/.test(i.modelData.n || ""))); wait(100)
            click(btn("Overwrite")); compare(M.S().spells[0].fol.l, 3); compare(M.S().turn.a, 2)
            const pill = find(i => i.edge !== undefined && i.modelData === "spells.#sp1"); verify(pill, "follow-up pill"); click(btn("Use", pill)); compare(M.S().turn.b, 1)
            click(btn("End concentration")); compare(M.S().conc, null); compare(M.S().spells[0].fol.up, false)
            const end = find(i => i.sure !== undefined); click(end); compare(M.S().turn.b, 1); click(end); compare(M.S().turn.b, 0)

            // ---- Notizen ----
            click(find(i => i.modelData && i.modelData[0] === "notes" && i.on !== undefined)); wait(300)
            click(find(i => i.modelData && i.modelData.id === "no1")); wait(300)
            const text = find(i => i.path === "text" && i.input); verify(text); click(text); keyClick(Qt.Key_End, Qt.ControlModifier); keyClick(Qt.Key_Return); write("abc"); verify(/abc$/.test(M.note().text))
            click(find(i => i.modelData && i.modelData.id === "no2")); wait(400); compare(M.S().name, "Brakk"); compare(field("name").value, "Brakk")
            const q = find(i => i.placeholder === "Search all notes" && i.input); click(q); write("moonstone"); wait(50); compare(M.noteHits().length, 2)
            click(find(i => i.modelData && i.modelData.id === "no2")); wait(400); compare(field("backstory").input.selectedText.toLowerCase(), "moonstone")

            // ---- Ausgabe ----
            win.home(); wait(200); const r = store.download("test", "dnd", "x"); verify(r.file)
            M.open("vollcamp1"); wait(100); const pdf = store.pdf(Pdf.make(), "Bogen"); verify(pdf.file, pdf.error)
            win.exportCamp("vollcamp1"); wait(100)
            console.log("DONE")
        }
    }
    Timer { id: start; running: true; interval: 1200; onTriggered: { try { t.test_all() } catch (e) { console.log("FAILED line " + e.lineNumber + ": " + e.message + "\n" + e.stack) } Qt.quit() } }
    Timer { running: true; interval: 60000; onTriggered: { console.log("TIMEOUT"); Qt.quit() } }
}

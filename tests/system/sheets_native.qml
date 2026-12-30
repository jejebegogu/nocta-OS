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
        function findHidden(ok, it) { it = it || win.contentItem; for (let i = 0; i < it.children.length; i++) { const r = findHidden(ok, it.children[i]); if (r) return r } return ok(it) ? it : null }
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
            k = toks("atk.#at3.fx"); click(k); write("ful"); compare(pop().rows.map(r => r.n), ["Total cover"]); click(row("Total cover")); wait(80); compare(M.S().atk[2].fx.map(M.fxT), ["Prone on fail", "Total cover"]); keyClick(Qt.Key_Escape); M.drop("atk.#at3.fx", 1)
            compare(["full", "Full cover on fail", "3/4", "1/2 cover", "half", "prone"].map(v => M.fxT(M.fxFrom(v).x)), ["Total cover", "Total cover on fail", "Three-quarters cover", "Half cover", "Half damage", "Prone"]); compare(M.fxHits("cover").length, 3)
            compare(["burnt", "on fire", "burned on fail", "Slowed", "bleed"].map(v => M.fxT(M.fxFrom(v).x)), ["Burning", "Burning", "Burning on fail", "Speed reduced", "Bleeding"])
            k = toks("atk.#at3.fx"); click(k); write("burnt"); compare(pop().rows.map(r => r.n), ["Burning"]); keyClick(Qt.Key_A, Qt.ControlModifier); write("Covered in moss"); keyClick(Qt.Key_Return); wait(80); compare(M.fxT(M.S().atk[2].fx[1]), "Covered in moss"); keyClick(Qt.Key_Escape); wait(50)
            k = toks("atk.#at3.fx"); click(k); write("moss"); compare(pop().rows.map(r => [r.n, r.s]), [["Covered in moss", "your own"]]); keyClick(Qt.Key_Escape); keyClick(Qt.Key_A, Qt.ControlModifier); keyClick(Qt.Key_Backspace); keyClick(Qt.Key_Escape); while (M.S().atk[2].fx.length > 1) M.drop("atk.#at3.fx", 1)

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
            mousePress(win.contentItem, from.x, from.y); mouseMove(win.contentItem, from.x + 5, from.y - 20); wait(30); verify(win.dragging, "drag"); mouseMove(win.contentItem, to.x, to.y + 60); wait(30); compare(win.dropTo, "senses"); mouseRelease(win.contentItem, to.x, to.y + 60); wait(150)
            compare(M.S().senses.length, s0 + 1); compare(M.S().senses[s0].name, "Stonecunning")

            // ---- Subclass features: Feld, Knopf und Ziehen verschieben, Links halten ----
            click(field("subclass")); write("Stone Sorcery"); keyClick(Qt.Key_Escape); compare(M.S().subclass, "Stone Sorcery")
            M.ch(s => s.links.push({ n: 77, a: "cf2", b: "sp3" })); const ln = JSON.stringify(M.badge("cf2")); if (!M.isOpen(M.byId("cf2"))) M.fold("clsF.#cf2"); wait(200); click(btn("Move to subclass", Doc.items.cf2.parent)); wait(150)
            compare([M.S().sclF.map(e => e.id), M.listOf("cf2"), JSON.stringify(M.badge("cf2")), M.kindOf("cf2")], [["cf2"], "sclF", ln, "Subclass feature"]); verify(M.attackFrom("").some(x => x.id === "cf2"))
            M.fold("sclF.#cf2"); wait(150); seen(Doc.items.cf2); const p0 = Doc.items.cf2.mapToItem(win.contentItem, Doc.items.cf2.width - 60, 4), p1 = Doc.page.sections.clsf.mapToItem(win.contentItem, 80, 40)
            mousePress(win.contentItem, p0.x, p0.y); mouseMove(win.contentItem, p0.x + 5, p0.y - 20); wait(30); mouseMove(win.contentItem, p1.x, p1.y); wait(30); compare(win.dropTo, "clsF"); mouseRelease(win.contentItem, p1.x, p1.y); wait(150); compare([M.listOf("cf2"), M.S().sclF.length], ["clsF", 0])
            M.ch(s => { s.links = s.links.filter(l => l.n !== 77); s.subclass = "" })
            // Dieselbe Resistance aus Class und Race zählt nur einmal
            { const r0 = M.copy(M.S().res); M.ch(s => s.res = ["Thunder", "thunder damage", "Thunder"].map((n, i) => ({ id: "dr" + i, name: n, link: "", txt: "", open: false }))); compare(M.dmod("Thunder"), "½"); M.ui.dt = "Thunder"; compare(M.taken(20), 10); M.ui.dt = ""; M.ch(s => s.res = r0) }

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

            // ---- Point Buy: Rasse mit freien Boni, eigene Rasse, eigene Kosten, ein Schritt zurück ----
            M.open("vollcamp1"); wait(200); Doc.page.flick.contentY = 0; wait(100)
            const before = JSON.stringify([M.S().ab, M.S().race, M.S().subrace, M.S().pb]), base = { str: 15, con: 14, wis: 15 }
            click(btn("Point buy")); const calc = find(i => i.ownRules !== undefined), left = () => +find(i => i.objectName === "pbLeft").text
            verify(calc, "calculator"); compare(left(), 27)
            for (const k in base) for (let n = 8; n < base[k]; n++) click(btn("Raise " + M.AB[k], calc))
            compare(left(), 2); click(btn("Raise Strength", calc)); compare(calc.d.base.str, 15, "not above 15")
            for (let n = 0; n < 4; n++) click(btn("Raise Dexterity", calc)); compare(calc.d.base.dex, 10, "not above the budget"); compare(left(), 0)
            click(find(i => i.objectName === "pbRace")); write("tortle"); compare(pop().rows.map(r => r.n), ["Tortle"]); click(row("Tortle")); compare(calc.d.race, "Tortle (Tortle Package)"); compare(M.pbBonus(calc.d).str, 2); click(btn("MotM", calc)); compare([btn("MotM", calc).on, btn("Tortle Package", calc).on], [true, false])
            const flow = i => find(x => x.index === i && x.spacing === 5, calc)
            compare(M.pbOpen(calc.d), 2); click(btn("Wisdom", flow(0))); click(btn("Constitution", flow(1))); compare(calc.d.pick, ["wis", "con"])
            click(btn("Constitution", flow(0))); compare(calc.d.pick, ["con", "wis"], "swapped"); click(btn("Wisdom", flow(0)))
            // verschieben, dahinter weiterarbeiten
            const grip = find(i => i.objectName === "pbGrip"), x0 = calc.x, y0 = calc.y; mousePress(grip, 200, 20); mouseMove(grip, 150, 25); wait(20); mouseMove(grip, 150, 25); wait(20); mouseRelease(grip, 200, 20); verify(calc.x < x0 - 40, "moved " + x0 + " to " + calc.x)
            calc.spot = Qt.point(5000, 5000); wait(20); verify(calc.x + calc.width <= win.width && calc.y + calc.height <= win.height, "stays inside")
            const fy = Doc.page.flick.contentY; click(field("name")); keyClick("a", Qt.ControlModifier); write("Shell"); compare(M.S().name, "Shell"); win.tab("notes"); wait(150); verify(!calc.visible, "belongs to its sheet"); win.tab("sheet"); wait(400); verify(calc.visible); compare(calc.d.base.str, 15); keyClick("z", Qt.ControlModifier); verify(M.S().name !== "Shell")
            if (!calc.names) click(find(i => /Also fill in race/.test(i.text || "") && i.hit, calc))
            click(btn("Apply", calc)); verify(!calc.visible)
            compare(Object.keys(M.AB).map(k => M.S().ab[k].score), ["15", "10", "15", "8", "17", "8"]); compare([M.S().race, M.S().subrace], ["Tortle", ""]); compare(field("ab.wis.score").value, "17")
            keyClick("z", Qt.ControlModifier); compare(JSON.stringify([M.S().ab, M.S().race, M.S().subrace, M.S().pb]), before); keyClick("y", Qt.ControlModifier)
            click(btn("Point buy")); compare(calc.d.pick, ["wis", "con"], "remembered"); compare(calc.names, true)
            click(btn("Custom cost", calc)); const num = l => find(i => i.done && i.value !== undefined, find(i => i.label === l, calc))
            click(num("Highest score")); keyClick("a", Qt.ControlModifier); write("18"); keyClick(Qt.Key_Return); wait(50); compare(calc.d.rules.cost[18], 19)
            click(num("Points")); keyClick("a", Qt.ControlModifier); write("20"); compare(calc.spare, -7); compare(btn("Apply", calc).enabled, false)
            keyClick("a", Qt.ControlModifier); write("40"); keyClick(Qt.Key_Return); wait(50); click(find(i => i.objectName === "pbCost16")); keyClick("a", Qt.ControlModifier); write("10"); keyClick(Qt.Key_Return); wait(50); compare(left(), 13)
            click(btn("Raise Strength", calc)); compare(calc.d.base.str, 16); compare(left(), 12)
            click(find(i => i.objectName === "pbRace")); click(row("Custom race…")); click(find(i => i.placeholder === "Name of your race")); write("Turtle"); keyClick(Qt.Key_Return)
            compare([calc.d.custom.b.wis, calc.d.custom.b.con], [2, 1], "starts with the race before"); click(btn("Lower the race bonus for Constitution", calc)); click(btn("Lower the race bonus for Charisma", calc))
            calc.names = true; click(btn("Apply", calc)); compare([M.S().ab.str.score, M.S().ab.wis.score, M.S().ab.cha.score, M.S().race, M.S().pb.mode], ["16", "17", "7", "Turtle", "custom"])
            click(btn("Point buy")); click(btn("Standard cost", calc)); compare(calc.d.base.str, 15); compare(calc.d.rules.cost[16], 10, "own rules stay"); keyClick(Qt.Key_Escape); verify(!calc.visible); compare(M.S().pb.mode, "custom")
            click(btn("Point buy")); calc.spot = Qt.point(700, 100); wait(50)
            // Untermenü: überfahren, klicken; Tasten; Suche nach Subrace und Buch
            const races = () => find(i => i.objectName === "pbRace"), fly = t => find(i => i.row && i.row.n === t && i.over !== undefined)
            click(races()); write("dwarf"); wait(50); const dw = fly("Dwarf"); compare(pop().rows.length, 1); ev.mouseMove(dw, 40, 10, -1, Qt.NoButton, Qt.NoModifier); wait(200); verify(fly("Hill"), "submenu"); verify(fly("Duergar")); click(fly("Hill")); compare(calc.d.race, "Dwarf, Hill (PHB)"); compare(M.pbNames(calc.d), ["Dwarf", "Hill"]); verify(!pop())
            click(races()); write("elf"); keyClick(Qt.Key_Down); keyClick(Qt.Key_Return); wait(50); compare(pop().sub, 0); keyClick(Qt.Key_Down); compare(pop().sub, 1); const want = pop().subs[1].r; keyClick(Qt.Key_Return); compare(calc.d.race, want)
            click(races()); write("hill"); compare(pop().rows.map(r => r.n).indexOf("Dwarf · Hill") >= 0, true); keyClick(Qt.Key_Escape); wait(30)
            click(races()); write("tortle motm"); compare(pop().rows.map(r => r.r), ["Tortle (MotM)"]); keyClick(Qt.Key_Escape); wait(30)
            compare(M.TREE.reduce((a, g) => a + g.subs.reduce((b, u) => b + u.all.length, 0), 0), M.RACES.length)
            click(races()); const old = M.S().ab.str.score
            for (const r of M.RACES) { const d = M.pbDraft({}); M.pbSetRace(d, M.raceId(r)); d.pick = M.pbFree(d).map((v, i) => Object.keys(M.AB).filter(k => !r.b[k])[i]); const b = M.pbBonus(d); compare(Object.keys(b).reduce((a, k) => a + b[k], 0), Object.keys(r.b).reduce((a, k) => a + r.b[k], 0) + M.pbFree(d).reduce((a, v) => a + v, 0), r.n) }
            keyClick(Qt.Key_Escape); wait(30); verify(calc.visible); keyClick(Qt.Key_Escape); wait(50); verify(!calc.visible, "Esc closes list, then calculator"); compare(M.S().ab.str.score, old)

            // ---- Formeln: tippen, Vorschlag, Ergebnis, Fehler, Kreis; Hover sagt, woher ein Wert kommt ----
            M.ch(s => { s.ab.str.score = "17"; s.ab.wis.score = "14"; s.castAb = "wis"; s.prof = ""; s.level = "9"; s.dc = s.satk = ""; s.focus = "" }); wait(80)
            const set = (p, v) => { M.ch(() => M.setp(p, v)); return M.calc(p) }, why = () => find(i => i.objectName === "why")
            click(field("dc")); write("8+prof+stren"); verify(pop(), "suggestions"); keyClick(Qt.Key_Down); keyClick(Qt.Key_Return); wait(50); compare(M.S().dc, "8+prof+str"); keyClick(Qt.Key_Return); wait(50)
            compare(M.dc(), 15); verify(field("dc").covered); compare(M.shown("dc"), "15"); compare(M.calc("dc").rows.map(r => [r.n, r.v, r.s]), [["Base", "8", ""], ["Proficiency", "+4", "level 9"], ["STR", "+3", "Strength 17"]])
            M.ch(s => s.ab.str.score = "20"); compare(M.dc(), 17); M.ch(s => s.ab.str.score = "17")
            ev.mouseMove(field("dc"), 30, 30, -1, Qt.NoButton, Qt.NoModifier); wait(450); verify(why() && why().visible, "hover"); compare(why().rows.map(r => r.n + " " + r.v), ["Base 8", "Proficiency +4", "STR +3"])
            for (const x of [["8 + proficiency + strength", 15], ["(str+wis)*2", 10], ["max(str, wis)+10", 13], ["min(1,2)", 1], ["level/2", 4], ["str score - 10", 7], ["8+Prof+STR save", 15 + (M.S().ab.str.save ? 4 : 0)], ["-str", -3], ["dc+1", 8 + 4 + 2 + 1], ["2×prof−1", 7], ["1,5*2", 3]]) { const c = set("dc", x[0]); compare([c.err, c.v], ["", x[1]], x[0]) }
            for (const x of [["8+", "Unfinished"], ["8+foo", "Unknown: foo"], ["(8", "Unfinished"], ["8/0", "Division by zero"], ["8 8", "Unfinished"]]) { const c = set("dc", x[0]); compare([c.err, c.v], [x[1], 14], x[0]) }
            set("dc", "satk+1"); set("satk", "dc+1"); compare([M.calc("dc").err, M.calc("satk").err, M.dc(), M.satk()], ["Refers to itself in a circle", "Refers to itself in a circle", 14, 6]); compare(M.calc("maxPrep").err, ""); set("maxPrep", "dc"); compare([M.calc("maxPrep").err, M.val("maxPrep")], ["", 14])
            set("ab.str.score", "str score+1"); verify(M.calc("ab.str.score").err); set("ab.str.score", "17")
            for (const x of [["30 ft", true, 30], ["16/18", true, 16], ["10-20", true, 10], ["30+10", false, 40], ["level-1", false, 8]]) { const c = set("speed", x[0]); compare([!!c.text, c.v], [x[1], x[2]], x[0]) }
            set("dc", "8+prof+str"); set("satk", "str+prof"); set("hp.max", "10+con*level"); compare(M.val("hp.max"), 10 + M.mod("con") * 9); M.rest("long"); compare(M.S().hp.cur, String(10 + M.mod("con") * 9)); set("initM", "wis"); compare(M.init(), M.mod("dex") + 2)

            // ---- Spell attack bonus und Save DC an Spells, überschreibbar ----
            const sid = M.add("cantrips", "spell0"), sp = "cantrips.#" + sid; M.setRoll(sp, "atk"); compare([M.at(sp).bonus, M.hit(sp)], [[{ k: "satk" }], "+7 to hit"]); M.setRoll(sp, "save"); compare(M.tot(sp + ".bonus"), "= DC 15")
            M.setRoll(sp, "atk"); M.push(sp + ".bonus", { k: "flat", v: "1" }); compare(M.hit(sp), "+8 to hit"); compare(M.whyTot(sp + ".bonus").rows[0], { n: "Spell attack", v: "+7", s: "STR +3, Proficiency +4" }); M.setRoll(sp, "save"); compare(M.at(sp).bonus.length, 2, "own parts stay")

            // ---- Class Feature als Attacke, Schaden, der nur manchmal zählt ----
            M.ch(s => { s.clsF.push(Object.assign(M.ENTRY.feat(), { id: "cfstone", name: "Stone Fist", open: false })) })
            const aid = M.add("atk", "atk"), ap = "atk.#" + aid; wait(150); click(field(ap + ".name")); write("Stone"); wait(50); click(row("Stone Fist")); compare(M.at(ap).name, "Stone Fist"); verify(M.linkBetween(aid, "cfstone"), "linked to the class feature")
            M.push(ap + ".dmg", { k: "dice", v: "1d10" }); wait(80); click(btn("+ situational damage", Doc.items[aid].parent)); let sk = toks(ap + ".sit.0.dmg"); click(sk); write("1d6"); keyClick(Qt.Key_Return); wait(60); keyClick(Qt.Key_Escape); click(field(ap + ".sit.0.n")); write("target is prone"); keyClick(Qt.Key_Escape)
            compare(M.tot(ap + ".dmg"), "= 1d10"); M.fold(ap); wait(150); click(btn("+1d6 target is prone")); compare(M.tot(ap + ".dmg"), "= 1d10 + 1d6"); compare(M.whyTot(ap + ".dmg").rows.map(r => r.n + " " + r.v), ["Dice 1d10", "target is prone 1d6"])
            click(btn("Use", Doc.items[aid].parent)); compare(M.at(ap).sit[0].up, false, "off after Use"); compare(M.tot(ap + ".dmg"), "= 1d10"); M.sitToggle(ap, 0); M.endTurn(); compare(M.at(ap).sit[0].up, false)
            // Angriff und Rettungswurf zugleich, beide nur manchmal; Reichweite
            M.fold(ap); wait(150); const ent = () => Doc.items[aid].parent; click(btn("Saving throw", ent())); compare(M.at(ap).roll, "both"); click(btn("CON", ent())); let dk = toks(ap + ".dc"); click(dk); write("14"); keyClick(Qt.Key_Return); wait(60); keyClick(Qt.Key_Escape)
            M.push(ap + ".bonus", { k: "flat", v: "7" }); compare(M.hit(ap), "+7 to hit · CON save, DC 14"); M.whenToggle(ap, "save"); wait(80); click(field(ap + ".when.save")); write("it is prone"); keyClick(Qt.Key_Escape); M.whenToggle(ap, "atk"); compare(M.hit(ap), "+7 to hit (situational) · CON save, DC 14 when it is prone")
            compare(M.whyTot(ap + ".dc").v, "DC 14"); click(field(ap + ".range")); wait(40); click(row("80/320 ft")); compare(M.at(ap).range, "80/320 ft"); M.fold(ap); wait(120); verify(find(i => /80\/320 ft/.test(i.text || "") && i.paintedWidth !== undefined, ent()), "range in the short line"); M.fold(ap); wait(120)
            click(btn("Attack roll", ent())); compare([M.at(ap).roll, M.at(ap).bonus, M.at(ap).dc, Object.keys(M.at(ap).when)], ["save", [{ k: "flat", v: "14" }], undefined, ["save"]]); click(btn("Attack roll", ent())); compare(M.at(ap).roll, "both"); click(btn("Saving throw", ent())); compare(M.at(ap).roll, "atk")
            M.setRoll(sp, "atk"); M.ch(() => M.at(sp).bonus = [{ k: "satk" }]); M.toggleRoll(sp, "save"); compare(M.hit(sp), "+7 to hit · save, DC 15")
            // Magisch oder nicht: Vorgabe, Umschalten per Klick, Verknüpfen übernimmt, Entfernen räumt auf
            M.typeToggle(ap, "Slashing"); wait(100); compare(M.tyNames(ap), ["Slashing"]); click(find(i => i.text === "Slashing · nonmagical", ent())); compare([M.at(ap).mag, M.tyNames(ap)], [{ Slashing: true }, ["magical slashing"]]); wait(80); verify(find(i => i.text === "Slashing · magical", ent()))
            M.typeToggle(sp, "Fire"); M.typeToggle(sp, "Cold"); compare(M.tyNames(sp), ["Fire", "Cold"]); M.magToggle(sp, "Cold"); compare(M.tyNames(sp), ["Fire", "nonmagical cold"]); M.folAdd(sp); M.typeToggle(sp + ".fol", "Acid"); compare(M.tyNames(sp + ".fol"), ["Acid"]); M.magToggle(sp + ".fol", "Acid"); compare(M.at(sp).fol.mag, { Acid: false })
            M.ch(() => M.at(sp).name = "Frostfire"); const mid = M.add("atk", "atk"); M.takeAttack(mid, M.attackFrom(mid).find(x => x.id === sid)); compare([M.at("atk.#" + mid).mag, M.tyNames("atk.#" + mid)], [{ Fire: true }, ["magical fire", "Cold"]]); M.remove("atk", mid); M.folRemove(sp)
            M.typeToggle(ap, "Slashing"); compare([M.at(ap).types, M.at(ap).mag], [[], {}]); wait(80)
            // Extra Attack: Die Action geht nur beim ersten Angriff weg; Zauber und mit Zaubern verknüpfte Attacken zählen nicht
            { const k = M.add("atk", "atk"), q = "atk.#" + k, use = () => Doc.items[k].parent; M.setp(q + ".name", "Club"); M.endTurn(); click(field("apa")); write("1+1"); keyClick(Qt.Key_Escape); wait(80); compare([M.S().apa, M.val("apa")], ["1+1", 2])
            click(btn("Use", use())); compare([M.S().turn.a, M.S().turn.xa], [1, 1]); wait(80); click(btn("Use · 1 left", use())); compare([M.S().turn.a, M.S().turn.xa], [1, 0]); wait(80); click(btn("Use", use())); compare([M.S().turn.a, M.S().turn.xa], [1, 0], "nothing left")
            M.endTurn(); M.useEntry(q); compare(M.S().turn.xa, 1); M.endTurn(); compare(M.S().turn.xa, 0); M.ch(s => s.links.push({ n: 78, a: k, b: sid })); M.useEntry(q); compare([M.S().turn.a, M.S().turn.xa], [1, 0], "spell attack")
            { const was = M.copy(M.S().links); M.ch(s => { s.links = s.links.filter(l => l.a !== k); s.links.push({ n: 79, a: k, b: "cfstone" }, { n: 80, a: k, b: "sp1" }) }); compare(M.spellOf(M.byId(k)), null, "extra spell on a weapon"); M.ch(s => M.byId(k).name = "Heat Metal"); compare(M.spellOf(M.byId(k)).id, "sp1", "same name"); M.ch(s => { s.links = was; M.byId(k).name = "Club" }); wait(80) }
            // Mit einem Zauber verknüpft: Grad sichtbar, Use wählt und verbraucht den Slot, Cantrip keinen
            verify(find(i => i.text === "Cantrip" && i.closable !== undefined, use()), "cantrip tag"); compare(M.entries().find(x => x.id === "sp1").s, "2nd level spell")
            { const j = M.add("atk", "atk"), jp = "atk.#" + j, z = M.newSpell(1); z.id = "etrem"; z.name = "Earth Tremor"; z.dmg = [{ k: "dice", v: "1d6" }, { k: "dice", v: "1d6", per: true }]; M.ch(s => { s.spells.push(z); s.conc = null; s.used[1] = 0; s.used[2] = 0 }); M.takeAttack(j, M.attackFrom(j).find(x => x.id === "etrem")); M.endTurn(); wait(150)
              verify(find(i => i.text === "1st level spell" && i.closable !== undefined, Doc.items[j].parent), "level tag"); click(btn("Use", Doc.items[j].parent)); verify(pop() && row("Level 1 · 1d6") && row("Level 2 · 2d6"), "slots"); compare(M.S().turn.a, 0); click(row("Level 2 · 2d6")); compare([M.S().used[1], M.S().used[2], M.S().turn.a, M.S().turn.xa], [0, 1, 1, 0])
              compare([M.at(jp).dmg.length, M.tot(jp + ".dmg"), M.tot(jp + ".dmg", 3), M.lvl()], [2, "= 1d6", "= 3d6", 9], "each lvl counts the slot, not the character level"); M.ch(s => s.links = s.links.filter(l => l.a !== j)); compare(M.tot(jp + ".dmg"), "= 9d6")
              M.remove("atk", j); M.remove("spells", "etrem"); wait(80) }
            M.ch(s => { s.links = s.links.filter(l => l.n !== 78); s.apa = ""; M.at(q).act = "b" }); M.endTurn(); M.useEntry(q); compare([M.S().turn.b, M.S().turn.xa, M.val("apa")], [1, 0, 1]); M.endTurn(); M.remove("atk", k); wait(80) }
            M.sitAdd(ap); M.ch(s => s.src[aid + ".sit.1.dmg"] = "example.org"); M.sitRemove(ap, 0); compare([M.at(ap).sit.length, M.S().src[aid + ".sit.0.dmg"]], [1, "example.org"])
            for (const l of M.S().links) for (const n of [[l.b, l.a], [l.a, l.b]]) { const w = M.whyLink(l.n, n[0], n[1]); verify(w.t.indexOf(l.n + " · ") === 0 && !/undefined|NaN/.test(JSON.stringify(w)), JSON.stringify(w)); verify(!/undefined|NaN/.test(JSON.stringify(M.whyLink(l.n, l.b, "")))) }
            for (const k in M.AB) { for (const n of M.SK[k].concat([""])) compare(M.whySkill(k, n).rows.reduce((a, r) => a + M.N(r.v), 0), n ? M.skill(k, n) : M.save(k)) }
            wait(100)

            // ---- Suche: Treffer zählen, vor und zurück, zugeklappter Eintrag, Notiz ----
            const fnd = findHidden(i => i.marks !== undefined && i.hits !== undefined), count = () => find(i => i.objectName === "findCount").text
            Doc.page.flick.contentY = 0; M.ch(s => { s.pTool = "Mason's Tools, Smith's Tools"; s.raceF[0].txt = "xyzzy hides here"; s.raceF[0].open = false }); wait(150)
            keyClick("f", Qt.ControlModifier); wait(50); verify(fnd.visible); write("smith's tools"); wait(200); compare(count(), "1/1"); compare(fnd.hits[0].it.text.substr(fnd.hits[0].a, 13), "Smith's Tools"); verify(fnd.marks.length === 1 && fnd.marks[0].width > 60, "one mark: " + fnd.marks.map(m => [m.x, m.y, m.width, m.height, m.t]))
            keyClick("a", Qt.ControlModifier); write("tools"); wait(250); const n = fnd.hits.length; verify(n >= 3, "tools " + n); const first = fnd.at
            keyClick(Qt.Key_Return); wait(50); compare(fnd.at, (first + 1) % n); keyClick(Qt.Key_Return, Qt.ShiftModifier); wait(50); compare(fnd.at, first); click(btn("Previous (Shift+Enter)")); compare(fnd.at, (first + n - 1) % n); keyClick(Qt.Key_F3); wait(400); compare(fnd.at, first)
            for (let i = 0; i < n; i++) { keyClick(Qt.Key_F3); wait(350); const m = fnd.marks.find(m => m.now), y = m.mapToItem(win.contentItem, 0, 0).y; verify(y > 53 && y < win.height - 20, "hit " + fnd.at + " on screen, y " + y) }
            keyClick("a", Qt.ControlModifier); write("xyzzy"); wait(500); compare(count(), "1/1"); verify(M.S().raceF[0].open, "opened"); verify(fnd.marks.length === 1 && fnd.hits[0].it)
            keyClick("a", Qt.ControlModifier); write("qqqq"); wait(200); compare(count(), "0/0"); keyClick(Qt.Key_Escape); verify(!fnd.visible); compare(fnd.marks.length, 0)
            win.tab("notes"); wait(200); click(find(i => i.modelData && i.modelData.id === "no1")); wait(300); M.ui.prev = true; Doc.srev++; wait(300)
            keyClick("f", Qt.ControlModifier); keyClick("a", Qt.ControlModifier); write("moonstone"); wait(300); verify(fnd.hits.length > 0 && fnd.marks.length > 0, "note in reading view"); keyClick(Qt.Key_Escape); M.ui.prev = false; Doc.srev++

            // ---- Ausgabe ----
            win.home(); wait(200); const r = store.write(store.target("test", "dnd"), "x"); verify(r.file); verify(store.write("/gibt/es/nicht.dnd", "x").error)
            M.open("vollcamp1"); wait(100); const pdf = store.pdf(Pdf.make(), store.target("Bogen", "pdf")); verify(pdf.file, pdf.error); verify(!pdf.note, pdf.note)
            // Bild als Letztes auf der Seite, danach kein Link: So brach der Export beim Nutzer ab
            { const im = store.imageUrl(M.S().portrait); verify(im); const q = store.pdf({ title: "x", head: "x", cards: [{ title: "Bild", rows: [], img: im }], ends: [1, 2].map(i => ({ title: "T" + i, rows: [{ text: true, h: "Wort ".repeat(3000) + "<a href=\"https://example.org\">x</a>" }] })) }, store.target("Bild", "pdf")); verify(q.file && !q.note, q.error || q.note) }
            win.exportCamp("vollcamp1"); for (let i = 0; i < 40 && win.placing; i++) wait(50); verify(!win.placing, "saved"); win.exportPdf(); for (let i = 0; i < 40 && win.placing; i++) wait(50); wait(900)
            console.log("DONE")
        }
    }
    Timer { id: start; running: true; interval: 1200; onTriggered: { try { t.test_all() } catch (e) { console.log("FAILED line " + e.lineNumber + ": " + e.message + "\n" + e.stack) } Qt.quit() } }
    Timer { running: true; interval: 60000; onTriggered: { console.log("TIMEOUT"); Qt.quit() } }
}

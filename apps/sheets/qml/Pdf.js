// Der Bogen als helles A4-Dokument: vorn kompakt in drei Spalten, lange Texte hinten. Hier entsteht nur, was wo steht;
// pdf.cpp setzt es und macht aus jedem Link einen echten. Adressen: "#n3" ein Knoten, "#t…" sein Text, "#b…" zurück, "#l2" die Linkliste.
.import "Model.js" as M

function make() {
    const s = M.S(), C = M.C, ids = {}, placed = {}, texts = []
    let last = 0
    const esc = M.esc, key = n => ids[n] || (ids[n] = "n" + last++)
    const id = n => { if (placed[n]) return ""; placed[n] = true; return "<a name=\"" + key(n) + "\"></a>" }
    const to = n => "#@" + key(n) + "@"
    const pill = (kind, href, t) => " <a class=\"" + kind + "\" title=\"" + kind + "\" href=\"" + href + "\">&nbsp;" + t + "&nbsp;</a>"
    const nums = n => {
        const src = s.links.filter(l => l.b === n)
        return (src.length ? pill("src", src.length > 1 ? "#l" + src[0].n : to(src[0].a), src[0].n) : "") + s.links.filter(l => l.a === n).map(l => pill("num", to(l.b), l.n)).join("")
    }
    const web = n => M.url(M.getWeb(n)), site = (n, h) => web(n) ? "<a class=\"w\" href=\"" + esc(web(n)) + "\">" + h + "</a>" : h
    const text = t => esc(t.trim()).replace(/\n/g, "<br>")
    const has = n => !!M.getWeb(n) || s.links.some(l => l.a === n || l.b === n)
    const later = (n, title, t) => { texts.push({ n: n, title: title, t: t }); return "<a name=\"b" + key(n) + "\"></a>" + pill("more", "#t" + key(n), "text ↓") }
    const kind = n => n.indexOf("f:") ? M.kindOf(n) : ""

    const cards = []
    const card = (title, rows, img) => { rows = rows.filter(r => r && r.h); if (rows.length || img) cards.push({ title: "<span class=\"h2\">" + title + "</span>", rows: rows, img: img || "" }) }
    const line = (n, label, v) => ({ h: "<table width=\"100%\" cellspacing=\"0\" cellpadding=\"0\"><tr><td class=\"l\">" + (n ? id(n) : "") + label + "</td><td align=\"right\"><b>" + (n ? site(n, v) : v) + "</b>" + (n ? nums(n) : "") + "</td></tr></table>" })
    const val = (label, p, auto) => {
        const n = "f:" + p, x = M.isCalc(p) ? M.shown(p) : M.at(p), v = String(x === undefined || x === null ? "" : x) || String(auto === undefined || auto === null ? "" : auto)
        return v || has(n) ? line(n, label, esc(v || "–")) : null
    }
    const area = (title, p, inner) => {
        const n = "f:" + p, t = String(M.at(p) || "").trim()
        if (!t && !has(n)) return inner ? null : undefined
        const long = t.length > 220
        const r = { h: (inner ? "<b>" + title + "</b><br>" : "") + id(n) + site(n, long ? esc(t.slice(0, 150).trim()) + " …" : text(t) || "Source") + (long ? later(n, title, t) : "") + nums(n) }
        if (inner) return r
        card(title, [r])
    }
    const parts = (e, l) => {
        const p = l + ".#" + e.id, o = [], sub = (k, v) => { const n = "f:" + e.id + "." + k; if (v || has(n)) o.push(id(n) + site(n, esc(v || "–")) + nums(n)) }
        if (l === "atk" || l === "spells" || l === "cantrips") {
            if (l !== "atk") { sub("time", e.time); sub("range", e.range); sub("vsm", M.spComp(e)); sub("dur", M.spDur(e)) }
            else sub("range", e.range)
            sub("bonus", M.hit(p)); if (has("f:" + e.id + ".dc")) sub("dc", "save DC source")
            const lv = e.dmg.filter(x => x.l || x.per)
            sub("dmg", e.dmg.length ? M.totBase(p + ".dmg").replace(/^= ?/, "") + " damage" + (lv.length ? " (" + lv.map(x => x.per ? M.pn(x).replace("each lvl", M.bySlot(e) ? "per slot level above" : "per level") : "lvl " + x.l + ": " + M.pn0(x)).join(", ") + ")" : "") : "")
            for (let i = 0; i < (e.sit || []).length; i++) sub("sit." + i + ".dmg", M.sitTxt(p, i).replace(/^(\+\S+(?: [+−] \S+)*) /, "$1 when "))
            sub("types", M.tyNames(p).join(", ")); sub("fx", e.fx.map(M.fxT).join(", "))
            if (e.prep) o.push("prepared")
            if (e.conc && l === "atk") o.push("concentration")
        }
        if (!("mat" in e) && M.costOf(e, l)) o.push(M.TN[M.costOf(e, l)].toLowerCase())
        if (e.on) o.push(esc(e.on))
        if (e.fol) {
            o.push(esc("then " + (e.fol.k ? M.TN[e.fol.k].toLowerCase() : "free") + ": " + M.folName(e) + (M.folTxt(p) ? ", " + M.folTxt(p) : "")))
            for (const k of ["name", "dmg", "types", "l"]) if (has("f:" + e.id + ".fol." + k)) sub("fol." + k, "follow-up source")
        }
        if (e.cond) o.push(esc((M.condName(e) ? "while " + M.condName(e) : "by hand") + (e.up ? " (on)" : " (off)")))
        for (const x of [["amount", "Amount"], ["worth", "Worth"], ["weight", "Weight"]]) sub(x[0], e[x[0]] ? x[1] + " " + e[x[0]] : "")
        if (e.att) o.push("attuned")
        if (l === "resources") sub("max", M.N(e.used) + " of " + (e.max ? M.val("resources.#" + e.id + ".max") : "–") + " used")
        return o.length ? "<br><span class=\"p\">" + o.join(" · ") + "</span>" : ""
    }
    const entry = (e, l) => {
        const t = (e.txt || "").trim(), n = "f:" + e.id + ".txt", name = e.name || (e.link ? "Source" : "")
        if (!name && !t) return null
        const short = t.length < 81 && t.indexOf("\n") < 0
        return { line: true, h: id(e.id) + "<b>" + site(e.id, esc(name || "Unnamed")) + "</b>" + nums(e.id) + (t && !short ? later(e.id, name || "Unnamed", t) : "") + (has(n) ? " " + id(n) + site(n, "text source") + nums(n) : "") + parts(e, l) + (t && short ? "<br><span class=\"p\">" + esc(t) + "</span>" : "") }
    }
    const list = (title, l, f) => card(title, s[l].filter(f || (() => true)).map(e => entry(e, l)))
    const node = (n, h) => id(n) + site(n, h) + nums(n)

    // ---- Karten in Reihenfolge ----
    const sum = k => M.mod(k) + (s.ab[k].save ? M.prof() : 0)
    const abilities = Object.keys(M.AB).map(k => {
        const r = [["f:ab." + k + ".save", "Saving throws", sum(k), s.ab[k].save ? 1 : 0]].concat(M.SK[k].map(n => ["f:skills." + n, n, M.skill(k, n), s.skills[n] || 0]))
        return { line: true, h: "<table width=\"100%\" cellspacing=\"0\" cellpadding=\"0\"><tr><td width=\"34\" rowspan=\"" + (r.length + 1) + "\" align=\"center\" bgcolor=\"" + (s.castAb === k ? "#dff3f0" : "#f0f5f6") + "\"><span class=\"p\">" + esc(s.ab[k].score) + "</span><br><span class=\"mod\">" + M.sg(M.mod(k)) + "</span></td><td colspan=\"3\" class=\"pad\"><b>" + node("f:ab." + k + ".score", M.AB[k]) + "</b>" + (s.castAb === k ? " <span class=\"t\">spellcasting</span>" : "") + "</td></tr>" +
            r.map(x => "<tr><td width=\"21\" class=\"t pad\">" + (x[3] > 1 ? "●●" : x[3] ? "●" : "○") + "</td><td width=\"20\" align=\"right\"><b class=\"p\">" + M.sg(x[2]) + "</b></td><td class=\"p\">&nbsp;" + node(x[0], x[1]) + "</td></tr>").join("") + "</table>" }
    })
    card(node("f:prof", "Skills + abilities"), [line("", "Proficiency bonus", M.sg(M.prof()))].concat(abilities, [val("Passive perception", "passive", M.autoPassive())]))
    card("Armor class", s.ac.filter(e => e.v !== "" || has("f:" + e.id + ".v")).map(e => line("f:" + e.id + ".v", esc(e.n || "Armor"), esc(M.shown("ac.#" + e.id + ".v") || "–"))))
    card("Combat", [line("f:init", "Initiative", M.sg(M.init())), val("Initiative extra", "initM"), val("Speed", "speed")])
    const saves = k => [1, 2, 3].map(i => s.ds[k] >= i ? "●" : "○").join("")
    card("Hit points", [val("Current", "hp.cur"), val("Max", "hp.max"), val("Temp", "hp.temp"), val("Hit dice per level", "hd.die"), val("Hit dice (max)", "hd.max", M.hdMax()), M.N(s.hd.used) || has("f:hd.used") ? val("Hit dice (used)", "hd.used") : null, line("", "Death saves", saves("s") + " &nbsp; Fails " + saves("f"))])
    list("Resistances", "res"); list("Vulnerabilities", "vul"); list("Immunities", "imm"); list("Advantages", "adv"); list("Disadvantages", "dis")
    list("Senses", "senses"); list("Race features", "raceF"); list("Subrace features", "subF"); list("Class features", "clsF"); list("Subclass features", "sclF")
    if (s.apa || has("f:apa")) card("Attacks per action", [val("Attacks per action", "apa", M.val("apa"))]); list("Attacks", "atk"); area("Other attacks", "otherAtk")
    card("Rests", [area("Short rest", "rest.short", 1), area("Long rest", "rest.long", 1)])
    card("Proficiencies", [area("Tools", "pTool", 1), area("Weapons", "pWeapon", 1), area("Armor", "pArmor", 1), area("Languages", "lang", 1)])
    const max = M.L9.filter(n => M.slots(n) || has("f:used." + n)), cells = (tag, f) => max.map(n => "<" + tag + " align=\"center\">" + f(n) + "</" + tag + ">").join("")
    const table = h => "<table width=\"100%\" cellspacing=\"1\" cellpadding=\"2\" bgcolor=\"#d5dfe2\">" + h.replace(/<(td|th)([^>]*)>(.*?)<\/\1>/g, (m, t, a, x) => "<" + t + a + (x.indexOf("title=") < 0 ? " bgcolor=\"#fbfdfd\"" : "") + ">" + x + "</" + t + ">") + "</table>"
    if (s.castAb || s.spells.length || s.cantrips.length) card("Spellcasting", [line("f:castAb", "Ability", M.AB[s.castAb] || "–"), val("Spellcasting focus", "focus"), val("Spell save DC", "dc", M.autoDc()), val("Spell attack bonus", "satk", M.sg(M.autoSatk())), val("Max. prepared", "maxPrep"),
        max.length ? { h: "<span class=\"p\">" + table("<tr><th>Slots</th>" + cells("th", n => node("f:used." + n, M.ORD[n])) + "</tr><tr><td>Max</td>" + cells("td", n => M.slots(n)) + "</tr><tr><td>Used</td>" + cells("td", n => M.N(s.used[n])) + "</tr>") + "</span>" } : null])
    list("Resources", "resources"); list("Cantrips", "cantrips")
    for (const n of M.L9) list(M.ORD[n] + " level spells", "spells", e => e.lvl === n)
    card("Currency", M.MONEY.map(m => val(m[1], "money." + m[0])))
    list("Magic items", "magic"); list("Potions & scrolls", "potions"); list("Components", "comps"); list("Tools & equipment", "tools"); area("Valuables", "valuables"); area("Other possessions", "poss")
    card("Load", [val("Carrying capacity", "carry"), val("Total weight", "tw"), val("Total worth", "tworth")])
    card("Character details", M.DET.map(k => val(k, "det." + k)), s.portrait ? store.imageUrl(s.portrait) : "")
    for (const x of [["Appearance", "appearance"], ["Backstory", "backstory"], ["Additional features & traits", "feat"], ["Personality traits", "traits"], ["Bonds", "bonds"], ["Ideals", "ideals"], ["Flaws", "flaws"], ["Allies & organisations", "allies"]]) area(x[0], x[1])
    card("Creatures", s.creatures.map(e => {
        const f = M.BEAST.filter(k => e[k] || has("f:" + e.id + "." + k)).map(k => k + " " + node("f:" + e.id + "." + k, "<b>" + esc(e[k] || "–") + "</b>")).join(" · ")
        const all = M.BEASTTXT.filter(k => (e[k] || "").trim()).map(k => k + ": " + e[k].trim()).join("\n")
        return { line: true, h: id(e.id) + "<b>" + site(e.id, esc(e.name || e.species || "Creature")) + "</b>" + nums(e.id) + (all ? later(e.id, e.name || "Creature", all) : "") + "<br><span class=\"p\">" + [esc([e.type, e.species].filter(Boolean).join(" · ")), f].filter(Boolean).join("<br>") + "</span>" }
    }))

    // ---- Kopf ----
    const facts = [["cls", "Class"], ["subclass", "Subclass"], ["level", "Level"], ["race", "Race"], ["subrace", "Subrace"]].filter(x => s[x[0]] || has("f:" + x[0]))
    const head = "<table width=\"100%\" cellspacing=\"0\" cellpadding=\"0\"><tr><td valign=\"bottom\"><span class=\"h1\">" + id("f:name") + site("f:name", esc(s.name || C.name)) + "</span>" + nums("f:name") + "</td>" +
        facts.map(x => "<td valign=\"bottom\" class=\"hd\"><span class=\"p\">" + x[1] + "</span><br><span class=\"hb\">" + id("f:" + x[0]) + site("f:" + x[0], esc(s[x[0]] || "–")) + "</span>" + nums("f:" + x[0]) + "</td>").join("") + "</tr></table>"

    // ---- hinten: Texte, Slot-Tabelle, Links ----
    const ends = []
    if (texts.length) ends.push({ title: "Texts", rows: flat(texts.map(x => [{ keep: true, h: "<table width=\"100%\" cellspacing=\"0\" cellpadding=\"0\"><tr><td><a name=\"t" + key(x.n) + "\"></a><b class=\"h3\">" + site(x.n, esc(x.title)) + "</b>" + pill("more", "#b" + key(x.n), "back ↑") + "</td><td align=\"right\" class=\"p\">" + kind(x.n) + "</td></tr></table>" }, { text: true, h: text(x.t) }])) })
    const levels = Object.keys(s.table).filter(l => (s.table[l] || []).some(v => v !== "" && v !== null && v !== undefined)).map(Number)
    for (const k of Object.keys(s.src).concat(flat(s.links.map(l => [l.a.slice(2), l.b.slice(2)])))) { const m = /^table\.(\d+)/.exec(k); if (m && levels.indexOf(+m[1]) < 0) levels.push(+m[1]) }
    levels.sort((a, b) => a - b)
    const cell = p => { const v = M.at("table." + p); return node("f:table." + p, esc(v === undefined || v === null ? "" : v)) || "&nbsp;" }
    if (levels.length || has("f:table")) ends.push({ title: node("f:table", "Slots per level"), rows: [{ h: table("<tr><th>Level</th>" + M.L9.map(n => "<th width=\"10%\">" + M.ORD[n] + "</th>").join("") + "</tr>" + levels.map(l => "<tr><td align=\"center\"><b>" + node("f:table." + l, l) + "</b></td>" + M.L9.map(n => "<td align=\"center\">" + cell(l + "." + n) + "</td>").join("") + "</tr>").join("")) }] })
    const by = {}
    for (const l of s.links) (by[l.n] = by[l.n] || []).push(l)
    const rest = Object.keys(s.src).map(k => "f:" + k).filter(n => !placed[n] && web(n)), nrs = Object.keys(by).map(Number).sort((a, b) => a - b)
    const linkRows = nrs.map(n => ({ line: true, h: "<table width=\"100%\" cellspacing=\"0\" cellpadding=\"0\"><tr><td width=\"34%\"><a name=\"l" + n + "\"></a>" + pill("src", to(by[n][0].b), n) + "&nbsp; <a class=\"k\" href=\"" + to(by[n][0].b) + "\">" + esc(M.nodeName(by[n][0].b)) + "</a></td><td>" + by[n].map(l => "<a class=\"k\" href=\"" + to(l.a) + "\">" + esc(M.nodeName(l.a)) + "</a>").join(", ") + "</td></tr></table>" })).concat(rest.map(n => ({ line: true, h: site(n, esc(M.nodeName(n))) })))
    if (linkRows.length) ends.push({ title: "<a name=\"links\"></a>Links", rows: linkRows })

    const ok = {}
    for (const n in placed) ok[key(n)] = true
    const fix = h => h.replace(/href="#@(n\d+)@"/g, (_, k) => "href=\"#" + (ok[k] ? k : "links") + "\"")
    for (const c of cards.concat(ends)) { c.title = fix(c.title); for (const r of c.rows) r.h = fix(r.h) }
    return { title: s.name || C.name, head: fix(head), cards: cards, ends: ends }
}
function flat(a) { return a.reduce((o, x) => o.concat(x), []) }

// Charakterbögen: Daten und Regeln, ohne Oberfläche. Gleiche Regeln und gleiches Dateiformat wie die Seite unter
// system/overlay/usr/share/nocta/sheet (tests/system/sheets_native.js vergleicht beide).
// Qts JavaScript kennt weder {...a}, a ??= b, flatMap, Array.at noch \p{L}; sort ist nicht stabil.
// Wege zu Werten: "hp.cur", in Listen über die Kennung: "spells.#abc123.name".
.pragma library
.import "races.js" as R

var AB = { str: "Strength", dex: "Dexterity", con: "Constitution", int: "Intelligence", wis: "Wisdom", cha: "Charisma" }
var SK = {
    str: ["Athletics"], dex: ["Acrobatics", "Sleight of Hand", "Stealth"], con: [],
    int: ["Arcana", "History", "Investigation", "Nature", "Religion"],
    wis: ["Animal Handling", "Insight", "Medicine", "Perception", "Survival"],
    cha: ["Deception", "Intimidation", "Performance", "Persuasion"]
}
var TY = ["Acid", "Bludgeoning", "Cold", "Fire", "Force", "Lightning", "Necrotic", "Piercing", "Poison", "Psychic", "Radiant", "Slashing", "Thunder", "Healing"]
var DT = TY.filter(t => t !== "Healing")
var TAGS = ["Location", "NPC", "Quest", "Item", "Faction", "Lore", "Session"]
var ORD = ["", "1st", "2nd", "3rd", "4th", "5th", "6th", "7th", "8th", "9th"]
var L9 = [1, 2, 3, 4, 5, 6, 7, 8, 9]
var DET = ["Background", "Alignment", "Eyes", "Hair", "Skin", "Age", "Weight", "Height"]
var MONEY = [["pp", "Platinum"], ["gp", "Gold"], ["ep", "Electrum"], ["sp", "Silver"], ["cp", "Copper"]]
var BEAST = ["AC", "HP", "Speed", "Walk", "Swim", "Fly", "STR", "DEX", "CON", "INT", "WIS", "CHA"]
var BEASTTXT = ["Skills", "Senses", "Traits", "Actions"]
var ON = ["Saving throws", "Ability checks", "Both"]
var FX = ["Prone", "Restrained", "Grappled", "Frightened", "Charmed", "Poisoned", "Blinded", "Deafened", "Incapacitated", "Stunned", "Paralyzed", "Petrified", "Unconscious", "Invisible", "Exhaustion",
    "Burning", "Bleeding", "Dazed", "Silenced", "Cursed", "Asleep", "Disarmed", "Banished", "Turned", "Half damage", "No damage", "Push", "Pull", "Difficult terrain", "Speed halved", "Speed 0", "Speed reduced", "No healing", "Max HP reduced", "AC reduced", "No reactions",
    "Disadvantage on next attack", "Disadvantage on saving throws", "Disadvantage on ability checks", "Advantage on attacks against it", "Half cover", "Three-quarters cover", "Total cover"]
// Hinweis in der Vorschlagsliste und andere Namen, unter denen man danach sucht
var FXS = { "Burning": "damage each turn", "Bleeding": "damage each turn", "Half cover": "+2 AC and DEX saves", "Three-quarters cover": "+5 AC and DEX saves", "Total cover": "cannot be targeted directly" }
var FXA = {
    "Burning": ["burn", "burnt", "burned", "on fire", "ignited"], "Bleeding": ["bleed"], "Silenced": ["mute"], "Cursed": ["curse"], "Asleep": ["sleep", "sleeping"], "Push": ["pushed", "knocked back"], "Pull": ["pulled"],
    "Speed reduced": ["slow", "slowed"], "No healing": ["cannot regain hit points"],
    "Half cover": ["1/2 cover"], "Three-quarters cover": ["3/4 cover", "three quarters cover"], "Total cover": ["full cover"] }
var SG = {
    time: ["1 action", "1 bonus action", "1 reaction", "1 minute", "10 minutes", "1 hour", "8 hours"],
    range: ["Self", "Touch", "5 feet", "30 feet", "60 feet", "90 feet", "120 feet", "150 feet", "1 mile", "Sight", "Unlimited"],
    dur: ["Instantaneous", "1 round", "up to 1 round", "1 minute", "up to 1 minute", "10 minutes", "up to 10 minutes", "1 hour", "up to 1 hour", "8 hours", "24 hours", "Until dispelled"]
}
var REACH = ["5 ft", "10 ft (reach)", "20/60 ft", "30/120 ft", "80/320 ft", "100/400 ft", "150/600 ft", "Touch", "Self"] // Attacken: Reichweite, normal/weit
var TN = { a: "Action", b: "Bonus action", r: "Reaction" }
// Listen, deren Einträge man verlinken kann
var LK = [["spells", "Spell"], ["cantrips", "Cantrip"], ["atk", "Attack"], ["senses", "Sense"], ["raceF", "Race feature"], ["subF", "Subrace feature"], ["clsF", "Class feature"], ["sclF", "Subclass feature"], ["magic", "Magic item"], ["potions", "Potion / scroll"], ["tools", "Equipment"], ["comps", "Component"], ["resources", "Resource"], ["res", "Resistance"], ["adv", "Advantage"], ["dis", "Disadvantage"], ["imm", "Immunity"], ["vul", "Vulnerability"], ["creatures", "Creature"]]
var CTAB = ["res", "vul", "imm", "adv", "dis"]               // Tabellen mit bedingten Einträgen
var FOL = ["spells", "cantrips", "atk", "raceF", "subF", "clsF", "sclF"] // Listen mit Folgeaktionen

/* ---- Kleinkram ---- */
var seq = 0
const uid = () => Math.random().toString(36).slice(2, 10) + (Date.now() + ++seq).toString(36)
const esc = s => String(s === undefined || s === null ? "" : s).replace(/[&<>"']/g, c => "&#" + c.charCodeAt(0) + ";")
const N = v => { const n = parseInt(typeof v === "string" ? v.replace("−", "-") : v, 10); return isNaN(n) ? 0 : n }
const sg = n => (n < 0 ? "−" : "+") + Math.abs(n)
const copy = o => JSON.parse(JSON.stringify(o))
const flat = a => a.reduce((x, y) => x.concat(y), [])
const uniq = a => a.filter((x, i) => a.indexOf(x) === i)
const without = (o, keys) => { const r = {}; for (const k in o) if (keys.indexOf(k) < 0) r[k] = o[k]; return r }
// sort in Qt ist nicht stabil: gleicher Rang behält die Reihenfolge
const ranked = (a, f) => a.map((x, i) => [f(x), i, x]).sort((x, y) => x[0] - y[0] || x[1] - y[1]).map(x => x[2])
function url(u) {
    u = String(u || "").trim()
    if (!u) return ""
    if (!/^[a-z][a-z0-9+.-]*:/i.test(u)) u = "https://" + u
    return /^https?:/i.test(u) ? u : ""
}

/* ---- Stand ---- */
var camps = [], C = null
var ui = blankUi()
// Von der Oberfläche gesetzt: changed(structure), toast(text, ms, button), ask({...}), pick(anchor, {...}), go(node), hurt(n), dirty()
var view = {}
function blankUi() { return { tab: "sheet", note: null, q: "", tag: "", edit: null, prev: false, table: false, dmg: "", dt: "", mag: false, link: null } }

const TURN = { a: 0, b: 0, r: 0, ax: 0, bx: 0, rx: 0, xa: 0 } // xa: Angriffe, die von der Action noch frei sind (Extra Attack)
const SPF = { time: "", range: "", cv: false, cs: false, cm: false, mat: "", dur: "" }
function newSheet() {
    const ab = {}
    for (const k in AB) ab[k] = { score: 10, save: false }
    return {
        name: "", cls: "", level: 1, prof: "", ab: ab, skills: {}, castAb: "", focus: "", speed: "", initM: "", passive: "",
        ac: [{ id: uid(), n: "Unarmored", v: "" }, { id: uid(), n: "Armor 1", v: "" }, { id: uid(), n: "Armor 2", v: "" }],
        senses: [], race: "", res: [], adv: [], dis: [], imm: [], vul: [], raceF: [], clsF: [], subrace: "", subF: [], subclass: "", sclF: [],
        hp: { cur: "", max: "", temp: "" }, ds: { s: 0, f: 0 }, atk: [], otherAtk: "", pTool: "", pWeapon: "", pArmor: "",
        rest: { short: "", long: "", slots: "long" }, hd: { die: "", max: "", used: 0 }, money: { pp: "", gp: "", ep: "", sp: "", cp: "" },
        appearance: "", backstory: "", portrait: "", det: {}, feat: "", lang: "", traits: "", bonds: "", ideals: "", flaws: "", allies: "",
        carry: "", tw: "", tworth: "", magic: [], potions: [], valuables: "", comps: [], tools: [], poss: "", cantrips: [], spells: [],
        resources: [], table: {}, used: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], dc: "", satk: "", maxPrep: "", apa: "", creatures: [], conc: null,
        links: [], linkV: 2, turn: Object.assign({}, TURN), src: {}, pb: null
    }
}
const newCamp = n => ({ id: uid(), name: n, cover: "", created: Date.now(), sheet: newSheet(), notes: [] })

/* ---- ältere Dateien ---- */
// Anfangs war Senses ein einziges Textfeld: Text, Website und Links werden zu Einträgen
function oldSenses(s) {
    if (typeof s.senses !== "string") return
    const x = s.senses.trim(), w = s.src && s.src.senses || "", ls = (s.links || []).filter(l => l.a === "f:senses" || l.b === "f:senses")
    const all = flat(Object.keys(s).map(k => s[k]).filter(Array.isArray))
    const mk = (name, txt, link) => ({ id: uid(), name: name, txt: txt, link: link || "", open: true })
    s.senses = []
    if (s.src) delete s.src.senses
    if (x || w) s.senses.push(x.length < 41 && x.indexOf("\n") < 0 ? mk(x || "Senses", "", w) : mk("Senses", x, w))
    for (const l of ls) {
        const k = l.a === "f:senses" ? "a" : "b", other = l[k === "a" ? "b" : "a"], o = all.find(e => e && e.id === other)
        let e = o ? mk(o.name, o.txt || "") : s.senses[0]
        if (!e) e = mk("Senses", "")
        if (s.senses.indexOf(e) < 0) s.senses.push(e)
        l[k] = e.id
    }
}
// Links sind {n, a, b}: b ist die Quelle, a das Ziel, n gehört zur Quelle. Vor linkV 2 hatte jeder Link eine eigene Nummer
function nextLn(s, b) { const o = s.links.find(l => l.b === b); return o ? o.n : s.links.reduce((m, l) => Math.max(m, l.n), 0) + 1 }
function oldLinks(s) {
    if (s.linkV || !s.links) return
    s.linkV = 2
    const weak = n => n.indexOf("f:") === 0 || CTAB.concat(["senses"]).some(k => Array.isArray(s[k]) && s[k].some(e => e.id === n)), m = {}
    s.links = ranked(s.links, l => l.n)
    for (const l of s.links) {
        if (weak(l.b) && !weak(l.a)) { const x = l.a; l.a = l.b; l.b = x }
        if (!(l.b in m)) m[l.b] = l.n
        l.n = m[l.b]
    }
    const u = uniq(s.links.map(l => l.n)).sort((x, y) => x - y)
    for (const l of s.links) l.n = u.indexOf(l.n) + 1
}
const def = (o, k, v) => { if (o[k] === undefined || o[k] === null) o[k] = v }
function fullSheet(s) {
    oldSenses(s); oldLinks(s)
    const n = newSheet()
    for (const k in n) def(s, k, n[k])
    for (const k in n.ab) def(s.ab, k, n.ab[k])
    for (const k of ["hp", "ds", "rest", "hd", "money"]) for (const j in n[k]) def(s[k], j, n[k][j])
    for (const k in n) if (Array.isArray(n[k]) && k !== "used" && k !== "links") for (const e of s[k]) def(e, "id", uid())
    for (const l of CTAB) for (const e of s[l]) def(e, "open", false)
    for (const e of s.spells.concat(s.cantrips)) for (const k in SPF) def(e, k, SPF[k])
    for (const e of s.spells.concat(s.cantrips, s.atk)) {
        for (const k of ["bonus", "dmg", "types", "fx"]) def(e, k, [])
        def(e, "roll", e.bonus.some(b => b.k === "dc") ? "save" : e.bonus.length || s.atk.indexOf(e) >= 0 ? "atk" : "")
        def(e, "sv", ""); def(e, "range", "")
    }
    s.turn = Object.assign({}, TURN, s.turn)
    return s
}
function full(c) {
    def(c, "notes", []); def(c, "name", ""); def(c, "cover", "")
    fullSheet(c.sheet)
    for (const n of c.notes) { def(n, "tags", []); if (n.type === "sheet") fullSheet(n.sheet); else { def(n, "text", ""); def(n, "title", "") } }
    return c
}

/* ---- Zugriff ---- */
const note = () => ui.tab === "notes" && C ? C.notes.find(n => n.id === ui.note) : undefined
var NONE = null // leerer Bogen, solange keine Kampagne offen ist (beim Schließen fragen Zeilen noch einmal nach)
const home = () => C || (NONE = NONE || newCamp(""))
const S = () => { const n = note(); return n && n.type === "sheet" ? n.sheet : home().sheet }
const root = () => { const n = note(); return n ? (n.type === "sheet" ? n.sheet : n) : home().sheet }
const step = (o, k) => o === undefined || o === null ? undefined : k[0] === "#" ? (Array.isArray(o) ? o.find(e => e.id === k.slice(1)) : undefined) : o[k]
function at(p) { let o = C ? root() : undefined; for (const k of p.split(".")) o = step(o, k); return o }
function setp(p, v) {
    const k = p.split("."), l = k.pop()
    let o = root()
    if (k[0] === "table" && k[1] && !o.table[k[1]]) o.table[k[1]] = [""]
    for (const x of k) { let y = step(o, x); if (y === undefined || y === null) { if (x[0] === "#") return; y = o[x] = {} } o = y }
    o[l] = v
}
// Ein Weg wird zum Knoten: ein Eintrag (seine Kennung) oder ein Feld ("f:" + Weg, in Listen "f:" + Kennung + Rest)
function nodeOf(p) {
    if (!p || /\.link$/.test(p)) return ""
    const m = /^\w+\.#(\w+)\.(.+)$/.exec(p)
    if (!m) return "f:" + p
    return m[2] === "name" && byId(m[1]) ? m[1] : "f:" + m[1] + "." + m[2]
}
function byId(id) { if (id) for (const l of LK) { const e = S()[l[0]].find(e => e.id === id); if (e) return e } return undefined }
function listOf(id) { for (const l of LK) if (S()[l[0]].some(e => e.id === id)) return l[0]; return "" }
const pathOf = id => { const l = listOf(id); return l ? l + ".#" + id : "" }
const spellLvl = e => !e ? "" : e.lvl > 0 ? ORD[e.lvl] + " level spell" : "Cantrip"
const entries = () => flat(LK.map(l => S()[l[0]].filter(e => e.name).map(e => ({ n: e.name, s: l[0] === "spells" ? spellLvl(e) : l[1], id: e.id, e: e, l: l[0] }))))
const kindOf = id => { const l = listOf(id), k = LK.find(x => x[0] === l); return k ? k[1] : "" }

/* ---- Rückgängig ---- */
var und = [], red = [], lk = "", lt = 0
function snap(key) {
    const t = Date.now()
    if (key && key === lk && t - lt < 1200) { lt = t; return }
    lk = key || ""; lt = t
    und.push(JSON.stringify(C)); if (und.length > 150) und.shift()
    red = []
}
function swap(a, b) {
    if (!C || !a.length) return view.toast("Nothing left here")
    b.push(JSON.stringify(C))
    C = full(JSON.parse(a.pop()))
    camps = camps.map(c => c.id === C.id ? C : c)
    lk = ""
    view.changed(true); view.dirty()
}
const undo = () => swap(und, red), redo = () => swap(red, und)
// Jede Änderung außer Tippen: merken, ändern, Abhängiges nachziehen, neu zeigen, sichern
function ch(f) {
    snap()
    const s = S(), was = s.conc && Object.assign({}, s.conc)
    f(s); follow(s, was)
    view.changed(true); view.dirty()
}
function type(p, v) {
    if (String(at(p)) === String(v)) return
    snap("t:" + p); setp(p, v)
    const m = /^\w+\.#(\w+)\.name$/.exec(p), s = S()
    if (m && s.conc && s.conc.id === m[1]) s.conc.name = v
    view.changed(false); view.dirty()
}

/* ---- Point Buy: s.pb = {base, race, alt, pick, custom: {name, b}, mode, rules: {budget, min, max, cost}} ----
   race ist "Name (Quelle)" aus races.js (dieselbe Datei wie in der HTML-Fassung), "custom" oder leer. alt gilt bei flex:
   0 = +2/+1, 1 = dreimal +1. pick[i] nimmt den i-ten freien Bonus. rules gilt nur bei mode "custom". null: noch nie benutzt.
   Der Rechner arbeitet auf einer Kopie (pbDraft); erst pbApply schreibt in den Bogen */
const STD = { budget: 27, min: 8, max: 15 }, PBLO = 1, PBHI = 30
// Übliche Kosten; über 15 und unter 8 (nur mit eigenen Regeln) in derselben Steigung weiter
const stdCost = n => n <= 13 ? n - 8 : n <= 15 ? 2 * n - 21 : n <= 17 ? 3 * n - 36 : 4 * n - 53
const RACES = R.RACES, FLEX = [[2, 1], [1, 1, 1]]
const raceId = r => r.n + " (" + r.src + ")"
// "Dwarf, Hill" ist Dwarf mit Subrace Hill, "Duergar" über RACE_OF ebenso
const raceOf = r => { const i = r.n.indexOf(", "); return R.RACE_OF[r.n] ? [R.RACE_OF[r.n], r.n] : i < 0 ? [r.n, ""] : [r.n.slice(0, i), r.n.slice(i + 2)] }
// Rassen mit Subraces, und je Subrace die Einträge aus den Büchern: [{n, subs: [{n, all: [Eintrag]}]}]
const TREE = (() => {
    const o = []
    for (const r of RACES) {
        const k = raceOf(r)
        let g = o.find(x => x.n === k[0]); if (!g) o.push(g = { n: k[0], subs: [] })
        let u = g.subs.find(x => x.n === k[1]); if (!u) { u = { n: k[1], all: [] }; if (k[1]) g.subs.push(u); else g.subs.unshift(u) }
        u.all.push(r)
    }
    return o
})()
const race = n => RACES.find(r => raceId(r) === n)
function pbDraft(s) {
    const o = s.pb || {}, u = o.rules || {}, w = o.custom || {}, num = (v, d) => isNaN(parseInt(v, 10)) ? d : parseInt(v, 10)
    const d = { base: {}, race: o.race || "", alt: num(o.alt, 0), pick: Array.isArray(o.pick) ? o.pick.slice() : [], custom: { name: w.name || "", b: {} }, mode: o.mode === "custom" ? "custom" : "std", rules: { budget: num(u.budget, STD.budget), min: num(u.min, STD.min), max: num(u.max, STD.max), cost: {} } }
    for (const k in AB) { d.base[k] = num((o.base || {})[k], STD.min); d.custom.b[k] = num((w.b || {})[k], 0) }
    for (const n in u.cost || {}) d.rules.cost[n] = num(u.cost[n], stdCost(+n))
    if (d.race !== "custom" && !race(d.race)) { d.race = ""; d.pick = [] }
    if (!s.pb && (s.race || "").trim()) { // steht im Bogen schon eine Rasse, die es in der Liste gibt, ist sie gewählt
        const low = v => (v || "").trim().toLowerCase(), g = TREE.find(g => g.n.toLowerCase() === low(s.race)), u = g && g.subs.find(u => u.n.toLowerCase() === low(s.subrace))
        if (u) pbSetRace(d, raceId(u.all[0]))
    }
    return pbFit(d)
}
const pbRules = d => d.mode === "custom" ? d.rules : STD
const pbCost = (d, n) => { const c = d.mode === "custom" ? d.rules.cost[n] : undefined; return c === undefined ? stdCost(n) : c }
// Werte in die Grenzen holen, für jeden Wert zwischen ihnen Kosten eintragen
function pbFit(d) {
    const r = d.rules
    r.min = Math.max(PBLO, Math.min(PBHI, r.min)); r.max = Math.max(r.min, Math.min(PBHI, r.max))
    for (let n = r.min; n <= r.max; n++) if (r.cost[n] === undefined) r.cost[n] = stdCost(n)
    const u = pbRules(d)
    for (const k in AB) d.base[k] = Math.max(u.min, Math.min(u.max, d.base[k]))
    return d
}
const pbLeft = d => pbRules(d).budget - Object.keys(AB).reduce((a, k) => a + pbCost(d, d.base[k]), 0)
function pbCan(d, k, by) {
    const u = pbRules(d), n = d.base[k] + by
    return n >= u.min && n <= u.max && (by < 0 || pbCost(d, n) - pbCost(d, d.base[k]) <= Math.max(0, pbLeft(d)))
}
// Freie Boni der Rasse, jeder auf ein anderes Attribut und nicht auf eines mit festem Bonus
const pbFree = d => { const r = race(d.race); return !r ? [] : r.flex ? FLEX[d.alt] || FLEX[0] : r.any || [] }
const pbFixed = (d, k) => !!((race(d.race) || {}).b || {})[k]
function pbBonus(d) {
    const o = {}, r = race(d.race), add = b => { for (const k in b || {}) o[k] += b[k] }
    for (const k in AB) o[k] = 0
    if (d.race === "custom") add(d.custom.b)
    else if (r) { add(r.b); pbFree(d).forEach((v, i) => { const k = d.pick[i]; if (k in o && !pbFixed(d, k) && d.pick.indexOf(k) === i) o[k] += v }) }
    return o
}
const books = d => { const r = race(d.race), k = r && raceOf(r); return !r ? [] : TREE.find(g => g.n === k[0]).subs.find(u => u.n === k[1]).all }
// Zeilen der Rassenliste. Passt die Suche auf die Rasse, kommt sie mit Untermenü; sonst die passenden Subraces und Bücher direkt
function raceRows(d, q) {
    const w = q.trim().toLowerCase().split(/\s+/).filter(Boolean), now = race(d.race), at = now ? raceOf(now) : ["", ""], fits = t => w.every(x => t.toLowerCase().indexOf(x) >= 0)
    const top = [{ n: "Custom race…", r: "custom", s: "your own bonuses", on: d.race === "custom" }, { n: "No race", r: "", s: "no bonuses", on: !d.race }].filter(x => fits(x.n))
    return top.concat(flat(TREE.map(g => {
        const row = (u, n, r) => ({ n: n, r: raceId(r), s: raceTxt(r), on: at[0] === g.n && at[1] === u.n })
        if (fits(g.n)) return [g.subs.length === 1 ? row(g.subs[0], g.n + (g.subs[0].n ? " · " + g.subs[0].n : ""), g.subs[0].all[0]) : { n: g.n, s: g.subs.length + " subraces", on: at[0] === g.n, sub: g.subs.map(u => row(u, u.n || "Standard", u.all[0])) }]
        return flat(g.subs.map(u => { const r = u.all.find(r => fits(g.n + " " + r.n + " " + r.src)); return r ? [row(u, g.n + (u.n ? " · " + u.n : ""), r)] : [] }))
    })))
}
function pbSetRace(d, n, alt) {
    // Die eigene Rasse fängt mit den Boni der vorigen an, solange sie leer ist
    if (n === "custom" && Object.keys(AB).every(k => !d.custom.b[k])) d.custom.b = pbBonus(d)
    d.race = n; d.alt = alt || 0; d.pick = pbFree(d).map(() => "")
}
// Ist das Attribut schon vergeben, tauschen die beiden Boni
function pbPick(d, i, k) {
    if (d.pick[i] === k) { d.pick[i] = ""; return }
    const j = d.pick.indexOf(k)
    if (j >= 0) d.pick[j] = d.pick[i] || ""
    d.pick[i] = k
}
const pbOpen = d => pbFree(d).filter((v, i) => !d.pick[i]).length
function raceTxt(r) {
    return (Object.keys(AB).every(k => r.b[k] === 1) ? ["+1 to all"] : Object.keys(AB).filter(k => r.b[k]).map(k => sg(r.b[k]) + " " + k.toUpperCase()))
    .concat((r.any || []).map(v => sg(v) + " any"), r.flex ? ["+2/+1 or three +1"] : []).join(", ")
}
// Name für die Felder Race und Subrace
function pbNames(d) { const r = race(d.race); return d.race === "custom" ? [d.custom.name.trim(), ""] : r ? raceOf(r) : ["", ""] }
const pbNameFits = d => { const s = S(), n = pbNames(d); return !s.race.trim() || s.race === n[0] && (!s.subrace.trim() || s.subrace === n[1]) }
function pbApply(d, names) {
    const b = pbBonus(d), n = pbNames(d)
    ch(s => {
        s.pb = copy(d)
        for (const k in AB) s.ab[k].score = String(d.base[k] + b[k])
        if (names && n[0]) { if (s.race !== n[0] || n[1]) s.subrace = n[1]; s.race = n[0] }
    })
}

/* ---- Formeln: „8+prof+wis“ steht als getippter Text im Feld und wird beim Lesen ausgerechnet ----
   STRICT: Was keine Zahl und keine gültige Formel ist, ist ein Fehler (rot, zählt wie leer). LOOSE: bleibt sonst einfach Text.
   calc(Weg) gibt {v, raw, f: ist eine Formel, err, rows}, val(Weg) die Zahl, die zählt */
const STRICT = /^(prof|passive|dc|satk|apa|initM|hp\.max|hp\.temp|hd\.max|ab\.\w+\.score)$/, LOOSE = /^(ac\.#\w+\.v|resources\.#\w+\.max|maxPrep|speed|carry|tw|tworth)$/
const isCalc = p => STRICT.test(p) || LOOSE.test(p), SIGNED = /^(prof|satk|initM)$/
const isNum = t => /^[+\-−]?\s*\d+$/.test(t), int = t => parseInt(t.replace("−", "-").replace(/\s/g, ""), 10)
const raw = p => { const x = at(p); return String(x === undefined || x === null ? "" : x).trim() }
var score = k => val("ab." + k + ".score")
var brief = rows => (rows || []).map(r => r.n === "Base" ? r.v : r.n + " " + r.v).join(", ")
const row = (n, v, s) => ({ n: n, v: v, s: s || "" })
const from = p => { const c = calc(p); return c.f || !c.raw && AUTO[p] ? brief(c.rows) : c.raw ? "typed in" : "empty" }
const UP = k => k.toUpperCase()
const G = {
    ab: k => ({ l: UP(k), v: mod(k), s: AB[k] + " " + score(k) }), score: k => ({ l: AB[k] + " score", v: score(k), s: from("ab." + k + ".score"), plain: true }),
    save: k => ({ l: UP(k) + " save", v: save(k), s: brief(saveRows(k)) }), skill: (k, n) => ({ l: n, v: skill(k, n), s: brief(skillRows(k, n)) }),
    prof: () => ({ l: "Proficiency", v: prof(), s: raw("prof") ? from("prof") : "level " + lvl() }), lvl: () => ({ l: "Level", v: lvl(), s: "", plain: true }),
    spell: () => { const k = S().castAb; return k ? G.ab(k) : { l: "Spell mod", v: 0, s: "no spellcasting ability picked" } },
    satk: () => ({ l: "Spell attack", v: satk(), s: from("satk") }), dc: () => ({ l: "Spell save DC", v: dc(), s: from("dc"), plain: true }),
    ac: () => { const e = S().ac.find(e => String(e.v).trim() !== ""); return { l: "AC", v: e ? val("ac.#" + e.id + ".v") : 0, s: e ? e.n || "Armor" : "empty", plain: true } },
    init: () => ({ l: "Initiative", v: init(), s: brief(initRows()) }), passive: () => ({ l: "Passive perception", v: val("passive"), s: from("passive"), plain: true }),
    field: (p, l) => ({ l: l, v: isCalc(p) ? val(p) : N(at(p)), s: "", plain: true })
}
// Namen in Formeln, klein geschrieben; der erste einer Zeile wird vorgeschlagen
var NAMES = {}, OFFER = []
const defName = (names, show, get) => { for (const n of names) NAMES[n] = get; OFFER.push({ n: names[0], s: show, get: get }) }
for (const k in AB) defName([k, AB[k].toLowerCase()], AB[k] + " modifier", () => G.ab(k))
defName(["prof", "proficiency bonus", "proficiency"], "Proficiency bonus", G.prof)
defName(["level", "lvl", "character level"], "Character level", G.lvl)
defName(["spell", "spell mod", "spellcasting modifier"], "Spellcasting modifier", G.spell)
defName(["spell attack", "satk", "spell attack bonus"], "Spell attack bonus", G.satk)
defName(["dc", "save dc", "spell save dc"], "Spell save DC", G.dc)
defName(["ac", "armor class"], "Armor class", G.ac)
defName(["init", "initiative"], "Initiative", G.init)
defName(["passive", "passive perception"], "Passive perception", G.passive)
defName(["speed"], "Speed", () => G.field("speed", "Speed"))
defName(["max hp", "hp max"], "Hit points (max)", () => G.field("hp.max", "Max HP"))
defName(["hp", "current hp"], "Hit points (current)", () => G.field("hp.cur", "HP"))
defName(["temp hp"], "Hit points (temp)", () => G.field("hp.temp", "Temp HP"))
for (const k in AB) {
    defName([k + " score", AB[k].toLowerCase() + " score"], AB[k] + " score", () => G.score(k))
    defName([k + " save", AB[k].toLowerCase() + " save"], AB[k] + " saving throw", () => G.save(k))
    for (const n of SK[k]) defName([n.toLowerCase()], AB[k] + " skill", () => G.skill(k, n))
}
const LONGEST = Object.keys(NAMES).sort((a, b) => b.length - a.length)
function tokens(t) {
    const o = [], low = t.toLowerCase()
    for (let i = 0; i < t.length;) {
        const s = low.slice(i), m = /^(\s+|\d+(?:[.,]\d+)?(?![\d.])|(?:min|max)(?=\s*\()|[+\-−*×/÷(),;])/.exec(s)
        // In min(1,2) trennt das Komma, sonst ist es ein Dezimalkomma
        let w = m ? m[1] : LONGEST.find(n => s.indexOf(n) === 0 && !/[a-z0-9]/.test(s.charAt(n.length))), k = "op"
        if (!w) throw { m: "Unknown: " + /^[^\s+\-−*×/÷(),;]+|^./.exec(t.slice(i))[0] }
        if (/^\d/.test(w)) { if (w.indexOf(",") > 0 && o.some(x => x.fn)) w = w.slice(0, w.indexOf(",")); k = "num" } else if (!m) k = "name"
        if (w.trim()) o.push({ k: k, t: w, a: i, b: i + w.length, fn: w === "min" || w === "max" })
        i += w.length
    }
    return o
}
function evalF(t) {
    const T = tokens(t), rows = [], half = { m: "Unfinished" }
    let i = 0
    const is = r => T[i] && T[i].k === "op" && r.test(T[i].t)
    const need = c => { if (!T[i] || T[i].t !== c) throw half; i++ }
    const show = (v, sign) => { const r = Math.round(v * 100) / 100; return sign ? sg(r) : String(r).replace("-", "−") }
    function atom() {
        const x = T[i++]
        if (!x) throw half
        if (x.k === "num") return parseFloat(x.t.replace(",", "."))
        if (x.k === "name") { x.g = NAMES[x.t](); return x.g.v }
        if (x.fn) { need("("); const a = [sum()]; while (is(/^[,;]$/)) { i++; a.push(sum()) } need(")"); return Math[x.t].apply(null, a) }
        if (x.t === "(") { const v = sum(); need(")"); return v }
        if (/^[-−]$/.test(x.t)) return -atom()
        if (x.t === "+") return atom()
        throw half
    }
    function product() {
        let v = atom()
        while (is(/^[*×/÷]$/)) { const mul = /[*×]/.test(T[i++].t), w = atom(); if (!mul && !w) throw { m: "Division by zero" }; v = mul ? v * w : v / w }
        return v
    }
    function sum(top) {
        let v = 0, sign = 1
        for (let first = true; first || is(/^[+\-−]$/); first = false) {
            if (is(/^[+\-−]$/)) sign = T[i++].t === "+" ? 1 : -1
            else sign = 1
            const a = i, x = sign * product()
            v += x
            if (!top) continue
            const one = i - a === 1 ? T[a] : null, used = T.slice(a, i).filter(y => y.g)
            if (one && one.g) rows.push(row(one.g.l, show(x, !one.g.plain || rows.length > 0), one.g.s))
            else if (one) rows.push(rows.length ? row("Bonus", show(x, true)) : row("Base", show(x)))
            else rows.push(row(t.slice(T[a].a, T[i - 1].b), show(x, rows.length > 0), brief(used.map(y => row(y.g.l, show(y.g.v, !y.g.plain))))))
        }
        return v
    }
    const v = sum(true)
    if (i < T.length || !T.length) throw half
    return { v: Math.floor(v + 1e-9) || 0, rows: rows, names: T.some(x => x.k === "name"), ops: T.some(x => /^[+*×]$/.test(x.t) || x.fn) }
}
// Was ein leeres Feld von selbst ergibt, als Zeilen „Teil, Wert, Herkunft“
var gr = g => row(g.l, g.plain ? String(g.v) : sg(g.v), g.s)
var AUTO = {
    prof: { v: () => 2 + Math.floor((Math.min(20, lvl()) - 1) / 4), rows: () => [row("Level " + lvl(), sg(AUTO.prof.v()))] },
    passive: { v: () => 10 + skill("wis", "Perception"), rows: () => [row("Base", "10")].concat(skillRows("wis", "Perception")) },
    dc: { v: () => 8 + prof() + smod(), rows: () => [row("Base", "8"), gr(G.prof()), gr(G.spell())] },
    apa: { v: () => 1, rows: () => [row("Base", "1")] },
    satk: { v: () => prof() + smod(), rows: () => [gr(G.prof()), gr(G.spell())] },
    "hd.max": { v: () => N(autoHd()), rows: () => autoHd() === "" ? [] : [row("Hit dice", String(autoHd()), S().hd.die + " per level, level " + lvl())] }
}
var busy = [] // Felder, die gerade ausgerechnet werden, von außen nach innen
function calc(p) {
    const t = raw(p), au = AUTO[p], o = { v: 0, raw: t, f: false, err: "", rows: [] }, auto = () => { o.v = au ? au.v() : 0; o.rows = au ? au.rows() : []; return o }
    if (isNum(t)) { o.v = int(t); return o }
    if (busy.indexOf(p) >= 0) { if (au && busy[busy.length - 1] === p) return auto(); throw { circle: p } } // „dc+1“ in dc: das Automatische plus 1
    busy.push(p)
    try {
        if (!t) return auto()
        const r = evalF(t)
        if (LOOSE.test(p) && !r.names && !r.ops) { o.v = N(t); o.text = true; return o }
        o.v = r.v; o.rows = r.rows; o.f = true
        return o
    } catch (e) {
        if (e.circle && e.circle !== p) throw e
        if (!e.circle && !e.m) throw e
        if (LOOSE.test(p) && !e.circle) { o.v = N(t); o.text = true; return o }
        o.err = e.circle ? "Refers to itself in a circle" : e.m
        try { auto() } catch (x) { if (!x.circle || x.circle !== p) throw x; o.v = 0; o.rows = [] }
        return o
    } finally { busy.pop() }
}
var val = p => calc(p).v
const empty = p => { const c = calc(p); return !c.raw || !!c.err } // hat keinen Wert, der zählt
// Was im Feld steht, solange niemand tippt
function shown(p) { if (!isCalc(p)) return String(raw(p)); const c = calc(p); return c.f ? (SIGNED.test(p) ? sg(c.v) : String(c.v).replace("-", "−")) : c.err ? (AUTO[p] ? String(c.v) : "") : c.raw }
// Vorschläge beim Tippen: nach einem Rechenzeichen alle, nach Buchstaben die passenden. full: der ganze neue Text
function calcHints(p, t, pos) {
    const pre = t.slice(0, pos), m = /([a-z][a-z ]*)$/i.exec(pre), q = m ? m[1].toLowerCase() : "", op = /[+\-−*×/÷(,]\s*$/.test(pre)
    if (!q && !op || LOOSE.test(p) && !/^(maxPrep|resources)/.test(p) && !/[+*×(]/.test(pre)) return []
    let now = null
    const try_ = g => { busy.push(p); try { return g() } catch (e) { if (!e.circle && !e.m) throw e; return null } finally { busy.pop() } }
    const hit = OFFER.map(o => { const names = Object.keys(NAMES).filter(n => NAMES[n] === o.get), x = !q ? 2 : names.some(n => n.indexOf(q) === 0) ? 0 : names.concat(o.s.toLowerCase()).some(n => n.indexOf(q) >= 0) ? 1 : 9; return { o: o, x: x } }).filter(x => x.x < 9)
    const done = !!NAMES[q.trim()] && !op
    const rows = ranked(hit, x => x.x).map(x => { const g = try_(x.o.get); return g && { n: x.o.n, s: x.o.s + "  " + (g.plain ? g.v : sg(g.v)), full: pre.slice(0, pre.length - q.length) + x.o.n + t.slice(pos), pos: pre.length - q.length + x.o.n.length } }).filter(Boolean)
    try { busy.push(p); now = evalF(t) } catch (e) { if (!e.circle && !e.m) throw e } finally { busy.pop() }
    if (!rows.length || done && rows.length < 2) return now ? [{ n: "= " + now.v, off: true }] : []
    return (now ? [{ n: "= " + now.v, off: true }] : []).concat(rows)
}

/* ---- Rechnen ---- */
var mod = k => Math.floor((score(k) - 10) / 2)
var lvl = () => Math.max(1, N(S().level))
var prof = () => val("prof")
var smod = () => S().castAb ? mod(S().castAb) : 0
var skill = (a, n) => mod(a) + prof() * (S().skills[n] || 0)
var save = k => mod(k) + (S().ab[k].save ? prof() : 0)
var init = () => mod("dex") + val("initM")
var autoDc = () => AUTO.dc.v(), dc = () => val("dc")
var autoSatk = () => AUTO.satk.v(), satk = () => val("satk")
var skillRows = (k, n) => { const r = S().skills[n] || 0; return [gr(G.ab(k))].concat(r ? [row(r > 1 ? "Expertise" : "Proficiency", sg(prof() * r), r > 1 ? "2 × " + sg(prof()) : G.prof().s)] : []) }
var saveRows = k => [gr(G.ab(k))].concat(S().ab[k].save ? [gr(G.prof())] : [])
var initRows = () => [gr(G.ab("dex"))].concat(raw("initM") ? [row("Extra", sg(val("initM")), calc("initM").f ? from("initM") : "")] : [])
function slots(l) {
    const t = S().table
    for (let i = lvl(); i > 0; i--) { const r = t[i]; if (r && r.some(v => v !== "" && v !== null && v !== undefined)) return N(r[l]) }
    return 0
}
var BL = Object.keys(AB).map(k => ({ k: "ab", v: k, n: AB[k] + " mod", s: k.toUpperCase() })).concat([
    { k: "prof", n: "Proficiency bonus", s: "Prof" }, { k: "spell", n: "Spellcasting modifier", s: "Spell mod" }, { k: "satk", n: "Spell attack bonus", s: "Spell attack" },
    { k: "dc", n: "Spell save DC", s: "Save DC" }, { k: "lvl", n: "Character level", s: "Level" }])
const pv = p => p.k === "flat" ? N(p.v) : p.k === "ab" ? mod(p.v) : p.k === "prof" ? prof() : p.k === "spell" ? smod() : p.k === "satk" ? satk() : p.k === "dc" ? dc() : p.k === "lvl" ? lvl() : 0
const bare = p => p.k === "dc" || p.k === "lvl"
function pn0(p) { if (p.k === "flat" || p.k === "dice") return p.v; const b = BL.find(b => b.k === p.k && b.v === p.v); return (b ? b.s : "?") + " " + (bare(p) ? pv(p) : sg(pv(p))) }
const pn = p => (p.per && String(p.v)[0] !== "-" ? "+" : "") + pn0(p) + (p.l ? " · lvl " + p.l : "") + (p.per ? " each lvl" : "")
/* Angriff oder Rettungswurf: e.roll ist "", "atk", "save" oder "both", e.sv der Wurf des Ziels. bonus gehört zum einzelnen Wurf,
   bei "both" zum Angriff; die Bausteine der Save DC stehen dann in e.dc. e.when = {atk: "Text", save: "Text"}: Wer drinsteht, gilt nur manchmal */
const ROLL = /^\w+\.#\w+\.(bonus|dc)$/
const has = (e, k) => e.roll === k || e.roll === "both"
const isSave = (path, e) => /\.dc$/.test(path) || e.roll === "save"
const whenTxt = (e, k) => !e.when || typeof e.when[k] !== "string" ? "" : e.when[k].trim() ? " when " + e.when[k].trim().replace(/^when\s+/i, "") : " (situational)"
const saveAt = (p, e) => p + (e.roll === "both" ? ".dc" : ".bonus")
function hit(p) {
    const e = at(p), o = []
    if (!e) return ""
    if (has(e, "atk")) { const v = tot(p + ".bonus").replace("= ", ""); if (v) o.push(v + " to hit" + whenTxt(e, "atk")) }
    if (has(e, "save")) o.push(((e.sv || "").toUpperCase() + " save, " + tot(saveAt(p, e)).replace("= ", "")).trim() + whenTxt(e, "save"))
    return o.join(" · ")
}
/* Ein Baustein mit Level (p.l) zählt ab diesem Level, und nur der höchste erreichte; Bausteine ohne immer.
   Einer mit p.per kommt je Level über dem Anfang einmal dazu. Level ist bei Spells ab dem 1. Grad der Slot, sonst der Charakter */
const own = p => at(p.replace(/(\.fol|\.sit\.\d+)?\.\w+$/, ""))
// Grad, ab dem ein Slot den Schaden steigert: der des Zaubers, bei einer Attacke der des verknüpften Zaubers. 0: es zählt das Charakterlevel
function slotLvl(e) { if (!e) return 0; if ("mat" in e) return e.lvl || 0; const x = listOf(e.id) === "atk" ? spellOf(e) : null; return x && x.lvl || 0 }
const bySlot = e => slotLvl(e) > 0
function scale(ps, e, L) {
    const base = slotLvl(e), cur = base ? L || base : lvl(), m = ps.reduce((m, p) => p.l && p.l <= cur ? Math.max(m, p.l) : m, 0)
    return { m: m, more: Math.max(0, cur - (base || m || 1)) }
}
function live(ps, e, L) { const s = scale(ps, e, L); return ps.filter(p => p.per ? s.more || bySlot(e) : !p.l || p.l === s.m) }
function grown(ps, e, L) {
    const more = scale(ps, e, L).more
    return live(ps, e, L).filter(p => !p.per || more).map(p => !p.per ? p : p.k === "dice" ? { k: "dice", v: p.v.replace(/^\d+/, n => n * more) } : { k: "flat", v: String(N(p.v) * more) })
}
/* ---- Schaden, der nur manchmal dazukommt: e.sit = [{n: wann, dmg: Bausteine, up: gerade dazugeschaltet}] ---- */
const sits = path => { const m = /^(\w+\.#\w+)\.dmg$/.exec(path), e = m && at(m[1]); return e && e.sit ? e.sit.filter(x => x.up) : [] }
const sitOff = e => { for (const x of e.sit || []) x.up = false }
const sitTxt = (p, i) => { const x = at(p).sit[i]; return [tot(p + ".sit." + i + ".dmg").replace("= ", "").replace(/^(?=\d)/, "+"), x.n].filter(Boolean).join(" ") || "situational" }
function sitAdd(p) { ch(() => { const e = at(p); if (!e.sit) e.sit = []; e.sit.push({ n: "", dmg: [], up: false }) }) }
const sitToggle = (p, i) => ch(() => { const x = at(p).sit[i]; x.up = !x.up })
function sitRemove(p, i) {
    ch(s => {
        const e = at(p), k = "f:" + e.id + ".sit."
        e.sit.splice(i, 1); dropNode(s, e.id + ".sit." + i)
        // Quellen der Zeilen dahinter rücken mit auf
        const move = n => { if (n.indexOf(k) !== 0) return n; const q = n.slice(k.length).split("."); return +q[0] > i ? k + (q[0] - 1) + "." + q.slice(1).join(".") : n }
        for (const l of s.links) { l.a = move(l.a); l.b = move(l.b) }
        const o = {}; for (const x in s.src) o[move("f:" + x).slice(2)] = s.src[x]
        s.src = o
    })
}
function tot(path, L) {
    if (!at(path.replace(/\.\w+$/, ""))) return "" // Eintrag oder Folgeaktion eben gelöscht
    if (!L && /\.fol\.dmg$/.test(path)) L = N(at(path.slice(0, -4)).l) || undefined
    const ps = flat([grown(at(path) || [], own(path), L)].concat(sits(path).map(x => grown(x.dmg, own(path), L)))), e = ROLL.test(path) ? own(path) : null
    if (e && e.roll && isSave(path, e)) return "= DC " + (ps.length ? ps.reduce((a, p) => a + pv(p), 0) : dc())
    if (e && !e.roll) return ""
    if (e && !ps.length && "mat" in e) return "= " + sg(satk())
    if (!ps.length) return ""
    const dice = [], n = ps.reduce((a, p) => a + pv(p), 0)
    for (const p of ps) if (p.k === "dice") { const x = p.v.split("d"), o = dice.find(d => d[1] === x[1]); if (o) o[0] += +x[0]; else dice.push([+x[0], x[1]]) }
    if (dice.length) return "= " + dice.map(d => d[0] + "d" + d[1]).join(" + ") + (n ? " " + (n < 0 ? "−" : "+") + " " + Math.abs(n) : "")
    return "= " + (ps.some(p => p.k === "dc") ? "DC " + n : sg(n))
}
const autoPassive = () => AUTO.passive.v()
function autoHd() { const m = /^\s*(\d*)\s*[dw]\s*\d/i.exec(S().hd.die); return m ? (m[1] === "" ? 1 : +m[1]) * lvl() : "" }
const hdMax = () => empty("hd.max") ? autoHd() : val("hd.max")

/* ---- Woher ein Wert kommt, für den Hinweis unter der Maus: {t: Name, v: Wert, rows: [{n, v, s}], note, err} ---- */
function whyField(p) {
    const n = nodeOf(p), t = n ? nodeName(n) : "", c = isCalc(p) ? calc(p) : null
    if (!c) return raw(p) ? { t: t, v: raw(p), rows: [] } : null
    if (c.err) return { t: t, v: AUTO[p] ? String(c.v) : "", rows: [], err: c.err, note: c.raw }
    if (c.text || !c.raw && !AUTO[p]) return null
    if (!c.raw && !c.rows.length) return null
    return { t: t, v: SIGNED.test(p) ? sg(c.v) : String(c.v), rows: c.rows, note: c.f ? c.raw : c.raw ? "Typed in" : "Calculated. Type to override" }
}
const whyMod = k => ({ t: AB[k] + " modifier", v: sg(mod(k)), rows: [row("Score", String(score(k)), from("ab." + k + ".score"))], note: "Score minus 10, halved, rounded down" })
const whySkill = (k, n) => ({ t: n || AB[k] + " saving throw", v: sg(n ? skill(k, n) : save(k)), rows: n ? skillRows(k, n) : saveRows(k) })
const whyInit = () => ({ t: "Initiative", v: sg(init()), rows: initRows() })
function whySlots(l) {
    const t = S().table
    for (let i = lvl(); i > 0; i--) { const r = t[i]; if (r && r.some(v => v !== "" && v !== null && v !== undefined)) return { t: ORD[l] + " level slots", v: String(N(r[l])), rows: [], note: "Slot table, level " + i } }
    return { t: ORD[l] + " level slots", v: "0", rows: [], note: "The slot table is empty" }
}
// „Attack roll“ und „Saving throw“ einzeln an und aus
function toggleRoll(p, k) {
    const e = at(p), o = k === "atk" ? "save" : "atk", spell = "mat" in e
    if (!has(e, k) && !e.roll || e.roll === k) { setRoll(p, e.roll === k ? "" : k); if (at(p).when) ch(() => { delete at(p).when }); return }
    ch(s => {
        const e = at(p)
        if (e.roll === "both") {
            if (k === "atk") e.bonus = e.dc || []
            delete e.dc; dropNode(s, e.id + ".dc")
            if (e.when) delete e.when[k]
            e.roll = o
        } else {
            if (k === "save") e.dc = spell ? [{ k: "dc" }] : []
            else { e.dc = e.bonus; e.bonus = spell ? [{ k: "satk" }] : [] }
            e.roll = "both"
        }
    })
}
/* Magisch oder nicht, je Schadensart: mag = { "Slashing": true } neben types. Ohne Eintrag gilt die Vorgabe: Zauber magisch, der Rest nicht, Folgeaktionen wie ihr Eintrag */
const magDef = p => /^(spells|cantrips)\./.test(p)
function isMag(p, t) { const m = (at(p) || {}).mag; return m && typeof m[t] === "boolean" ? m[t] : magDef(p) }
function magToggle(p, t) { ch(() => { const e = at(p), v = !isMag(p, t); if (!e.mag) e.mag = {}; e.mag[t] = v }) }
function typeToggle(p, t) { ch(() => { const e = at(p); if (!e.types) e.types = []; const i = e.types.indexOf(t); if (i < 0) e.types.push(t); else { e.types.splice(i, 1); if (e.mag) delete e.mag[t] } }) }
// Nur was von der Vorgabe abweicht, wird dazugesagt
const tyName = (p, t) => isMag(p, t) === magDef(p) ? t : (isMag(p, t) ? "magical " : "nonmagical ") + t.toLowerCase()
const tyNames = p => ((at(p) || {}).types || []).map(t => tyName(p, t))
function whenToggle(p, k) { ch(() => { const e = at(p); if (!e.when) e.when = {}; if (typeof e.when[k] === "string") delete e.when[k]; else e.when[k] = "" }) }
// Ohne das, was nur manchmal dazukommt (PDF)
function totBase(path) { const e = own(path), was = e.sit; e.sit = []; const v = tot(path); if (was) e.sit = was; else delete e.sit; return v }
function whyPart(p, more) {
    if (p.k === "dice" || p.k === "flat") {
        const s = p.per ? "each level" + (more !== undefined ? ", × " + more : "") : p.l ? "from level " + p.l : p.k === "flat" ? "typed in" : "dice"
        return row(p.k === "dice" ? "Dice" : "Bonus", p.k === "flat" ? sg(N(p.v) * (p.per && more ? more : 1)) : p.per && more ? p.v.replace(/^\d+/, n => n * more) : p.v, s)
    }
    return gr(G[p.k === "ab" ? "ab" : p.k](p.v))
}
function whyTot(path, L) {
    if (!L && /\.fol\.dmg$/.test(path)) L = N(at(path.slice(0, -4)).l) || undefined
    const o = own(path), ps = at(path) || [], e = ROLL.test(path) ? own(path) : null, v = tot(path, L).replace("= ", "")
    if (!v) return null
    const more = scale(ps, o, L).more, on = live(ps, o, L).filter(p => !p.per || more)
    const rows = on.length || !e ? on.map(p => whyPart(p, more)) : [gr(isSave(path, e) ? G.dc() : G.satk())]
    for (const x of sits(path)) { const m = scale(x.dmg, o, L).more; for (const p of live(x.dmg, o, L)) if (!p.per || m) { const r = whyPart(p, m); rows.push(row(x.n || "Situational", r.v, r.n === "Dice" || r.n === "Bonus" ? "situational" : r.n + ", situational")) } }
    return { t: e ? (isSave(path, e) ? "Save against" : "To hit") : "Damage", v: v, rows: rows, note: "" }
}
// Hinweis an einer Link-Nummer: to ist die Quelle, leer an der Quelle selbst (me)
function whyLink(num, me, to) {
    const n = to || me, f = n.indexOf("f:") === 0, p = f ? pathOfNode(n) : "", w = f && p ? whyField(p) : null, e = f ? null : byId(n), txt = e && e.txt ? e.txt.trim().replace(/\s+/g, " ") : ""
    const l = e && !f ? listOf(n) : "", v = w ? w.v : e && e.bonus ? [hit(l + ".#" + n), tot(l + ".#" + n + ".dmg").replace("= ", "")].filter(Boolean).join(", ") : ""
    const used = to ? "" : "Used by: " + S().links.filter(l => l.b === me).map(l => nodeName(l.a)).join(", ")
    return { t: num + " · " + nodeName(n), v: v, rows: w ? w.rows : [], note: [txt.length > 160 ? txt.slice(0, 160) + "…" : txt, used].filter(Boolean).join("\n") }
}
function pathOfNode(n) {
    const q = n.slice(2), a = S().ac.find(e => q === e.id + ".v")
    if (a) return "ac.#" + a.id + ".v"
    const id = q.split(".")[0], l = listOf(id)
    return l ? l + ".#" + q : q
}
// Angriffs- oder Rettungswurf wählen: Spells und Cantrips tragen ihren Standard gleich als Baustein ein
function setRoll(p, v) {
    ch(() => {
        const e = at(p); e.roll = v
        if (!("mat" in e) || e.bonus.length > 1 || e.bonus.length && !/^(satk|dc)$/.test(e.bonus[0].k)) return
        e.bonus = v === "atk" ? [{ k: "satk" }] : v === "save" ? [{ k: "dc" }] : []
    })
}

/* ---- Bausteine eintippen ---- */
function parseTok0(v) {
    v = v.replace(/\s/g, "").replace("−", "-")
    return /^[+-]?\d{1,4}$/.test(v) ? { k: "flat", v: String(+v) } : /^\d{0,3}d\d{1,3}$/i.test(v) ? { k: "dice", v: (v[0].toLowerCase() === "d" ? "1" : "") + v.toLowerCase() } : null
}
function parseTok(v) {
    const g = /^\s*\+?\s*(.*?\d)[\s,]*(?:for\s+)?(?:each|per|every|pro|je|\/)\s*(?:additional\s+|extra\s+|spell\s+)*(?:slots?|lvls?|lv|levels?)\b.*$/i.exec(v)
    if (g) { const x = parseTok0(g[1]); if (x) x.per = true; return x }
    const m = /^(.*?\d)[\s,(]*(?:@|lvl?\.?|level|ab)\s*(\d{1,2})\)?\s*$/i.exec(v), x = parseTok0(m ? m[1] : v)
    if (x && m && +m[2]) x.l = +m[2]
    return x
}
const tokHints = q => { q = q.trim().toLowerCase(); return BL.filter(b => !q || (b.n + " " + b.s).toLowerCase().indexOf(q) >= 0).map(b => ({ n: b.n, s: String(bare(b) ? pv(b) : sg(pv(b))), t: b.v ? { k: b.k, v: b.v } : { k: b.k } })) }
function push(p, x) { ch(() => { if (!at(p)) setp(p, []); at(p).push(x) }) }
function drop(p, i) { ch(() => at(p).splice(i, 1)) }

/* ---- Zug: eine Action, eine Bonus action, eine Reaction, mit +1 mehr bis zum Ende des Zugs ---- */
const left = (k, s) => { const t = (s || S()).turn; return 1 + t[k + "x"] - t[k] }
function costOf(e, l) {
    if ("mat" in e) return /bonus/i.test(e.time) ? "b" : /reaction/i.test(e.time) ? "r" : /minute|hour/i.test(e.time) ? "" : "a"
    return e.act !== undefined && e.act !== null ? e.act : l === "atk" || l === "potions" ? "a" : ""
}
function spend(s, k) {
    if (!k) return ""
    if (left(k, s) < 1) return " · no " + TN[k].toLowerCase() + " was left this turn"
    s.turn[k]++
    return " · " + TN[k].toLowerCase() + " used"
}
// Extra Attack: Waffenangriffe mit Action. Was mit einem Spell oder Cantrip verknüpft ist, ist gezaubert und zählt nicht
// Der Zauber einer Attacke ist ihre erste Quelle oder eine mit demselben Namen. Hex, das nur zusätzlich am Schwert hängt, wird nicht gezaubert
function spellOf(e) {
    const a = S().links.filter(x => x.a === e.id).map(x => byId(x.b)), low = x => (x && x.name || "").trim().toLowerCase(), magic = x => !!x && /^(spells|cantrips)$/.test(listOf(x.id))
    return a.find(x => magic(x) && low(x) === low(e)) || (magic(a[0]) ? a[0] : null)
}
const counted = (l, e) => l === "atk" && costOf(e, l) === "a" && !spellOf(e)
const freeAtk = (l, e) => { const n = S().turn.xa; return n > 0 && counted(l, e) ? n : 0 }
function strike(s, l, e) {
    const c = counted(l, e)
    let m = ""
    if (c && s.turn.xa > 0) s.turn.xa--
    else { const free = left("a", s) > 0; m = spend(s, costOf(e, l)); if (c && free) s.turn.xa = Math.max(0, val("apa") - 1) }
    return m + (c && s.turn.xa ? " · " + s.turn.xa + (s.turn.xa > 1 ? " attacks" : " attack") + " left" : "")
}
function endTurn() {
    ch(s => { s.turn = Object.assign({}, TURN); for (const x of fols(s)) x.f.fresh = false; for (const e of s.atk.concat(s.spells, s.cantrips)) sitOff(e) })
    view.toast("New turn: action, bonus action and reaction are back")
}
const orb = (k, d) => ch(s => s.turn[k] = Math.max(0, s.turn[k] + d)), orbMore = k => ch(s => s.turn[k + "x"]++)

/* ---- Folgeaktion: ein Eintrag gibt eine Aktion, solange er läuft (Heat Metal).
   e.fol = {k: Kosten, name, dmg: eigene Bausteine oder leer für die des Eintrags, types, up: läuft, l: Slot, fresh: in diesem Zug begonnen} ---- */
function fols(s) { return flat(FOL.map(l => s[l].filter(e => e.fol).map(e => ({ e: e, p: l + ".#" + e.id, f: e.fol })))) }
const folDmg = p => { const e = at(p), f = e && e.fol; return !f ? "" : (f.dmg.length ? tot(p + ".fol.dmg") : e.dmg ? tot(p + ".dmg", N(f.l) || undefined) : "").replace("= ", "") }
const folName = e => e.fol.name || (e.name || "Entry") + " again"
function folTxt(p) { const e = at(p); if (!e || !e.fol) return ""; const d = folDmg(p), ty = tyNames(e.fol.types.length ? p + ".fol" : p); return [d && [d].concat(ty).join(" "), e.bonus ? hit(p) : ""].filter(Boolean).join(" · ") }
const folStart = (e, l) => { if (e.fol) Object.assign(e.fol, { up: true, l: l || "", fresh: true }) }
const folStop = e => { if (e.fol) Object.assign(e.fol, { up: false, l: "", fresh: false }) }
function folAdd(p) { ch(s => { const e = at(p); e.fol = { k: "b", name: "", dmg: [], types: [], up: !!s.conc && s.conc.id === e.id, l: "", fresh: false } }) }
function folRemove(p) { ch(s => { const e = at(p); delete e.fol; dropNode(s, e.id + ".fol") }) }
function folToggle(p) { ch(() => { const e = at(p); if (e.fol.up) folStop(e); else { e.fol.up = true; e.fol.fresh = false } }) }
function folUse(p) {
    const e = at(p), x = folTxt(p), fresh = e.fol.fresh
    let m
    ch(s => m = spend(s, e.fol.k))
    view.toast(folName(e) + (x ? " · " + x : "") + m + (fresh ? " · usually only from your next turn on" : ""), x || fresh ? 8000 : 3500)
}

/* ---- Effekte: {n: Name, d: Fuß bei Push und Pull, w: wann} ---- */
const WH = { fail: "on fail", success: "on success", hit: "on hit" }
const far = n => /^(push|pull)$/i.test(n)
const fxT = x => x.n + (x.d ? " " + x.d + " ft" : "") + (x.w ? " " + WH[x.w] : "")
const fxNames = f => [f.toLowerCase()].concat(FXA[f] || [])
// Selbst Geschriebenes aus allen Bögen, damit man es kein zweites Mal tippt
function fxOwn() {
    const o = []
    for (const c of camps) for (const s of [c.sheet].concat(c.notes.map(n => n.sheet))) if (s) for (const l of [s.atk, s.spells, s.cantrips]) for (const e of l || []) for (const x of e.fx || [])
        if (x.n && FX.indexOf(x.n) < 0 && !o.some(n => n.toLowerCase() === x.n.toLowerCase())) o.push(x.n)
    return o
}
function parseFx(v) {
    let s = v.trim(), w = "", d = ""
    const m = /[\s,(]+(?:on|if)\s+(?:an?\s+|the\s+)?(?:target\s+)?(fail|success|succe|save[ds]?$|hit)[a-z]*(?:\s+(?:save|saving throw))?\)?$/i.exec(s)
    if (m) { w = /^f/i.test(m[1]) ? "fail" : /^h/i.test(m[1]) ? "hit" : "success"; s = s.slice(0, m.index) }
    const f = /^(push|pull)(?:ed|s)?\s+(?:up to\s+)?(\d{1,3})\s*(?:ft\.?|feet|foot|')?$/i.exec(s)
    if (f) { s = f[1]; d = f[2] }
    if (!s) return null
    const n = FX.concat(fxOwn()).find(x => fxNames(x).indexOf(s.toLowerCase()) >= 0)
    return { n: n || s.charAt(0).toUpperCase() + s.slice(1), d: d, w: w }
}
function fxHits(v) { const q = v.trim().toLowerCase(); return ranked(FX.concat(fxOwn()).filter(f => fxNames(f).some(n => n.indexOf(q) >= 0)), f => fxNames(f).some(n => n.indexOf(q) === 0) ? 0 : 1) }
// Was Enter aus der Eingabe macht; ask: nachfragen, wie weit und wann
function fxFrom(v) {
    const x = parseFx(v), h = fxHits(v)
    if (!x) return null
    if (FX.concat(fxOwn()).indexOf(x.n) < 0 && !x.w && h.length && fxNames(h[0]).some(n => n.indexOf(v.trim().toLowerCase()) === 0)) x.n = h[0]
    const ask = far(x.n) && !x.d
    if (ask) x.d = "5"
    return { x: x, ask: ask }
}

/* ---- Spells ---- */
const spComp = e => [e.cv && "V", e.cs && "S", (e.cm || e.mat) && "M" + (e.mat ? " (" + e.mat + ")" : "")].filter(Boolean).join(", ")
const spDur = e => e.conc ? (e.dur ? "Concentration, " + e.dur : "Concentration") : e.dur
const concSrc = c => { const e = c.id && byId(c.id); return e ? (bySlot(e) ? ORD[slotLvl(e)] + " level spell" : kindOf(e.id)) : "" }
const spellInfo = p => { const e = at(p); return !e ? "" : [hit(p)].concat(e.fx.map(fxT), [e.time, e.range, spComp(e), e.dur]).filter(Boolean).join(" · ") }
// via: Weg der Attacke, mit der gezaubert wird. Dann gelten deren Kosten, Trefferwurf und Schaden, der Slot kommt vom Zauber
function useSpell(p, anchor, via) {
    const e = at(p), me = via ? at(via) : e, q = via || p, of = (x, l) => tot(x + ".dmg", l || undefined).replace("= ", "")
    const dmg = l => {
        if (!via) return of(p, l)
        if (me.dmg.some(x => x.per || x.l)) return of(via, l)
        const own = of(via), up = of(p, l)
        return own === of(p) ? up : own + (up !== of(p) ? " (the spell itself: " + up + ")" : "") // Schaden der Attacke von Hand geändert
    }
    const run = l => {
        const go = () => {
            const d = [dmg(l) && [dmg(l)].concat(tyNames(q)).join(" "), hit(q)].filter(Boolean)
            let m, w
            ch(s => {
                m = spend(s, via ? costOf(me, "atk") : costOf(e)); w = wake(s, e); folStart(e, l)
                if (via) { w = w.concat(wake(s, me)); folStart(me, l); sitOff(me) }
                if (l) s.used[l] = N(s.used[l]) + 1
                if (e.conc) s.conc = { id: e.id, name: e.name }
                sitOff(e)
            })
            view.toast((e.name || "Spell") + " cast" + (l ? " with a " + ORD[l] + " level slot" : "") + d.map(x => " · " + x).join("") + woke(w) + m, d.length || w.length ? 8000 : 3500)
        }
        if (e.conc && S().conc) view.ask({ title: "Concentration active. Overwrite?", text: "You are concentrating on " + (S().conc.name || "a spell") + ". Casting " + (e.name || "this spell") + " ends it.", yes: "Overwrite", cb: go })
        else go()
    }
    if (!e.lvl) return run(0)
    const hi = L9.filter(slots).reduce((a, b) => Math.max(a, b), 0), o = []
    for (let l = e.lvl; l <= hi; l++) { const m = slots(l), u = N(S().used[l]); if (m) o.push({ n: "Level " + l + (dmg(l) ? " · " + dmg(l) : ""), s: Math.max(0, m - u) + " of " + m + " left", l: l, off: u >= m }) }
    if (!o.length) o.push({ n: "No slots set for this level", off: true })
    o.push({ n: "Without a slot", s: "ritual, item", l: 0 })
    view.pick(anchor, { items: () => o, cb: x => run(x.l) })
}
function useEntry(p, anchor) {
    const l = p.split(".")[0], e = at(p), sp = l === "atk" ? spellOf(e) : null
    if (sp) return useSpell(pathOf(sp.id), anchor, p)
    const d = l === "atk" ? [hit(p), [tot(p + ".dmg").replace("= ", "")].concat(tyNames(p)).filter(Boolean).join(" ")].filter(Boolean).map(x => " · " + x).join("") : ""
    let m, w, o = ""
    ch(s => {
        w = wake(s, e); folStart(e); sitOff(e); m = strike(s, l, e)
        if (l === "potions" && N(e.amount) > 0) { e.amount = String(N(e.amount) - 1); o = ", " + e.amount + " left" }
    })
    view.toast((e.name || "Entry") + " used" + o + d + woke(w) + m, w.length || d ? 8000 : 3500)
}

/* ---- Bedingte Einträge der fünf Tabellen: e.cond = {id, name}, e.up sagt, ob er gilt. Beides leer heißt nur von Hand ---- */
const counts = e => !e.cond || !!e.up
const meets = (c, k) => !!k && (c.id ? c.id === k.id : !!c.name && c.name.toLowerCase() === (k.name || "").toLowerCase())
function follow(s, was) {
    const now = s.conc, key = k => k ? k.id + "|" + k.name : ""
    if (key(was) === key(now)) return
    for (const l of CTAB) for (const e of s[l]) if (e.cond) { if (meets(e.cond, now)) e.up = true; else if (meets(e.cond, was)) e.up = false }
    for (const x of fols(s)) { if (now && now.id === x.e.id) { if (!x.f.up) folStart(x.e) } else if (was && was.id === x.e.id) folStop(x.e) }
}
function wake(s, x) { return flat(CTAB.map(l => s[l])).filter(e => e.cond && meets(e.cond, x)).map(e => { e.up = true; return e.name }).filter(Boolean) }
function woke(a) { return a.length ? " · on: " + a.join(", ") : "" }
const condName = e => { const x = e.cond.id && byId(e.cond.id); return x && x.name || e.cond.name }
function pickCond(p, anchor) {
    const e = at(p), src = S().links.filter(l => l.a === e.id).map(l => l.b)
    const rank = x => src.indexOf(x.id) >= 0 ? 0 : x.e.conc ? 1 : /^(spells|cantrips)$/.test(x.l) ? 2 : 3
    view.pick(anchor, {
        search: true, placeholder: "Applies while … (spell, feature, own name)",
        items: v => [{ n: "Always", s: "never greyed out", c: null, on: !e.cond }, { n: "By hand", s: "only the switch", c: { id: "", name: "" }, on: !!e.cond && !e.cond.id && !e.cond.name }]
            .concat(ranked(entries().filter(x => CTAB.indexOf(x.l) < 0), rank).map(x => ({ n: x.n, s: (src.indexOf(x.id) >= 0 ? "its source · " : "") + (x.e.conc ? "concentration" : x.s), c: { id: x.id, name: x.n }, on: !!e.cond && e.cond.id === x.id })),
                v.trim() ? [{ n: v.trim(), s: "your own name", c: { id: "", name: v.trim() } }] : []),
        cb: x => ch(s => {
            const e = at(p)
            if (!x.c) { delete e.cond; delete e.up; return }
            const had = e.cond && e.up
            e.cond = x.c; e.up = x.c.id || x.c.name ? meets(x.c, s.conc) : !!had
        })
    })
}

/* ---- Schaden: Resistenz halbiert (abgerundet), dann verdoppelt Vulnerability, je einmal; Immunität gewinnt ---- */
const inName = n => DT.filter(t => new RegExp("\\b" + t + "\\b", "i").test(n))
const nonmag = n => /non-?\s?magic/i.test(n)
function owned() { // Liste von {t, half, no, dbl, nm}, in der Reihenfolge des Bogens
    const m = []
    for (const x of [["res", "half"], ["imm", "no"], ["vul", "dbl"]]) for (const e of S()[x[0]]) if (e.name.trim() && counts(e)) {
        const a = inName(e.name), nm = a.length > 0 && nonmag(e.name)
        for (const t of a.length ? a : [e.name.trim()]) {
            let o = m.find(o => o.t === t)
            if (!o) m.push(o = { t: t })
            if (nm) o.nm = true
            if (!nm || !ui.mag) o[x[1]] = true
        }
    }
    return m
}
const ofType = t => owned().find(o => o.t === t) || {}
const dmod = t => { const o = ofType(t); return o.no ? "0" : (o.half ? "½" : "") + (o.dbl ? "×2" : "") }
function taken(n) { const o = ofType(ui.dt); if (o.no) return 0; if (o.half) n = Math.floor(n / 2); return o.dbl ? n * 2 : n }
function dprev() { const n = Math.abs(N(ui.dmg)), o = ofType(ui.dt); return n && dmod(ui.dt) ? n + " → " + (o.half && o.dbl && !o.no ? Math.floor(n / 2) + " → " : "") + taken(n) : "" }
function applyHp(d) {
    const raw = Math.abs(N(ui.dmg))
    if (!raw) return false
    const n = d < 0 ? taken(raw) : raw, t0 = ui.dt, m0 = dmod(t0)
    ui.dmg = ""; ui.dt = ""; ui.mag = false
    if (d < 0 && m0) view.toast(raw + " " + t0 + " damage " + (m0 === "0" ? "ignored (immune)" : m0 === "½" ? "halved" : m0 === "×2" ? "doubled" : "halved, then doubled") + ": " + n)
    ch(s => {
        const h = s.hp
        if (d < 0) { const t = Math.min(val("hp.temp"), n); if (t) h.temp = String(val("hp.temp") - t); h.cur = String(Math.max(0, N(h.cur) - n + t)) }
        else h.cur = String(empty("hp.max") ? N(h.cur) + n : Math.min(val("hp.max"), N(h.cur) + n))
    })
    if (d < 0) view.hurt(n)
    return true
}

/* ---- Links und Quellen ---- */
const getWeb = n => (n.indexOf("f:") === 0 ? S().src[n.slice(2)] : (byId(n) || {}).link) || ""
function setWeb(n, v) { snap("web:" + n); if (n.indexOf("f:")) byId(n).link = v; else if (v) S().src[n.slice(2)] = v; else delete S().src[n.slice(2)]; view.changed(true); view.dirty() }
function dropNode(s, id) {
    const on = n => n === id || n.indexOf("f:" + id + ".") === 0
    s.links = s.links.filter(l => !on(l.a) && !on(l.b))
    for (const k in s.src) if (k.indexOf(id + ".") === 0) delete s.src[k]
}
// Was an einem Knoten zu zeigen ist: null oder {web, src: eigene Nummer, to: [{n, b}]}
function badge(n) {
    if (!C || !n) return null
    const L = S().links, o = L.find(l => l.b === n), a = L.filter(l => l.a === n), w = url(getWeb(n))
    return o || a.length || w ? { web: w, src: o ? o.n : 0, to: a.map(l => ({ n: l.n, b: l.b })) } : null
}
const linkBetween = (id, x) => S().links.find(l => l.a === id && l.b === x || l.b === id && l.a === x)
function toggleLink(id, x) {
    const o = linkBetween(id, x.id)
    ch(s => {
        if (o) s.links = s.links.filter(l => l !== o); else s.links.push({ n: nextLn(s, x.id), a: id, b: x.id })
        const me = byId(id)
        if (me && !me.name) me.name = x.n
    })
    view.toast(o ? "Link to " + x.n + " removed" : "Linked to " + x.n + ". The number " + linkBetween(id, x.id).n + " jumps there and back")
}
var FN = { name: "Character name", cls: "Class", level: "Level", prof: "Proficiency bonus", passive: "Passive perception", speed: "Speed", init: "Initiative", initM: "Initiative extra", race: "Race", subrace: "Subrace", subclass: "Subclass", "hp.cur": "Hit points (current)", "hp.max": "Hit points (max)", "hp.temp": "Hit points (temp)", "hd.die": "Hit dice per level", "hd.max": "Hit dice (max)", "hd.used": "Hit dice (used)", otherAtk: "Other attacks", apa: "Attacks per action", "rest.short": "Short rest", "rest.long": "Long rest", castAb: "Spellcasting ability", focus: "Spellcasting focus", dc: "Spell save DC", satk: "Spell attack bonus", maxPrep: "Max. spells prepared", pTool: "Tool proficiencies", pWeapon: "Weapon proficiencies", pArmor: "Armor proficiencies", appearance: "Character appearance", backstory: "Character backstory", feat: "Additional features & traits", lang: "Languages", traits: "Personality traits", bonds: "Bonds", ideals: "Ideals", flaws: "Flaws", allies: "Allies & organisations", carry: "Carrying capacity", tw: "Total weight", tworth: "Total worth", valuables: "Valuables", poss: "Other possessions" }
for (const m of MONEY) FN["money." + m[0]] = m[1]
function nodeName(n) {
    if (n.indexOf("f:")) return (byId(n) || {}).name || "Unnamed"
    const q = n.slice(2), k = q.split("."), h = k.shift(), up = x => x.charAt(0).toUpperCase() + x.slice(1)
    if (FN[q]) return FN[q]
    if (h === "ab") return AB[k[0]] + (k[1] === "save" ? " saving throws" : "")
    if (h === "skills") return k[0]
    if (h === "det") return up(k[0])
    if (h === "table") return !k.length ? "Slots per level" : k[1] ? "Level " + k[0] + ": " + ORD[k[1]] + " level slots" : "Slots at level " + k[0]
    if (h === "used") return ORD[k[0]] + " level slots used"
    const a = S().ac.find(e => e.id === h), e = byId(h)
    if (e && k[0] === "dc") return (e.name || "Unnamed") + " (save DC)"
    if (e && k[0] === "sit") return (e.name || "Unnamed") + " (situational damage)"
    return a ? (a.n || "Armor") + " (AC)" : e ? (e.name || "Unnamed") + " (" + k.join(" ") + ")" : up(k.join(" ") || h)
}
// Felder, die als Quelle in Frage kommen, in der Reihenfolge des Bogens
function fieldSources() {
    const p = ["name", "cls", "level", "prof"]
    for (const k in AB) p.push("ab." + k + ".score", "ab." + k + ".save", ...SK[k].map(n => "skills." + n))
    p.push("passive", "pTool", "pWeapon", "pArmor", ...MONEY.map(m => "money." + m[0]), ...S().ac.map(e => e.id + ".v"), "speed", "init", "initM", "hp.cur", "hp.max", "hp.temp", "apa", "otherAtk", "race", "subrace", "subclass", "rest.short", "hd.die", "hd.max", "hd.used", "rest.long", "appearance", "backstory", ...DET.map(k => "det." + k), "feat", "lang", "traits", "bonds", "ideals", "flaws", "allies", "carry", "tw", "tworth", "valuables", "poss", ...L9.map(n => "used." + n), "castAb", "focus", "dc", "satk", "maxPrep", "table")
    if (ui.table) for (let l = 1; l <= 20; l++) p.push("table." + l, ...L9.map(n => "table." + l + "." + n))
    return p.map(k => ({ n: nodeName("f:" + k), s: "Field", id: "f:" + k, l: "" }))
}
const inSenses = id => S().senses.some(e => linkBetween(e.id, id))
function addSense(id) {
    const e = byId(id)
    if (!e || S().senses.indexOf(e) >= 0) return
    if (inSenses(id)) return view.toast(e.name + " is already in Senses")
    const n = uid()
    ch(s => { s.senses.push({ id: n, name: e.name || "", txt: e.txt || "", link: e.link || "", open: true }); s.links.push({ n: nextLn(s, id), a: n, b: id }) })
    view.toast(e.name + " added to Senses. The original stays where it is")
    view.go(n)
}
function insertInto(a, b, path) {
    const e = byId(b), x = byId(a), add = (o, h) => [o, h].filter(Boolean).join(o ? "\n\n" : "")
    ch(() => {
        if (x) { x.txt = add(x.txt, e.txt); if (!x.name) x.name = e.name; x.open = true }
        else setp(path, add(at(path), e.name + (e.txt ? ": " + e.txt : "")))
    })
    view.toast(e.name + " inserted")
}
// Rechtsklick auf eine Nummer: me trägt sie, to ist die Quelle (oder leer, wenn me selbst die Quelle ist); path nur bei Textfeldern
function badgeMenu(me, to, path) {
    const o = [], s = S(), M = byId(me), E = byId(to || me)
    if (to && E && (M ? "txt" in M && !(E.txt && (M.txt || "").indexOf(E.txt) >= 0) : path)) o.push({ n: "Insert “" + (E.name || "entry") + "” here", f: () => insertInto(me, to, path) })
    const c = [E, M].find(e => e && s.senses.indexOf(e) < 0 && !inSenses(e.id))
    if (c) o.push({ n: "Insert “" + (c.name || "entry") + "” into Senses", f: () => addSense(c.id) })
    if (!to) {
        for (const l of s.links.filter(l => l.b === me)) o.push({ n: "Go to " + nodeName(l.a), f: () => view.go(l.a) })
        o.push({ n: "Remove all its links", f: () => ch(s => s.links = s.links.filter(l => l.b !== me)) })
        return o
    }
    const not = l => !(l.a === me && l.b === to)
    o.push({ n: "Go to the source", f: () => view.go(to) },
        { n: "Make this one the source", f: () => ch(s => { s.links = s.links.filter(not); s.links.push({ n: nextLn(s, me), a: to, b: me }) }) },
        { n: "Remove link", f: () => ch(s => s.links = s.links.filter(not)) })
    return o
}
// Eine Attacke nach einem anderen Eintrag benennen und dessen Werte übernehmen; ohne gewählten Slot zählt der Grad des Zaubers
function attackFrom(id) { return entries().filter(x => x.id !== id && !linkBetween(id, x.id)) }
function takeAttack(id, x) {
    ch(s => {
        const me = byId(id), e = x.e
        s.links.push({ n: nextLn(s, e.id), a: id, b: e.id })
        me.name = x.n
        if ("mat" in e) me.act = costOf(e)
        if (e.roll && !me.bonus.length) { me.roll = e.roll; me.sv = e.sv; if (!e.bonus.length) me.bonus = [{ k: e.roll === "save" ? "dc" : "satk" }]; if (e.dc) me.dc = copy(e.dc); if (e.when) me.when = copy(e.when) }
        if (!me.range && e.range) me.range = e.range
        for (const k of ["bonus", "dmg", "types", "fx"]) if (!me[k].length && e[k] && e[k].length) {
            const c = copy(e[k]) // auch „each lvl“: Eine verknüpfte Attacke zählt wie der Zauber den Slot
            me[k] = c
            if (k === "types") for (const t of c) if (isMag(pathOf(x.id), t)) { if (!me.mag) me.mag = {}; me.mag[t] = true }
        }
        if (!(me.sit || []).length && (e.sit || []).length) { me.sit = copy(e.sit); sitOff(me) }
    })
}

/* ---- Einträge ---- */
var ENTRY = {
    line: () => ({ name: "", link: "", txt: "", open: false }), ac: () => ({ n: "", v: "" }), feat: () => ({ name: "", link: "", txt: "", open: true }),
    thing: () => ({ name: "", txt: "", amount: "", worth: "", weight: "", att: false }), rsc: () => ({ name: "", max: "", used: 0 }),
    atk: () => ({ name: "", open: true, roll: "atk", sv: "", fx: [], bonus: [], dmg: [], types: [], range: "", txt: "" }), cre: () => ({ type: "", name: "", species: "" })
}
const newSpell = l => Object.assign({ name: "", open: true, bonus: [], dmg: [], types: [], txt: "", conc: false, prep: false }, SPF, { roll: "", sv: "", fx: [], lvl: l })
function add(l, k) { const e = /^spell/.test(k) ? newSpell(+k.slice(5)) : ENTRY[k](); e.id = uid(); ch(s => s[l].push(e)); return e.id }
function remove(l, id) { ch(s => { s[l] = s[l].filter(e => e.id !== id); dropNode(s, id) }); view.toast("Deleted. Ctrl+Z brings it back") }
// Zwischen den Features verschieben: Der Eintrag behält seine id, damit halten Links und Quellen
var FEATS = { raceF: "Race features", subF: "Subrace features", clsF: "Class features", sclF: "Subclass features" }
var PARTNER = { raceF: ["subF", "subrace"], subF: ["raceF", "race"], clsF: ["sclF", "subclass"], sclF: ["clsF", "class"] }
function moveTo(id, to) {
    const l = listOf(id), e = byId(id)
    if (!FEATS[l] || !FEATS[to] || l === to) return
    ch(s => { s[l] = s[l].filter(x => x.id !== id); s[to].push(e) })
    view.toast((e.name || "Entry") + " moved to " + FEATS[to])
}
function moveUp(l, id) { const i = S()[l].findIndex(e => e.id === id); if (i > 0) ch(s => s[l].splice(i - 1, 0, s[l].splice(i, 1)[0])) }
const isOpen = e => e.open !== false
// Auf- und Zuklappen ist kein Schritt zum Rückgängigmachen
function quiet(f) { f(); view.changed(true); view.dirty() }
function fold(p) { quiet(() => { const e = at(p); e.open = !isOpen(e); if (e.id === ui.edit) ui.edit = null }) }
const ofLevel = (l, n) => S()[l].filter(e => !n || e.lvl === n)
function foldAll(l, n) { quiet(() => { const a = ofLevel(l, n), o = !a.some(isOpen); for (const e of a) e.open = o; ui.edit = null }) }
const toggle = p => ch(() => setp(p, !at(p))), put = (p, v) => ch(() => setp(p, v))
function inc(p, d, max) { const v = N(at(p)) + d; if (v < 0) return; if (d > 0 && max !== "" && v > max) return view.toast("All used up"); put(p, v) }
const setSkill = (n, v) => ch(s => s.skills[n] = s.skills[n] === v ? v - 1 : v)
const setCast = k => ch(s => s.castAb = s.castAb === k ? "" : k), setDeath = (k, i) => ch(s => s.ds[k] = s.ds[k] === i ? i - 1 : i)
const resetSlots = () => ch(s => s.used = s.used.map(() => 0))
function hitDie(reset) {
    if (reset) return ch(s => s.hd.used = 0)
    const m = hdMax()
    if (m !== "" && N(S().hd.used) >= N(m)) return view.toast("No hit dice left")
    ch(s => s.hd.used = N(s.hd.used) + 1)
}
function rest(k) {
    const r = S().rest.slots === k || S().rest.slots === "both"
    ch(s => { if (r) s.used = s.used.map(() => 0); if (k === "long") { if (!empty("hp.max")) s.hp.cur = String(val("hp.max")); s.ds = { s: 0, f: 0 } } })
    view.toast((k === "long" ? "Long rest: HP full" : "Short rest") + (r ? ", spell slots refilled" : ", spell slots unchanged") + ". Ctrl+Z undoes it")
}
var FULL = [0, "2", "3", "42", "43", "432", "433", "4331", "4332", "43331", "43332", "433321", "433321", "4333211", "4333211", "43332111", "43332111", "433321111", "433331111", "433332111", "433332211"]
function preset(k) {
    const row = s => [""].concat(String(s).split(""))
    ch(s => {
        s.table = {}
        if (k !== "none") for (let l = 1; l <= 20; l++) {
            if (k === "full") s.table[l] = row(FULL[l])
            if (k === "half") s.table[l] = l > 1 ? row(FULL[Math.ceil(l / 2)]) : ["", "0"]
            if (k === "pact") { const r = ["", "", "", "", "", ""]; r[Math.min(5, Math.ceil(l / 2))] = String(l < 2 ? 1 : l < 11 ? 2 : l < 17 ? 3 : 4); s.table[l] = r }
        }
        if (k === "pact") s.rest.slots = "both"
    })
}
const typeHints = (p, q) => {
    const m = /\.(time|range|dur)$/.exec(p), a = m ? /^atk/.test(p) ? REACH : SG[m[1]] : DT.concat(/^(res|vul|imm)\./.test(p) ? ["Nonmagical bludgeoning, piercing, slashing"] : [])
    q = q.trim().toLowerCase()
    return a.filter(t => t.toLowerCase().indexOf(q) >= 0 && t.toLowerCase() !== q)
}
const toc = () => [["ab", "Abilities", 0], ["money", "Currency", 1], ["ac", "Armor class", 1], ["res", "Resistances", 1], ["hp", "Hit points", 1], ["atk", "Attacks", 1], ["senses", "Senses", 1], ["racef", "Features", 1], ["short", "Rests", 1], ["look", "Character", 0], ["story", "Backstory", 1], ["magic", "Inventory", 0], ["tools", "Equipment", 1], ["can", "Spellcasting", 0], ["slots", "Spell slots", 1]]
    .concat(L9.filter(n => n < 2 || S().spells.some(e => e.lvl === n) || slots(n)).map(n => ["l" + n, ORD[n] + " level", 1]), S().creatures.length ? [["cre", "Creatures", 0]] : [])

/* ---- Concentration ---- */
function pickConc(anchor) {
    view.pick(anchor, {
        search: true, placeholder: "Own name, or search the sheet…", empty: "Type a name and press Enter.",
        items: v => entries().map(x => ({ n: x.n, s: x.s, id: x.id })).concat(v.trim() ? [{ n: v.trim(), s: "your own name", id: "" }] : []),
        cb: x => { ch(s => s.conc = { id: x.id, name: x.n }); view.toast("Concentrating on " + x.n) }
    })
}
const endConc = () => ch(s => s.conc = null)

/* ---- Notizen ---- */
const strs = o => typeof o === "string" ? [o] : o && typeof o === "object" ? flat(Object.keys(o).map(k => /^(id|a|b|k|portrait|type|castAb|pb)$/.test(k) ? [] : strs(o[k]))) : []
const noteTitle = n => (n.type === "sheet" ? n.sheet.name || "Unnamed character" : n.title) || "Untitled"
const noteText = n => [noteTitle(n), n.tags.join(" ")].concat(n.type === "sheet" ? strs(n.sheet) : [n.text]).join("\n")
function noteHits() {
    const q = ui.q.trim().toLowerCase()
    return home().notes.filter(n => (!ui.tag || n.tags.indexOf(ui.tag) >= 0) && (!q || noteText(n).toLowerCase().indexOf(q) >= 0)).map(n => {
        let sn = ""
        if (q) { const t = noteText(n), i = t.toLowerCase().indexOf(q); sn = esc(t.slice(Math.max(0, i - 25), i)) + "<font color=\"#ffd866\">" + esc(t.slice(i, i + q.length)) + "</font>" + esc(t.slice(i + q.length, i + q.length + 40)) }
        return { id: n.id, t: noteTitle(n), sub: sn || esc(n.type === "sheet" ? "Character sheet" : n.tags.join(", ") || "Note") }
    })
}
const usedTags = () => uniq(flat(home().notes.map(n => n.tags))), allTags = () => uniq(TAGS.concat(usedTags()))
function newNote(kind) {
    snap()
    const n = kind === "sheet" ? { id: uid(), type: "sheet", tags: [], sheet: newSheet() } : { id: uid(), type: "md", title: "", tags: ui.tag ? [ui.tag] : [], text: "" }
    C.notes.unshift(n); ui.note = n.id; ui.q = ""; ui.prev = false
    view.changed(true); view.dirty()
}
function deleteNote() { snap(); C.notes = C.notes.filter(n => n.id !== ui.note); ui.note = null; view.changed(true); view.dirty(); view.toast("Deleted. Ctrl+Z brings it back") }
function toggleTag(t) { snap(); const g = note().tags, i = g.indexOf(t); if (i < 0) g.push(t); else g.splice(i, 1); view.changed(true); view.dirty() }
// Beim Öffnen aus einer Suche: Einträge mit Treffern aufklappen
function unfoldHits() { const q = ui.q.trim().toLowerCase(), n = note(); if (q && n && n.type === "sheet") for (const l of LK) for (const e of S()[l[0]]) if (e.open === false && strs(e).join(" ").toLowerCase().indexOf(q) >= 0) e.open = true }
function noteFile(n, pic) { return (n.tags.length ? "---\ntags: [" + n.tags.join(", ") + "]\n---\n" : "") + "# " + n.title + "\n\n" + n.text.replace(/\(img:(\w+)\)/g, (_, i) => "(" + pic(i) + ")") }
// Markdown als HTML, wie Qts Rich Text es kann; pic(id) gibt die Adresse eines Bildes und seine Breite
function md(src, pic) {
    const inl = t => {
        const keep = [], k = h => "\u0001" + (keep.push(h) - 1) + "\u0002"
        t = t.replace(/`([^`]+)`/g, (_, c) => k("<code style=\"background-color:#17222a\">&nbsp;" + esc(c) + "&nbsp;</code>"))
            .replace(/!\[([^\]]*)\]\(img:(\w+)\)/g, (_, a, i) => { const p = pic(i); return k(p ? "<img src=\"" + p.u + "\" width=\"" + p.w + "\">" : "<i>image missing</i>") })
            .replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (m, a, u) => url(u) ? k("<a style=\"color:#5ee8d2\" href=\"" + esc(url(u)) + "\">" + esc(a) + "</a>") : m)
        t = esc(t).replace(/\*\*(.+?)\*\*/g, "<b>$1</b>").replace(/\*(.+?)\*/g, "<i>$1</i>").replace(/~~(.+?)~~/g, "<s>$1</s>")
        return t.replace(/\u0001(\d+)\u0002/g, (_, i) => keep[i])
    }
    const block = s => "<pre style=\"background-color:#17222a\">" + esc(s) + "</pre>"
    let o = "", li = "", pre = null
    const end = () => { if (li) { o += "</" + li + ">"; li = "" } }
    for (const l of String(src || "").split("\n")) {
        let m
        if (/^```/.test(l)) { if (pre === null) { end(); pre = "" } else { o += block(pre); pre = null } continue }
        if (pre !== null) { pre += l + "\n"; continue }
        if ((m = l.match(/^(#{1,6})\s+(.*)/))) { end(); o += "<h" + m[1].length + ">" + inl(m[2]) + "</h" + m[1].length + ">" }
        else if ((m = l.match(/^\s*(?:[-*]|(\d+)\.)\s+(.*)/))) { const t = m[1] ? "ol" : "ul"; if (li !== t) { end(); o += "<" + t + ">"; li = t } o += "<li style=\"line-height:130%\">" + inl(m[2]).replace(/^\[( |x)\]/i, (_, x) => x === " " ? "☐" : "☑") + "</li>" }
        else if (/^---+\s*$/.test(l)) { end(); o += "<hr>" }
        else if ((m = l.match(/^>\s?(.*)/))) { end(); o += "<table width=\"100%\" cellspacing=\"0\"><tr><td width=\"3\" style=\"background-color:#5ee8d2\"></td><td style=\"color:#bccdd0; padding-left:12px\">" + inl(m[1]) + "</td></tr></table>" }
        else { end(); if (l.trim()) o += (/\(img:/.test(l) ? "<p>" : "<p style=\"line-height:130%\">") + inl(l) + "</p>" }
    }
    end(); if (pre !== null) o += block(pre)
    return o
}

/* ---- Kampagnen und .dnd ---- */
const imgIds = c => uniq([c.cover, c.bg, c.sheet.portrait].concat(flat(c.notes.map(n => {
    if (n.type === "sheet") return [n.sheet.portrait]
    const r = [], re = /\(img:(\w+)\)/g
    for (let m; (m = re.exec(n.text));) r.push(m[1])
    return r
}))).filter(Boolean))
function open(id) { C = camps.find(c => c.id === id) || null; und = []; red = []; lk = ""; ui = blankUi(); view.changed(true) }
function close() { C = null; ui = blankUi(); view.changed(true) }
function create(name) { const c = newCamp(name.trim() || "New campaign"); camps = camps.concat([c]); return c }
function forget(id) { camps = camps.filter(c => c.id !== id); view.changed(true) }
// Text einer .dnd: gibt {camp, images} oder null. images: {id: "data:image/…;base64,…"}
function parseDnd(text) {
    let d
    try { d = JSON.parse(text) } catch (e) { return null }
    if (!d || d.format !== "nocta-sheets" || !d.campaign || !d.campaign.sheet) return null
    const c = Object.assign(newCamp("Imported"), d.campaign), images = {}
    if (!/^\w+$/.test(c.id)) c.id = uid()
    for (const k in d.images || {}) if (/^\w+$/.test(k) && /^data:image\/[\w+.-]+;base64,/.test(d.images[k])) images[k] = d.images[k]
    return { camp: full(c), images: images }
}
function adopt(c) { if (camps.some(x => x.id === c.id)) camps = camps.map(x => x.id === c.id ? c : x); else camps = camps.concat([c]) }

// Rechnungen in Zahlenfeldern (D-234): „8+prof+wis“ steht so im Bogen, gezeigt wird das Ergebnis. Lädt vor index.html, rechnet mit dessen Funktionen
const FX_STRICT = /^(prof|passive|dc|satk|initM|hp\.(max|temp)|hd\.max|ab\.\w+\.score)$/, FX_LOOSE = /^(ac\.\d+\.v|resources\.\d+\.max|maxPrep|apa|speed|carry|tw|tworth)$/;
const FX_SIGN = /^(prof|satk|initM)$/;
const fxField = (p) => FX_STRICT.test(p || "") || FX_LOOSE.test(p || "");
const fxInt = (v) => { const n = parseInt(v, 10); return isNaN(n) ? 0 : n; };

// Alle Namen: [was eingesetzt wird, Beschriftung, Wert, weitere Schreibweisen]
let fxList = null;
const fxNames = () => fxList ||= [
  ["prof", "Proficiency bonus", () => prof(), "proficiency"],
  ...Object.entries(AB).map(([k, n]) => [k, n + " modifier", () => mod(k), n]),
  ["level", "Character level", () => lvl(), "lvl"],
  ["spell", "Spellcasting modifier", () => smod(), "spell mod", "spellcasting", "spell modifier"],
  ["satk", "Spell attack bonus", () => satk(), "spell attack"],
  ["dc", "Spell save DC", () => dc(), "save dc"],
  ["ac", "Armor class", () => { const i = S().ac.findIndex((e) => e.v !== ""); return i < 0 ? 0 : fval(`ac.${i}.v`); }],
  ["init", "Initiative", () => mod("dex") + fval("initM")],
  ["passive", "Passive perception", () => fval("passive", AUTO.passive)],
  ["speed", "Speed", () => fval("speed")],
  ["max hp", "Hit points (max)", () => fval("hp.max"), "hp max"],
  ["hp", "Hit points (current)", () => fxInt(S().hp.cur), "current hp"],
  ["temp hp", "Hit points (temp)", () => fval("hp.temp"), "hp temp"],
  ...Object.entries(SK).flatMap(([a, l]) => l.map((n) => [n.toLowerCase(), n, () => skill(a, n)])),
  ...Object.entries(AB).flatMap(([k, n]) => [[k + " save", n + " saving throw", () => mod(k) + (S().ab[k].save ? prof() : 0), n + " save"], [k + " score", n + " score", () => fval(`ab.${k}.score`), n + " score"]]),
];
let fxKeys = null;
const fxKey = () => fxKeys ||= fxNames().flatMap((x) => [x[0], x[1], ...x.slice(3)].map((n) => [n.toLowerCase(), x[2]])).sort((a, b) => b[0].length - a[0].length);

let fxDeep = 0;
const fxBusy = new Set();
// null: keine Rechnung. Sonst {v} oder {err}
function calc(raw) {
  const t = String(raw ?? "").trim().toLowerCase().replace(/[−–]/g, "-").replace(/×/g, "*").replace(/\s+/g, " ");
  if (!t || /^[+-]? ?\d+$/.test(t) || /^\d+ ?\/ ?\d+$/.test(t)) return null;
  let i = 0;
  const ws = () => { while (t[i] === " ") i++; }, eat = (c) => { ws(); if (t[i] !== c) return false; i++; return true; }, bad = (m) => { throw m; };
  const parts = [];
  let lvlIn = 0;
  const term = (sign) => { ws(); const a = i, v = sign * mul(); if (lvlIn === 1) parts.push([t.slice(a, i).trim(), v]); return v; };
  const sum = () => { lvlIn++; let v = term(1); for (;;) if (eat("+")) v += term(1); else if (eat("-")) v += term(-1); else { lvlIn--; return v; } };
  const mul = () => { let v = one(); for (;;) if (eat("*")) v *= one(); else if (eat("/")) { const d = one(); if (!d) bad("Cannot divide by 0"); v /= d; } else return v; };
  const one = () => {
    if (eat("-")) return -one();
    if (eat("+")) return one();
    if (eat("(")) { const v = sum(); return eat(")") ? v : bad("A ) is missing"); }
    const r = t.slice(i), n = /^\d+(\.\d+)?/.exec(r), f = /^(min|max) ?\(/.exec(r);
    if (n) { i += n[0].length; return +n[0]; }
    if (f) { i += f[0].length; const a = [sum()]; while (eat(",") || eat(";")) a.push(sum()); return eat(")") ? Math[f[1]](...a) : bad("A ) is missing"); }
    const k = fxKey().find(([k]) => r.startsWith(k) && !/^[\p{L}\d]/u.test(r.slice(k.length)));
    if (!k) bad(r ? "I do not know “" + (/^[\p{L} ]+/u.exec(r)?.[0].trim() || r[0]) + "”" : "Something is missing at the end");
    i += k[0].length;
    return k[1]();
  };
  fxDeep++;
  try {
    const v = sum(); ws();
    if (i < t.length) bad("I do not know “" + t.slice(i) + "”");
    return { v: Math.floor(v + 1e-9), parts };
  } catch (e) {
    if (typeof e !== "string") throw e;
    if (e === "loop" && fxDeep > 1) throw e;
    return { err: e === "loop" ? "This goes in a circle" : e };
  } finally { fxDeep--; }
}
const calcAt = (p, v) => (FX_LOOSE.test(p) && /^\s*\d+\s*[-–−]\s*\d+\s*$/.test(v) ? null : calc(v)); // „10-20“ ist dort ein Bereich
// Wert eines Feldes im offenen Bogen. Leer, falsch oder auf sich selbst bezogen: der automatische Wert, wenn es einen gibt
function fval(p, auto) {
  const v = at(p, S());
  if (v === "" || v == null) return auto ? +auto() : 0;
  if (fxBusy.has(p)) { if (auto) return +auto(); throw "loop"; }
  fxBusy.add(p);
  try { const c = calcAt(p, v); return !c ? fxInt(v) : !c.err ? c.v : auto ? +auto() : FX_STRICT.test(p) ? 0 : fxInt(v); } finally { fxBusy.delete(p); }
}
const fxOwn = (p, v) => { fxBusy.add(p); try { return calcAt(p, v); } finally { fxBusy.delete(p); } };
// Was ein Feld zeigt, wenn man nicht darin schreibt: {t: Text, f: ist eine Rechnung, err}
function fxSee(p) {
  const v = at(p), c = fxField(p) ? fxOwn(p, v) : null;
  if (!c) return { t: String(v ?? "") };
  if (c.err) return { t: String(v), err: FX_STRICT.test(p) || /[+*/(×−-]\s*$/.test(v) || /circle/.test(c.err) ? c.err : "" };
  return { t: FX_SIGN.test(p) ? sg(c.v) : String(c.v), f: true };
}
const fxText = (p) => fxSee(p).t;
function fxPaint(el) {
  const p = el.dataset.b, s = fxSee(p), on = document.activeElement === el, t = on ? String(at(p) ?? "") : s.t;
  if (el.value !== t) el.value = t;
  el.classList.toggle("fxv", !!s.f);
  el.classList.toggle("fxe", !!s.err && !on);
}
const fxAll = () => { for (const e of $$(".sheet [data-b]")) if (fxField(e.dataset.b)) fxPaint(e); };

// Vorschläge: ab einem Rechenzeichen oder Buchstaben, oben steht das Ergebnis
let fxAt = -1;
function fxPopup(el) {
  const v = el.value.slice(0, el.selectionStart ?? undefined), tail = /[^+*/(,;×−-]*$/.exec(v)[0], q = tail.trim().toLowerCase(), op = /[+*/(×−-]\s*$/.test(v) && v.trim().length > 1;
  if (/^[+-]?\s*\d*$/.test(el.value.trim()) || !/[\p{L}+*/(×−-]/u.test(el.value) || (FX_LOOSE.test(el.dataset.b) && /^\s*\d+\s*\p{L}/u.test(el.value))) return $("#pop") && popA === el && closePop();
  const c = fxOwn(el.dataset.b, el.value), same = fxKey().some(([k]) => k === q), open = op || /\p{L}/u.test(q);
  const f = open && !same ? fxNames().filter((x) => [x[0], x[1], ...x.slice(3)].some((n) => n.toLowerCase().includes(q))) : [];
  f.sort((a, b) => (b[0].startsWith(q) || b[1].toLowerCase().startsWith(q)) - (a[0].startsWith(q) || a[1].toLowerCase().startsWith(q)));
  const val = (x) => { try { return String(x[2]()); } catch { return ""; } };
  const p = pop(el, `<p class="fxr">${c && !c.err ? "= <b>" + c.v + "</b>" : esc(op ? "Pick a value or type a number" : c?.err || "")}</p>` + f.map((x) => `<button class="o" data-k="${x[0]}">${esc(x[1])}<small>${esc(x[0])} · ${val(x)}</small></button>`).join(""));
  fxAt = -1;
  p.onmousedown = (e) => e.preventDefault();
  p.onclick = (e) => {
    const b = e.target.closest(".o"), rest = el.value.slice(v.length);
    if (!b) return;
    const s = v.slice(0, v.length - tail.length) + (/^\s/.test(tail) ? " " : "") + b.dataset.k;
    el.value = s + rest;
    el.setSelectionRange(s.length, s.length);
    el.dispatchEvent(new Event("input", { bubbles: true }));
  };
}
document.addEventListener("focusin", (e) => { const p = e.target.dataset?.b; if (C && fxField(p) && e.target.closest(".sheet")) { const n = e.target.selectionStart, all = e.target.selectionEnd > n; fxPaint(e.target); if (e.target.classList.contains("fxv") && !restoring) all ? e.target.select() : e.target.setSelectionRange(e.target.value.length, e.target.value.length); } });
document.addEventListener("focusout", (e) => { const p = e.target.dataset?.b; if (C && (fxField(p) || e.target.dataset?.lk)) setTimeout(() => { if (C && e.target.isConnected) { if (fxField(p)) fxPaint(e.target); if (popA === e.target) closePop(); } }); });
document.addEventListener("keydown", (e) => {
  const t = e.target;
  if (!C || (!fxField(t.dataset?.b) && !t.dataset?.lk)) return;
  const o = popA === t ? $$("#pop .o") : [];
  if (o.length && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
    e.preventDefault();
    fxAt = (fxAt + (e.key === "ArrowDown" ? 1 : -1) + o.length + (fxAt < 0 && e.key === "ArrowUp" ? 1 : 0)) % o.length;
    o.forEach((x, i) => x.classList.toggle("hi", i === fxAt)); o[fxAt].scrollIntoView({ block: "nearest" });
  } else if (e.key === "Enter" || (e.key === "Tab" && fxAt >= 0)) {
    if (o.length && (fxAt >= 0 || (!t.dataset.lk && fxOwn(t.dataset.b, t.value)?.err))) { e.preventDefault(); o[Math.max(0, fxAt)].click(); } else if (e.key === "Enter") t.blur();
  }
});

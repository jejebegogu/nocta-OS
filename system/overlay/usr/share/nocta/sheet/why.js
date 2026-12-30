// Mauszeiger auf einer Zahl: was sie ist und woher sie kommt (D-234), z. B. „STR +3, Strength 17“
const whyRow = { // Teil, Wert, Herkunft
  ab: (k) => [k.toUpperCase(), sg(mod(k)), `${AB[k]} ${fval(`ab.${k}.score`)}`],
  prof: (x = 1) => ["Proficiency" + (x > 1 ? " ×2" : ""), sg(prof() * x), S().prof !== "" ? "your own value" : "level " + lvl()],
  spell: () => (S().castAb ? whyRow.ab(S().castAb) : ["Spellcasting ability", "+0", "none picked"]),
};
const whyMini = (rows) => rows.map((r) => (r[0] === "Base" || r[0] === "Number" ? r[1] : r[0] + " " + r[1])).join(", ");
// Woraus sich ein benannter Wert zusammensetzt
const whyAuto = {
  prof: () => [["Level", lvl(), "+2, one more every 4 levels"]],
  dc: () => [["Base", 8, ""], whyRow.prof(), whyRow.spell()],
  satk: () => [whyRow.prof(), whyRow.spell()],
  passive: () => [["Base", 10, ""], ...whySkill("wis", "Perception")],
  "hd.max": () => (S().hd.die ? [["Hit dice per level", S().hd.die, ""], ["Level", lvl(), ""]] : []),
};
const whySkill = (a, n) => [whyRow.ab(a), ...(S().skills[n] ? [whyRow.prof(S().skills[n])] : [])];
const whySave = (k) => [whyRow.ab(k), ...(S().ab[k].save ? [whyRow.prof()] : [])];
const whyInit = () => [whyRow.ab("dex"), ...(fval("initM") ? [["Initiative extra", sg(fval("initM")), whyMini(whyField("initM", 1))]] : [])];
// Zeilen eines Feldes; deep: nur noch als Herkunft einer anderen Zeile, nicht weiter hinein
function whyField(p, deep) {
  const raw = at(p, S()), c = raw === "" || raw == null ? null : fxOwn(p, String(raw));
  if (whyAuto[p] && (raw === "" || raw == null || c?.err)) return whyAuto[p]();
  if (!c || c.err) return [];
  return c.parts.map(([t, v]) => whyTerm(t, v, deep));
}
const whyPath = { dc: "dc", satk: "satk", prof: "prof", passive: "passive", speed: "speed", "max hp": "hp.max", "temp hp": "hp.temp" };
function whyTerm(t, v, deep) {
  const key = fxKey().find(([k]) => k === t), n = key && fxNames().find((x) => x[2] === key[1]), val = Math.round(v * 100) / 100, s = (val < 0 ? "−" : "+") + Math.abs(val);
  if (!n) return [/^[\d.]+$/.test(t) ? "Number" : t.replace(/\b(str|dex|con|int|wis|cha)\b/g, (x) => x.toUpperCase()), /^[\d.]+$/.test(t) && val >= 0 ? String(val) : s, ""];
  const k = n[0], own = deep ? null : fxNote(k);
  if (AB[k]) return [k.toUpperCase(), s, whyRow.ab(k)[2]];
  if (k === "prof") return ["Proficiency", s, whyRow.prof()[2]];
  if (k === "spell") return S().castAb ? [S().castAb.toUpperCase(), s, whyRow.spell()[2]] : ["Spellcasting ability", s, "none picked"];
  return [n[1], s, own || ""];
}
const fxNote = (k) => {
  const ab = Object.keys(AB).find((a) => k === a + " save"), sk = Object.entries(SK).flatMap(([a, l]) => l.map((n) => [a, n])).find(([, n]) => n.toLowerCase() === k);
  return whyMini(ab ? whySave(ab) : sk ? whySkill(...sk) : k === "init" ? whyInit() : whyPath[k] ? whyField(whyPath[k], 1) : []);
};
// Ein Baustein bei Angriff oder Schaden
const whyChip = (p) => {
  const at = p.per ? "each level above" : p.l ? "from level " + p.l : "";
  if (p.k === "ab") return whyRow.ab(p.v);
  if (p.k === "prof") return whyRow.prof();
  if (p.k === "spell") return whyRow.spell();
  if (p.k === "satk") return ["Spell attack", sg(satk()), whyMini(whyField("satk", 1))];
  if (p.k === "dc") return ["Spell save DC", dc(), whyMini(whyField("dc", 1))];
  if (p.k === "lvl") return ["Level", sg(lvl()), ""];
  return p.k === "dice" ? ["Dice", p.v, at] : ["Number", sg(fxInt(p.v)), at];
};
const whyTot = (path) => {
  const e = path.endsWith(".bonus") ? at(path.slice(0, -6)) : null, o = own(path), ps = grown(at(path) || [], o);
  if (/\.dc$/.test(path) && !ps.length) return [whyChip({ k: "dc" })];
  if (!ps.length && e?.roll) return e.roll === "save" ? [whyChip({ k: "dc" })] : "mat" in e ? [whyChip({ k: "satk" })] : [];
  return [...ps.map(whyChip), ...(/^\w+\.\d+\.dmg$/.test(path) ? sitOn(o).flatMap((x) => grown(x.dmg, o).map((y) => { const r = whyChip(y); return [sitT(x), r[0] === "Dice" || r[0] === "Number" ? r[1] : r[0] + " " + r[1], "situational"]; })) : [])];
};

// Kopf, Wert und Zeilen zu einer Quelle oder einem Ziel (Knoten wie in links)
function whyNode(n) {
  if (!n.startsWith("f:")) {
    const e = byId(n), l = e && LK.find(([l]) => S()[l].includes(e))?.[0], p = l + "." + S()[l]?.indexOf(e);
    if (!e) return null;
    const v = [e.roll ? hit(p) : "", e.dmg?.length ? tot(p + ".dmg").replace("= ", "") : ""].filter(Boolean).join(", "), t = (e.txt || "").trim().replace(/\s+/g, " ");
    return { h: nodeName(n), v, rows: [], p: t.length > 170 ? t.slice(0, 170) + " …" : t };
  }
  const q = n.slice(2), k = q.split(".");
  if (k[0] === "init") return { h: "Initiative", v: comp("init"), rows: whyInit() };
  if (k[0] === "skills") { const a = Object.keys(SK).find((a) => SK[a].includes(k[1])); return { h: k[1], v: sg(skill(a, k[1])), rows: whySkill(a, k[1]) }; }
  if (k[0] === "ab" && k[2] === "save") return { h: AB[k[1]] + " save", v: comp("save:" + k[1]), rows: whySave(k[1]) };
  const e = byId(k[0]) || S().ac.find((x) => x.id === k[0]), l = e && Object.keys(S()).find((l) => Array.isArray(S()[l]) && S()[l].includes(e)), p = e ? [l, S()[l].indexOf(e), ...k.slice(1)].join(".") : q;
  return whyAt(p, e && l === "ac" ? e.n || "Armor class" : nodeName(n));
}
function whyAt(p, h) {
  const v = at(p);
  if (/\.(bonus|dmg|dc)$/.test(p) && Array.isArray(v)) return { h, v: tot(p).replace("= ", ""), rows: whyTot(p) };
  if (v !== null && typeof v === "object") return { h, v: "", rows: [] };
  if (p === "castAb") return { h, v: AB[v] || "none", rows: [] };
  if (/^ab\.\w+\.score$/.test(p)) h = AB[p.split(".")[1]] + " score";
  if (!fxField(p)) return { h, v: String(v ?? "").slice(0, 60), rows: [] };
  const s = fxSee(p), empty = v === "" || v == null, a = p === "hd.max" ? AUTO.hdmax() : AUTO[p]?.();
  return { h, v: empty || s.err ? String(a ?? "") : s.t, rows: whyField(p), er: s.err, src: s.f ? String(v) : "" };
}

// Welche Zahl liegt unter dem Zeiger?
function whyOf(t) {
  const ln = t.closest(".ln");
  if (ln) {
    const me = ln.dataset.me, src = ln.classList.contains("src"), n = +ln.textContent, L = S().links, w = whyNode(src ? me : L.find((l) => l.a === me && l.n === n)?.b || "");
    if (w) { w.h = n + " · " + w.h; if (src) w.use = [...new Set(L.filter((l) => l.b === me).map((l) => nodeName(l.a)))].join(", "); }
    return w && [ln, w];
  }
  const chip = t.closest(".chip:not(.fx):not(.ty)"), tk = chip?.closest(".tok[data-f]");
  if (tk) { const x = at(tk.dataset.f)?.[[...tk.querySelectorAll(".chip")].indexOf(chip)]; if (!x) return null; const r = whyChip(x); return [chip, { h: x.k === "dice" ? "Dice" : r[0] === "Number" ? "Number" : r[0], v: r[1], rows: [], p: r[2] }]; }
  const c = t.closest("[data-c]"), [a, k, n] = (c?.dataset.c || "").split(":");
  if (a === "mod") return [c, { h: AB[k] + " modifier", v: sg(mod(k)), rows: [], p: `${AB[k]} ${fval(`ab.${k}.score`)}: (${fval(`ab.${k}.score`)} − 10) ÷ 2, rounded down` }];
  if (a === "save") return [c, whyNode(`f:ab.${k}.save`)];
  if (a === "sk") return [c, whyNode("f:skills." + n)];
  if (a === "init") return [c, whyNode("f:init")];
  if (a === "dmg") return [c, { h: "Damage", v: c.textContent, rows: whyTot(k + ".dmg") }];
  if (a === "hit" && at(k)?.roll === "both") return c.textContent ? [c, { h: "Attack roll and saving throw", v: "", rows: [["To hit", tot(k + ".bonus").replace("= ", ""), whyMini(whyTot(k + ".bonus"))], [(at(k).sv.toUpperCase() + " save").trim(), tot(k + ".dc").replace("= ", ""), whyMini(whyTot(k + ".dc"))]] }] : null;
  if (a === "tot" || a === "hit") { const p = a === "hit" ? k + ".bonus" : k; return c.textContent ? [c, { h: /dmg$/.test(p) ? "Damage" : /\.dc$/.test(p) || at(p.slice(0, -6))?.roll === "save" ? "Saving throw" : "To hit", v: tot(p).replace("= ", ""), rows: whyTot(p) }] : null; }
  if (a === "max") return [c, { h: ORD[k] + " level slots", v: slots(+k), rows: [], p: `Slots per level table, level ${lvl()}` }];
  if (a === "left") return [c, { h: ORD[k] + " level slots left", v: comp("left:" + k), rows: [], p: `${slots(+k)} − ${N(S().used[k])} used` }];
  const b = t.closest("[data-b]");
  if (!b || b === document.activeElement || b.tagName === "TEXTAREA") return null;
  const p = b.dataset.b;
  if (p.startsWith("table.")) return [b, { h: nodeName("f:" + p), v: at(p) || "", rows: [] }];
  if (!fxField(p) && !/^(level|hp\.|money\.)/.test(p)) return null;
  const w = whyAt(p, /^ac\./.test(p) ? at(p.replace(/v$/, "n")) || "Armor class" : /^resources\./.test(p) ? "Max" : nodeName("f:" + p));
  if (fxField(p) && !w.rows.length && !w.er) w.p = "Click to type a number or a calculation, like 8+prof+wis";
  return [b, w];
}
let whyT = 0, whyEl = null;
const whyHide = () => { clearTimeout(whyT); $("#why")?.remove(); whyEl = null; };
function whyShow(el, w) {
  $("#why")?.remove();
  const d = document.createElement("div");
  d.id = "why"; d.setAttribute("role", "tooltip");
  d.innerHTML = `<h4>${esc(w.h)}${w.v !== "" && w.v != null ? ` = <b>${esc(String(w.v))}</b>` : ""}</h4>` + (w.er ? `<p class="er">${esc(w.er)}</p>` : "") + (w.src ? `<p>${esc(w.src)}</p>` : "") +
    (w.rows.length ? `<table>${w.rows.map((r) => `<tr><td>${esc(r[0])}</td><td>${esc(String(r[1]))}</td><td>${esc(r[2] || "")}</td></tr>`).join("")}</table>` : "") + (w.p ? `<p>${esc(w.p)}</p>` : "") + (w.use ? `<p>Used by: ${esc(w.use)}</p>` : "");
  document.body.append(d);
  const r = el.getBoundingClientRect(), h = d.offsetHeight;
  d.style.left = Math.max(8, Math.min(r.left, innerWidth - d.offsetWidth - 8)) + "px";
  d.style.top = (r.bottom + 7 + h > innerHeight - 6 ? Math.max(6, r.top - h - 7) : r.bottom + 7) + "px";
}
document.addEventListener("pointerover", (e) => {
  if (!C || linkT || e.pointerType === "touch" || e.buttons || !e.target.closest?.(".sheet")) return whyHide();
  const x = whyOf(e.target);
  if (!x || !x[1]) return whyHide();
  if (x[0] === whyEl) return;
  whyHide();
  whyEl = x[0];
  whyT = setTimeout(() => { const y = whyEl?.isConnected && whyOf(whyEl); if (y && y[1]) whyShow(...y); }, 250);
});
for (const t of ["pointerdown", "keydown", "wheel"]) document.addEventListener(t, whyHide, { capture: true, passive: true });
document.addEventListener("scroll", whyHide, true);
document.documentElement.addEventListener("pointerleave", whyHide);

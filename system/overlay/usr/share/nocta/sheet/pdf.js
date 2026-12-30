/* The sheet as a light A4 document. Compact in front, long texts at the end; everything that is a link in the app is one here.
   The page only builds the HTML. open-link prints it with a separate, headless Chromium and saves the PDF. */
function pdfHtml() {
  const s = S(), ids = new Map(), placed = new Set(), texts = [];
  const key = (n) => { if (!ids.has(n)) ids.set(n, "n" + ids.size); return ids.get(n); };
  // Marks the place of a node. Links to nodes that found no place go to the list of links instead (see the end)
  const id = (n) => { if (placed.has(n)) return ""; placed.add(n); return ` id="${key(n)}"`; };
  const to = (n) => `#@${key(n)}@`;
  const nums = (n) => {
    const src = s.links.filter((l) => l.b === n);
    return (src.length ? `<a class="n b" href="${src.length > 1 ? "#l" + src[0].n : to(src[0].a)}">${src[0].n}</a>` : "") +
      s.links.filter((l) => l.a === n).map((l) => `<a class="n" href="${to(l.b)}">${l.n}</a>`).join("");
  };
  const site = (n, html) => { const u = url(getWeb(n)); return u ? `<a class="w" href="${esc(u)}">${html}</a>` : html; };
  const text = (t) => esc(t.trim()).replace(/\n/g, "<br>");
  const has = (n) => !!getWeb(n) || s.links.some((l) => l.a === n || l.b === n);
  // Text that is too long for the front: a mark there, the whole text at the end, and a way back
  const later = (n, title, t) => { texts.push({ n, title, t }); return `<a class="more" id="b${key(n)}" href="#t${key(n)}">▾ text</a>`; };

  const kind = (n) => { const k = LK.find(([l]) => s[l].some((e) => e.id === n)); return k ? `<small>${k[1]}</small>` : ""; };

  const card = (title, body) => body ? `<section><h2>${title}</h2>${body}</section>` : "";
  const val = (label, p, auto = "") => {
    const n = "f:" + p, v = fxText(p) || String(auto ?? "");
    return v || has(n) ? `<div class="kv"${id(n)}><span>${label}</span><b>${site(n, esc(v || "–"))}</b>${nums(n)}</div>` : "";
  };
  const area = (title, p, inner) => {
    const n = "f:" + p, t = String(at(p) || "").trim();
    if (!t && !has(n)) return "";
    const long = t.length > 220, body = `<div class="tx"${id(n)}>${site(n, long ? esc(t.slice(0, 150).trim()) + " …" : text(t) || "Source")}${long ? later(n, title, t) : ""}${nums(n)}</div>`;
    return inner ? `<h3>${title}</h3>${body}` : card(title, body);
  };
  const parts = (e, l, i) => {
    const p = `${l}.${i}`, o = [], sub = (k, v) => { const n = `f:${e.id}.${k}`; if (v || has(n)) o.push(`<span${id(n)}>${site(n, esc(v || "–"))}${nums(n)}</span>`); };
    if (l === "atk" || l === "spells" || l === "cantrips") {
      if (l === "atk") { if (spellOf(e)) o.push(esc(lvlT(spellOf(e)))); sub("range", e.range); } else { sub("time", e.time); sub("range", e.range); sub("vsm", spComp(e)); sub("dur", spDur(e)); }
      sub("bonus", hit(p));
      if (has(`f:${e.id}.dc`)) sub("dc", "save DC source");
      sub("dmg", e.dmg.length ? tot(p + ".dmg", undefined, true).replace(/^= ?/, "") + " damage" + (e.dmg.some((x) => x.l || x.per) ? ` (${e.dmg.filter((x) => x.l || x.per).map((x) => (x.per ? pn(x).replace("each lvl", slotL(e) ? "per slot level above" : "per level") : `lvl ${x.l}: ${pn0(x)}`)).join(", ")})` : "") : "");
      (e.sit || []).forEach((x, i) => sub(`sit.${i}.dmg`, x.dmg.length ? "+" + tot(`${p}.sit.${i}.dmg`).replace(/^= ?\+?/, "") + (x.n.trim() ? " when " + x.n.trim().replace(/^when /i, "") : " situational") : ""));
      sub("types", tyL(e).join(", "));
      sub("fx", e.fx.map(fxT).join(", "));
      if (e.prep) o.push("prepared");
      if (e.conc && l === "atk") o.push("concentration");
    }
    if (!("mat" in e) && costOf(e, l)) o.push(TN[costOf(e, l)].toLowerCase());
    if (e.on) o.push(esc(e.on));
    if (e.fol) { o.push(esc(`then ${e.fol.k ? TN[e.fol.k].toLowerCase() : "free"}: ${folName(e)}${folTxt(p) ? ", " + folTxt(p) : ""}`)); for (const k of ["name", "dmg", "types", "l"]) if (has(`f:${e.id}.fol.${k}`)) sub("fol." + k, "follow-up source"); }
    if (e.cond) o.push(esc((condName(e) ? "while " + condName(e) : "by hand") + (e.up ? " (on)" : " (off)")));
    for (const [k, t] of [["amount", "Amount"], ["worth", "Worth"], ["weight", "Weight"]]) sub(k, e[k] ? `${t} ${e[k]}` : "");
    if (e.att) o.push("attuned");
    if (l === "resources") sub("max", `${N(e.used)} of ${fxText(p + ".max") || "–"} used`);
    return o.length ? `<div class="p">${o.join(" · ")}</div>` : "";
  };
  const entryHtml = (e, l, i) => {
    const t = (e.txt || "").trim(), n = `f:${e.id}.txt`, name = e.name || (e.link ? "Source" : "");
    if (!name && !t) return "";
    const short = t.length < 81 && !t.includes("\n");
    return `<div class="e"${id(e.id)}><b>${site(e.id, esc(name || "Unnamed"))}</b>${nums(e.id)}${t && !short ? later(e.id, name || "Unnamed", t) : ""}${has(n) ? `<span${id(n)}>${site(n, "text source")}${nums(n)}</span>` : ""}${parts(e, l, i)}${t && short ? `<div class="p">${esc(t)}</div>` : ""}</div>`;
  };
  const rows = (l, f = () => true) => s[l].map((e, i) => (f(e) ? entryHtml(e, l, i) : "")).join("");
  const list = (title, l, f) => card(title, rows(l, f));
  const join = (...a) => a.join("");

  const node = (n, inner) => `<span${id(n)}>${site(n, inner)}${nums(n)}</span>`;
  const abilities = Object.keys(AB).map((k) => `<div class="ab${s.castAb === k ? " c" : ""}"><div class="sc"><b>${esc(fxText(`ab.${k}.score`))}</b><i>${sg(mod(k))}</i></div><div><h3>${node(`f:ab.${k}.score`, AB[k])}</h3>` +
    [[`f:ab.${k}.save`, "Saving throws", comp("save:" + k), s.ab[k].save ? 1 : 0], ...SK[k].map((n) => ["f:skills." + n, n, comp(`sk:${k}:${n}`), s.skills[n] || 0])]
      .map(([n, t, v, d]) => `<div class="sk"><i>${d ? (d > 1 ? "◉" : "●") : "○"}</i><b>${v}</b>${node(n, t)}</div>`).join("") + "</div></div>").join("");
  const max = [1, 2, 3, 4, 5, 6, 7, 8, 9].filter((n) => slots(n) || has("f:used." + n));
  const saves = (k) => [1, 2, 3].map((i) => (s.ds[k] >= i ? "●" : "○")).join("");
  const creatures = s.creatures.map((e, i) => {
    const line = ["AC", "HP", "Speed", "Walk", "Swim", "Fly", "STR", "DEX", "CON", "INT", "WIS", "CHA"].filter((k) => e[k] || has(`f:${e.id}.${k}`)).map((k) => `${k} ${node(`f:${e.id}.${k}`, `<b>${esc(e[k] || "–")}</b>`)}`).join(" · ");
    const all = ["Skills", "Senses", "Traits", "Actions"].filter((k) => (e[k] || "").trim()).map((k) => `${k}: ${e[k].trim()}`).join("\n");
    return `<div class="e"${id(e.id)}><b>${site(e.id, esc(e.name || e.species || "Creature"))}</b>${nums(e.id)}${all ? later(e.id, e.name || "Creature", all) : ""}<div class="p">${esc([e.type, e.species].filter(Boolean).join(" · "))}</div><div class="p">${line}</div></div>`;
  }).join("");

  const portrait = s.portrait && imgs[s.portrait];
  const front = join(
    card(node("f:prof", "Skills + abilities"), `<div class="kv"><span>Proficiency bonus</span><b>${sg(prof())}</b></div>${abilities}${val("Passive perception", "passive", AUTO.passive())}`),
    card("Armor class", s.ac.map((e, i) => ({ ...e, v: fxText(`ac.${i}.v`) })).filter((e) => e.v !== "" || has(`f:${e.id}.v`)).map((e) => `<div class="kv"${id(`f:${e.id}.v`)}><span>${esc(e.n || "Armor")}</span><b>${site(`f:${e.id}.v`, esc(e.v || "–"))}</b>${nums(`f:${e.id}.v`)}</div>`).join("")),
    card("Combat", join(`<div class="kv"${id("f:init")}><span>Initiative</span><b>${site("f:init", comp("init"))}</b>${nums("f:init")}</div>`, val("Initiative extra", "initM"), val("Speed", "speed"))),
    card("Hit points", join(val("Current", "hp.cur"), val("Max", "hp.max"), val("Temp", "hp.temp"), val("Hit dice per level", "hd.die"), val("Hit dice (max)", "hd.max", hdMax()), N(s.hd.used) || has("f:hd.used") ? val("Hit dice (used)", "hd.used") : "", `<div class="kv"><span>Death saves</span><b>${saves("s")} &nbsp; Fails ${saves("f")}</b></div>`)),
    list("Resistances", "res"), list("Vulnerabilities", "vul"), list("Immunities", "imm"), list("Advantages", "adv"), list("Disadvantages", "dis"),
    list("Senses", "senses"), list("Race features", "raceF"), list("Subrace features", "subF"), list("Class features", "clsF"), list("Subclass features", "sclF"),
    list("Attacks", "atk"), s.apa || has("f:apa") ? card("Extra Attack", val("Attacks per action", "apa")) : "", area("Other attacks", "otherAtk"),
    card("Rests", join(area("Short rest", "rest.short", 1), area("Long rest", "rest.long", 1))),
    card("Proficiencies", join(area("Tools", "pTool", 1), area("Weapons", "pWeapon", 1), area("Armor", "pArmor", 1), area("Languages", "lang", 1))),
    card("Spellcasting", s.castAb || s.focus || s.spells.length || s.cantrips.length ? join(`<div class="kv"${id("f:castAb")}><span>Ability</span><b>${site("f:castAb", AB[s.castAb] || "–")}</b>${nums("f:castAb")}</div>`, val("Spell save DC", "dc", autoDc()), val("Spell attack bonus", "satk", AUTO.satk()), val("Max. prepared", "maxPrep"), val("Focus", "focus"), max.length ? `<table><tr><th>Slots</th>${max.map((n) => `<th>${node("f:used." + n, ORD[n])}</th>`).join("")}</tr><tr><td>Max</td>${max.map((n) => `<td>${slots(n)}</td>`).join("")}</tr><tr><td>Used</td>${max.map((n) => `<td>${N(s.used[n])}</td>`).join("")}</tr></table>` : "") : ""),
    list("Resources", "resources"), list("Cantrips", "cantrips"),
    ...[1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => list(ORD[n] + " level spells", "spells", (e) => e.lvl === n)),
    card("Currency", join(...[["pp", "Platinum"], ["gp", "Gold"], ["ep", "Electrum"], ["sp", "Silver"], ["cp", "Copper"]].map(([k, n]) => val(n, "money." + k)))),
    list("Magic items", "magic"), list("Potions & scrolls", "potions"), list("Components", "comps"), list("Tools & equipment", "tools"), area("Valuables", "valuables"), area("Other possessions", "poss"),
    card("Load", join(val("Carrying capacity", "carry"), val("Total weight", "tw"), val("Total worth", "tworth"))),
    card("Character details", join(...["Background", "Alignment", "Eyes", "Hair", "Skin", "Age", "Weight", "Height"].map((k) => val(k, "det." + k)), portrait ? `<img src="${portrait}" alt="">` : "")),
    area("Appearance", "appearance"), area("Backstory", "backstory"), area("Additional features & traits", "feat"), area("Personality traits", "traits"), area("Bonds", "bonds"), area("Ideals", "ideals"), area("Flaws", "flaws"), area("Allies & organisations", "allies"),
    card("Creatures", creatures));

  const cell = (p) => node("f:table." + p, esc(at("table." + p) || (/\./.test(p) ? "" : p)));
  const levels = Object.keys(s.table).filter((l) => (s.table[l] || []).some((v) => v !== "" && v != null)).map(Number);
  for (const k of [...Object.keys(s.src), ...s.links.flatMap((l) => [l.a.slice(2), l.b.slice(2)])]) { const m = /^table\.(\d+)/.exec(k); if (m && !levels.includes(+m[1])) levels.push(+m[1]); }
  levels.sort((a, b) => a - b);
  const table = levels.length || has("f:table") ? `<div class="end"><h2 class="big">${node("f:table", "Slots per level")}</h2><table><tr><th>Level</th>${[1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => `<th>${ORD[n]}</th>`).join("")}</tr>${levels.map((l) => `<tr><td><b>${node("f:table." + l, l)}</b></td>${[1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => `<td>${cell(l + "." + n)}</td>`).join("")}</tr>`).join("")}</table></div>` : "";

  const head = `<header><div${id("f:name")}><h1>${site("f:name", esc(s.name || C.name))}${nums("f:name")}</h1></div><div class="hd">${[["cls", "Class"], ["subclass", "Subclass"], ["level", "Level"], ["race", "Race"], ["subrace", "Subrace"]].filter(([p]) => s[p] || has("f:" + p)).map(([p, t]) => `<div${id("f:" + p)}><span>${t}</span><b>${site("f:" + p, esc(s[p] || "–"))}</b>${nums("f:" + p)}</div>`).join("")}</div></header>`;
  const full = texts.length ? `<div class="end"><h2 class="big">Texts</h2>${texts.map((x) => `<article id="t${key(x.n)}"><h3>${site(x.n, esc(x.title))}<a class="more" href="#b${key(x.n)}">▴ back</a>${kind(x.n)}</h3><p>${text(x.t)}</p></article>`).join("")}</div>` : "";
  const by = new Map(); for (const l of s.links) by.set(l.n, [...(by.get(l.n) || []), l]);
  // What has no place in the document keeps its website here
  const rest = Object.keys(s.src).map((k) => "f:" + k).filter((n) => !placed.has(n) && url(getWeb(n)));
  const links = by.size || rest.length ? `<div class="end" id="links"><h2 class="big">Links</h2>${[...by].sort((a, b) => a[0] - b[0]).map(([n, ls]) => `<div class="kv" id="l${n}"><span><a class="n b" href="${to(ls[0].b)}">${n}</a> <a href="${to(ls[0].b)}">${esc(nodeName(ls[0].b))}</a></span><span class="ls">${ls.map((l) => `<a href="${to(l.a)}">${esc(nodeName(l.a))}</a>`).join(", ")}</span></div>`).join("")}${rest.map((n) => `<div class="kv"><span>${site(n, esc(nodeName(n)))}</span></div>`).join("")}</div>` : "";

  const css = `@page{size:A4;margin:11mm 10mm}*{box-sizing:border-box;margin:0}body{font:8.6pt/1.38 Inter,"Noto Sans",system-ui,sans-serif;color:#17222b;-webkit-print-color-adjust:exact}
a{color:inherit;text-decoration:none}a.w{color:#0a6f64;text-decoration:underline;text-decoration-color:#8fcfc6;text-underline-offset:2px}
header{display:flex;justify-content:space-between;align-items:end;gap:14px;border-bottom:1.6pt solid #0f8576;padding-bottom:7px;margin-bottom:10px}h1{font-size:19pt;line-height:1.15;letter-spacing:-.3px}.hd{display:flex;gap:16px}.hd span{display:block;font-size:7pt;color:#66757f}.hd b{font-size:10.5pt}
.cols{columns:3;column-gap:9px}section{border:.7pt solid #cfd9dc;border-radius:7px;padding:7px 8px;margin-bottom:8px;break-inside:avoid;background:#fbfdfd}section:has(>.e:nth-of-type(8)){break-inside:auto}
h2{font-size:7.6pt;letter-spacing:.6px;text-transform:uppercase;color:#0f8576;margin-bottom:4px;break-after:avoid}h3{font-size:8.6pt;break-after:avoid}.big{font-size:11pt;border-bottom:1pt solid #0f8576;padding-bottom:4px;margin-bottom:8px}
.kv{display:flex;gap:5px;align-items:baseline;padding:1.5px 0;break-inside:avoid}.kv>span:first-child{flex:1;color:#4c5b65}.e{padding:3px 0;border-top:.5pt solid #e3eaec;break-inside:avoid;overflow-wrap:anywhere}h2+.e{border:0}.p{font-size:7.8pt;color:#4c5b65}.tx{overflow-wrap:anywhere}section h3+.tx{margin-bottom:4px}
.n{display:inline-block;min-width:11pt;height:11pt;line-height:9.6pt;padding:0 2pt;border:.8pt solid #0f8576;border-radius:6pt;color:#0f8576;font-size:6.6pt;font-weight:700;text-align:center;margin-left:3px;text-decoration:none!important}.n.b{background:#2563c9;border-color:#2563c9;color:#fff}
.more{font-size:7pt;color:#0a6f64;background:#e2f3f0;border-radius:5px;padding:1px 5px;margin-left:5px;white-space:nowrap;font-weight:500}
.ab{display:grid;grid-template-columns:34px 1fr;gap:7px;padding:4px 0;border-top:.5pt solid #e3eaec;break-inside:avoid}.ab.c h3::after{content:" · spellcasting";font-weight:400;color:#0f8576;font-size:7pt}.sc{border:.7pt solid #cfd9dc;border-radius:7px;text-align:center;align-self:start;padding:2px 0}.sc b{display:block;font-size:8pt;font-weight:500}.sc i{font:700 11.5pt Inter,sans-serif;color:#0f8576}
.sk{display:flex;gap:4px;font-size:7.8pt;line-height:1.45}.sk i{font-style:normal;color:#0f8576;width:9px;font-family:"DejaVu Sans",sans-serif;font-size:7pt}.sk>b{width:19px;text-align:right}
table{border-collapse:collapse;width:100%;margin-top:4px;font-size:7.6pt}td,th{border:.5pt solid #dbe4e6;padding:2px 3px;text-align:center}th{color:#4c5b65;font-weight:600}img{max-width:100%;max-height:75mm;border-radius:6px;margin-top:5px;display:block}
.end{break-before:page;break-inside:auto}.end+.end{break-before:auto;margin-top:14px}article{margin-bottom:10px;overflow-wrap:anywhere}article h3{font-size:9.8pt;margin-bottom:2px}article small{float:right;font-weight:400;font-size:7.4pt;color:#66757f}article p{orphans:3;widows:3}.ls{flex:2}.end .kv{border-bottom:.5pt solid #e3eaec;padding:3px 0}`;
  const html = `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none';img-src data:;style-src 'unsafe-inline'"><title>${esc(s.name || C.name)}</title><style>${css}</style></head><body>${head}<div class="cols">${front}</div>${full}${table}${links}</body></html>`;
  const at2 = new Set([...placed].map(key));
  return html.replace(/href="#@(n\d+)@"/g, (_, k) => `href="#${at2.has(k) ? k : "links"}"`);
}

const printDialog = (html) => { // the browser's own print dialog, "Save as PDF" is in there
  const f = document.createElement("iframe"); f.style.cssText = "position:fixed;width:0;height:0;border:0"; f.srcdoc = html;
  f.onload = () => { f.contentWindow.print(); setTimeout(() => f.remove(), 6e4); }; document.body.append(f);
};
A.pdf = async () => {
  const name = (S().name || C.name || "Character").replace(/[^\p{L}\p{N} _-]/gu, "").trim() || "Character";
  const h = hasHelper() ? await place4(name + ".pdf", "application/pdf") : undefined;
  if (h === null) return;
  await flush(); await loadImgs([S().portrait].filter(Boolean));
  const html = pdfHtml();
  if (!hasHelper()) return printDialog(html);
  toast("Making the PDF…", 9e4);
  const r = await helper({ html, name, ...(h ? { keep: true } : {}) });
  if (h && r.kept) try { // the helper hands the finished PDF over in pieces, one answer may hold 1 MB at most
    const b = [];
    for (let at = 0; at < r.size;) {
      const c = await helper({ piece: r.kept, at });
      if (!c.data) throw Error(c.error || "a piece is missing");
      const u = Uint8Array.from(atob(c.data), (x) => x.charCodeAt(0)); b.push(u); at += u.length;
    }
    await writeTo(h, new Blob(b, { type: "application/pdf" }));
    return toast(`Saved as ${h.name}`, 9e3, ["Open PDF", () => helper({ open: r.kept }).then((x) => x.error && toast("Could not open it: " + x.error))]);
  } catch (e) { r.error = e.message; }
  if (r.file) return saved(r.file);
  toast(`PDF export failed (${r.error}). Pick "Save as PDF" in the print window instead.`, 3e4);
  setTimeout(() => printDialog(html), 600);
};

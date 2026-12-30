// Point Buy (D-234): verteilt Punkte, rechnet Rassen-Boni dazu und schreibt die fertigen Werte in den Bogen. Stand in S().pb
const PB_COST = { 8: 0, 9: 1, 10: 2, 11: 3, 12: 4, 13: 5, 14: 7, 15: 9 }, PB_MORE = { 16: 12, 17: 15, 18: 19 };
const PB_STD = { budget: 27, min: 8, max: 15, cost: PB_COST };
const pbId = (r) => `${r.n} (${r.src})`;
const pbPrice = (n) => PB_COST[n] ?? PB_MORE[n] ?? (n < 8 ? n - 8 : 19 + 4 * (n - 18));
const pbEach = (v) => Object.fromEntries(Object.keys(AB).map((k) => [k, v]));
const pbNew = () => ({ base: pbEach(8), race: "", alt: 0, pick: [], custom: { name: "", b: pbEach(0) }, mode: "std", rules: { ...PB_STD, cost: { ...PB_COST } } });
const pbRace = (d) => RACES.find((r) => pbId(r) === d.race);
const pbFree = (d) => { const r = pbRace(d); return !r ? [] : r.flex ? (d.alt ? [1, 1, 1] : [2, 1]) : r.any || []; };
const pbBonus = (d) => {
  const r = pbRace(d), b = { ...pbEach(0), ...(d.race === "custom" ? d.custom.b : r ? r.b : {}) };
  pbFree(d).forEach((n, i) => { if (d.pick[i]) b[d.pick[i]] += n; });
  return b;
};
const pbRules = (d) => (d.mode === "custom" ? d.rules : PB_STD);
const pbCost = (d, n) => { const c = pbRules(d).cost[n]; return c === undefined || c === "" ? pbPrice(n) : +c; };
const pbSpent = (d) => Object.values(d.base).reduce((a, n) => a + pbCost(d, n), 0);
const pbSum = (b) => Object.keys(AB).filter((k) => b[k]).map((k) => sg(b[k]) + " " + k.toUpperCase()).join(", ");
const pbText = (r) => [pbSum(r.b), r.flex ? "+2 / +1 or three +1, your choice" : (r.any || []).map((n) => "+" + n).join(", ") + (r.any ? " your choice" : "")].filter(Boolean).join(", ");
const pbNames = (d) => { // "Dwarf, Hill" ist Dwarf mit Subrace Hill
  const i = d.race === "custom" ? -1 : d.race.indexOf(", "), r = pbRace(d), n = d.race === "custom" ? d.custom.name.trim() : r ? r.n : "";
  return i < 0 ? [n, ""] : [n.slice(0, i), n.slice(i + 2)];
};

A.pb = () => {
  const s = S(), d = structuredClone(s.pb || pbNew());
  if (!s.pb && s.race.trim()) { // den Namen aus dem Bogen übernehmen, wenn es genau eine Rasse dazu gibt
    const want = (s.race + (s.subrace ? ", " + s.subrace : "")).trim().toLowerCase(), hit = RACES.filter((r) => r.n.toLowerCase() === want);
    if (hit.length === 1) d.race = pbId(hit[0]);
  }
  let fill = !s.race.trim() || (!!d.race && pbNames(d)[0] === s.race.trim());
  closePop();
  const dim = document.createElement("div");
  dim.className = "dim";
  dim.innerHTML = '<div class="dlg pb" role="dialog" aria-modal="true" aria-label="Point buy" tabindex="-1"></div>';
  document.body.append(dim);
  const box = dim.firstChild, end = () => dim.remove();
  const step = (a, v, k, lo, hi) => `<span class="stp"><button data-p="${a}" data-k="${k}" data-d="-1" ${lo ? "disabled" : ""} aria-label="Less">−</button><b>${v}</b><button data-p="${a}" data-k="${k}" data-d="1" ${hi ? "disabled" : ""} aria-label="More">+</button></span>`;
  const seg = (a, now, o) => `<div class="seg">${o.map(([v, t]) => `<button data-p="${a}" data-k="${v}" class="${now === v ? "on" : ""}">${t}</button>`).join("")}</div>`;

  const draw = () => {
    const R = pbRules(d), left = R.budget - pbSpent(d), r = pbRace(d), own = d.race === "custom", free = pbFree(d), b = pbBonus(d), keep = document.activeElement?.dataset?.i, y = box.scrollTop;
    const missing = free.some((_, i) => !d.pick[i]), out = Object.values(d.base).some((n) => n < R.min || n > R.max);
    box.innerHTML = `<div class="pbh"><h3>Point buy</h3><div class="left ${left < 0 ? "bad" : ""}"><b>${left}</b> of ${R.budget} points left</div></div>
<div class="pbr"><label>Race</label><div class="rp"><input data-i="race" autocomplete="off" placeholder="Search a race…" value="${esc(own ? "Custom race" : d.race)}"><div class="rl" hidden></div></div></div>
${own ? `<div class="pbr"><label>Name</label><input data-i="cname" placeholder="Name of your race" value="${esc(d.custom.name)}"></div>` : ""}
${r ? `<div class="pbr"><label>Bonus</label><span>${esc(pbText(r))}</span></div>` : ""}
${r?.flex ? `<div class="pbr"><label></label>${seg("alt", d.alt, [[0, "+2 / +1"], [1, "+1 / +1 / +1"]])}</div>` : ""}
${free.map((n, i) => `<div class="pbr"><label>+${n} to</label><div class="abp">${Object.keys(AB).map((k) => `<button data-p="pick" data-k="${i}|${k}" title="${AB[k]}" class="${d.pick[i] === k ? "on" : ""}" ${r.b[k] || d.pick.slice(0, free.length).some((x, j) => j !== i && x === k) ? "disabled" : ""}>${k.toUpperCase()}</button>`).join("")}</div></div>`).join("")}
<table><tr><th></th><th>Score</th><th>Cost</th><th>Race</th><th>Total</th><th>Mod</th></tr>${Object.keys(AB).map((k) => { const n = d.base[k], t = n + b[k];
    return `<tr data-row="${k}"><td>${AB[k]}</td><td>${step("base", n, k, n <= R.min, n >= R.max || pbCost(d, n + 1) - pbCost(d, n) > left)}</td><td class="q">${pbCost(d, n)}</td><td>${own ? step("own", sg(b[k]), k, b[k] <= -10, b[k] >= 10) : `<span class="${b[k] ? "g" : "q"}">${b[k] ? sg(b[k]) : "–"}</span>`}</td><td><b class="t">${t}</b></td><td class="g">${sg(Math.floor((t - 10) / 2))}</td></tr>`; }).join("")}</table>
<div class="pbr"><label>Cost</label>${seg("mode", d.mode, [["std", "Standard"], ["custom", "Custom"]])}<small>${d.mode === "std" ? "27 points, scores 8 to 15" : "Click a number to change it"}</small></div>
${d.mode === "custom" ? `<div class="pbr"><label></label>${[["budget", "Points"], ["min", "Lowest"], ["max", "Highest"]].map(([k, t]) => `<span class="nf">${t}<input data-i="${k}" inputmode="numeric" value="${d.rules[k]}"></span>`).join("")}</div>
<div class="pbr"><label></label><div class="cst">${Array.from({ length: R.max - R.min + 1 }, (_, i) => R.min + i).map((n) => `<span>${n}<input data-i="c${n}" inputmode="numeric" aria-label="Cost of ${n}" value="${pbCost(d, n)}"></span>`).join("")}</div></div>` : ""}
<div class="pbf">${d.race ? `<label class="ck"><input type="checkbox" data-i="fill" ${fill ? "checked" : ""}> Also fill in race</label>` : ""}<span class="sp"></span><button class="btn" data-p="reset">Reset</button><button class="btn" data-p="cancel">Cancel</button><button class="btn pri" data-p="apply" ${left < 0 || out ? "disabled" : ""}>Apply to sheet</button></div>
${left < 0 ? '<p class="why">Too many points spent.</p>' : out ? `<p class="why">Scores must be between ${R.min} and ${R.max}.</p>` : missing ? '<p class="why">You still have a race bonus to place.</p>' : ""}`;
    box.scrollTop = y;
    if (keep) box.querySelector(`[data-i="${keep}"]`)?.focus({ preventScroll: true });
  };

  // Rassen suchen: oben „keine“ und „eigene“, dann die Liste nach Gruppen
  const find = (q) => {
    const l = $(".rl", box), w = q.trim().toLowerCase().split(/\s+/).filter(Boolean);
    let g = "";
    const rows = RACES.filter((r) => { const t = (pbId(r) + " " + r.g).toLowerCase(); return w.every((x) => t.includes(x)); });
    l.innerHTML = (!w.length || "custom race".includes(w.join(" ")) ? '<button data-p="race" data-k="custom"><b>Custom race</b><small>set the bonuses yourself</small></button>' : "") + (w.length ? "" : '<button data-p="race" data-k="">No race<small>no bonus</small></button>') +
      rows.map((r) => (r.g !== g ? `<i>${(g = r.g)}</i>` : "") + `<button data-p="race" data-k="${esc(pbId(r))}">${esc(r.n)} <em>${esc(r.src)}</em><small>${esc(r.flex ? "+2/+1 free" : pbText(r))}</small></button>`).join("");
    if (!l.children.length) l.innerHTML = "<p>No race with that name. Try Custom race.</p>";
    l.hidden = false;
  };
  const setRace = (id) => {
    if (id === "custom" && !Object.values(d.custom.b).some(Boolean)) d.custom.b = pbBonus(d); // mit der bisherigen Rasse anfangen
    if (d.race !== id) d.pick = [];
    d.race = id;
  };

  box.onclick = (e) => {
    const t = e.target.closest("[data-p]");
    if (!t) { if (!e.target.closest(".rp") && !$(".rl", box).hidden) draw(); return; }
    const k = t.dataset.k, by = +t.dataset.d;
    if (t.dataset.p === "cancel") return end();
    if (t.dataset.p === "apply") {
      const b = pbBonus(d), [race, sub] = pbNames(d);
      ch((s) => { for (const k in AB) s.ab[k].score = String(d.base[k] + b[k]); if (fill && race) { s.race = race; s.subrace = sub; } s.pb = d; });
      end();
      return toast("Ability scores filled in. Ctrl+Z brings the old ones back");
    }
    if (t.dataset.p === "base") d.base[k] += by;
    if (t.dataset.p === "own") d.custom.b[k] += by;
    if (t.dataset.p === "alt") { d.alt = +k; d.pick = []; }
    if (t.dataset.p === "mode") d.mode = k;
    if (t.dataset.p === "race") { setRace(k); box.focus({ preventScroll: true }); }
    if (t.dataset.p === "pick") { const [i, a] = k.split("|"); for (let j = 0; j <= +i; j++) d.pick[j] ??= ""; d.pick[i] = d.pick[i] === a ? "" : a; }
    if (t.dataset.p === "reset") { d.base = pbEach(8); d.pick = []; d.race = ""; }
    draw();
    if (by) { const q = `[data-p="${t.dataset.p}"][data-k="${k}"]`; (box.querySelector(`${q}[data-d="${by}"]:not(:disabled)`) || box.querySelector(q + ":not(:disabled)"))?.focus({ preventScroll: true }); }
    else if (k === "custom" && d.race === "custom") $('[data-i="cname"]', box)?.focus({ preventScroll: true });
  };
  box.oninput = (e) => {
    const i = e.target.dataset.i, v = e.target.value;
    if (i === "race") return find(v);
    if (i === "fill") { fill = e.target.checked; return; }
    if (i === "cname") { d.custom.name = v; return; }
    if (!/^-?\d{1,3}$/.test(v)) return; // erst übernehmen, wenn eine Zahl dasteht
    if (i[0] === "c") d.rules.cost[i.slice(1)] = +v;
  };
  box.onchange = (e) => { // Grenzen erst nach dem Tippen, sonst klappt die Liste mitten in „15“ auf „1“ zusammen
    const i = e.target.dataset.i, v = e.target.value, L = d.rules;
    if (["budget", "min", "max"].includes(i)) {
      if (/^\d{1,3}$/.test(v)) L[i] = i === "budget" ? +v : Math.max(1, Math.min(30, +v));
      if (L.min > L.max) L[i === "min" ? "max" : "min"] = L[i];
      for (const k in AB) d.base[k] = Math.max(L.min, Math.min(L.max, d.base[k]));
      setTimeout(draw);
    } else if (/^c\d/.test(i)) setTimeout(draw);
  };
  box.addEventListener("focusin", (e) => { if (e.target.dataset.i === "race" && $(".rl", box).hidden) { e.target.select(); find(""); } });
  dim.onkeydown = (e) => {
    e.stopPropagation();
    const l = $(".rl", box);
    if (e.key === "Escape") { if (l.hidden) end(); else { box.focus(); draw(); } }
    if (l.hidden || !["ArrowDown", "ArrowUp", "Enter"].includes(e.key) || (e.key === "Enter" && e.target.tagName === "BUTTON")) { if (e.key === "Enter" && e.target.tagName === "INPUT") e.target.blur(); return; }
    e.preventDefault();
    const o = [...l.querySelectorAll("button")], at = o.indexOf(document.activeElement);
    if (e.key === "Enter") return o[0]?.click();
    (o[at + (e.key === "ArrowDown" ? 1 : -1)] || $('[data-i="race"]', box)).focus();
  };
  draw();
  box.focus();
};

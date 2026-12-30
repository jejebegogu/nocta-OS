// Links aus dem Charakterbogen gehören in den Standardbrowser, nicht in dieses Fenster (D-234)
addEventListener("click", (e) => {
  const a = e.target.closest?.("a[target=_blank]");
  if (!a || !/^https?:/.test(a.href)) return;
  e.preventDefault();
  chrome.runtime.sendMessage(a.href);
}, true);
// „Paste“ im eigenen Rechtsklick-Menü: die Zwischenablage darf nur die Erweiterung lesen
document.documentElement.dataset.noctaLinks = "1";
addEventListener("nocta-paste", () => document.execCommand("paste"));
// PDF drucken, Datei speichern, Ordner zeigen: der Helfer macht es, die Seite erfährt Dateiname oder Grund
addEventListener("nocta-pdf", async (e) => {
  const { id, ...m } = JSON.parse(e.detail);
  let r;
  try { r = await chrome.runtime.sendMessage(m); } catch (x) { r = { error: x.message }; }
  dispatchEvent(new CustomEvent("nocta-pdf-done", { detail: JSON.stringify({ ...r, id }) }));
});

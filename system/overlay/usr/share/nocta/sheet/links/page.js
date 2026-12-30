// Links aus dem Charakterbogen gehören in den Standardbrowser, nicht in dieses Fenster (D-233)
addEventListener("click", (e) => {
  const a = e.target.closest?.("a[target=_blank]");
  if (!a || !/^https?:/.test(a.href)) return;
  e.preventDefault();
  chrome.runtime.sendMessage(a.href);
}, true);
// „Paste“ im eigenen Rechtsklick-Menü: die Zwischenablage darf nur die Erweiterung lesen
document.documentElement.dataset.noctaLinks = "1";
addEventListener("nocta-paste", () => document.execCommand("paste"));

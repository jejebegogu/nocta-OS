// Web-Apps wie WhatsApp und Google Kalender (nocta-webapp, D-223): Ihr Fenster hat keine Leisten, also auch keinen
// Zurück-Pfeil und keine Downloads. Beides übernimmt diese Datei.
const APPS = { "web.whatsapp.com": "WhatsApp", "calendar.google.com": "Google Calendar" };
const host = (url) => { try { return new URL(url).hostname; } catch { return ""; } };
// Fenster ohne Leisten nennt Chromium je nach Fassung „app“ oder „popup“
const isAppWindow = (id) =>
  chrome.windows.get(id, { windowTypes: ["normal", "popup", "app"] }).then((w) => w.type !== "normal", () => false);

// Landet das Fenster auf einer fremden Seite, bekommt sie einen Knopf zurück zur App. PDFs gehen in einen eigenen Tab.
const visited = async (id, tab) => {
  if (tab.status !== "complete" || !tab.url || !(await isAppWindow(tab.windowId))) return;
  // Welche App das Fenster zeigt, sagt seine erste Seite
  const key = `app${tab.windowId}`;
  const app = (await chrome.storage.session.get(key))[key];
  if (!app && APPS[host(tab.url)]) return chrome.storage.session.set({ [key]: host(tab.url) });
  if (!app || (host(tab.url) === app && !/\.pdf$/i.test(new URL(tab.url).pathname))) return;
  const home = `https://${app}/`;
  const [page] = await chrome.scripting
    .executeScript({ target: { tabId: id }, func: backButton, args: [home, chrome.i18n.getMessage("back", APPS[app])] })
    .catch(() => []);
  if (page?.result !== "pdf") return;
  await openTab(tab.url);
  chrome.tabs.update(id, { url: home });
};
chrome.tabs.onUpdated.addListener((id, change, tab) => { if (change.status === "complete") visited(id, tab); });
// Beim Start von Umbra ist die App oft schneller da als diese Datei
chrome.tabs.query({}).then((tabs) => tabs.forEach((t) => visited(t.id, t)));
chrome.windows.onRemoved.addListener((id) => chrome.storage.session.remove(`app${id}`));

function backButton(home, label) {
  if (document.contentType === "application/pdf") return "pdf";
  const box = document.createElement("div");
  box.style.cssText = "all:initial;position:fixed;left:12px;top:12px;z-index:2147483647";
  const button = document.createElement("button");
  button.textContent = `← ${label}`;
  button.style.cssText = "all:initial;cursor:pointer;padding:9px 16px;border-radius:999px;font:500 14px Inter,sans-serif;" +
    "color:#fff;background:rgba(22,26,32,.92);box-shadow:0 0 0 1px rgba(255,255,255,.18),0 6px 20px rgba(0,0,0,.4)";
  button.addEventListener("click", () => location.assign(home));
  box.attachShadow({ mode: "closed" }).append(button);
  document.documentElement.append(box);
  return "ok";
}

// Neuer Tab in einem richtigen Umbra-Fenster, nie im Fenster der App
async function openTab(url) {
  const [open] = await chrome.windows.getAll({ windowTypes: ["normal"] });
  if (!open) return chrome.windows.create({ url });
  await chrome.tabs.create({ windowId: open.id, url });
  chrome.windows.update(open.id, { focused: true });
}

// Chromium hängt seine Download-Anzeige an die Leiste, ohne Leiste sitzt sie halb neben dem Fenster. Solange eine App
// vorn ist, bleibt sie deshalb aus.
const downloadUi = async (id) => {
  if (id !== chrome.windows.WINDOW_ID_NONE) chrome.downloads.setUiOptions({ enabled: !(await isAppWindow(id)) }).catch(() => {});
};
chrome.windows.onFocusChanged.addListener(downloadUi, { windowTypes: ["normal", "popup", "app"] });
chrome.windows.getLastFocused({ windowTypes: ["normal", "popup", "app"] }).then((w) => downloadUi(w.id), () => {});

// Stattdessen: PDFs gleich zeigen, alles andere meldet Nocta. Ein Klick auf die Mitteilung zeigt den Ordner.
chrome.downloads.onChanged.addListener(async (change) => {
  if (change.state?.current !== "complete") return;
  const [file] = await chrome.downloads.search({ id: change.id });
  const from = file && host((file.finalUrl || file.url).replace(/^blob:/, ""));
  if (!APPS[from]) return;
  const tabs = await chrome.tabs.query({ url: `https://${from}/*` });
  if (!(await Promise.all(tabs.map((t) => isAppWindow(t.windowId)))).includes(true)) return;
  if (file.filename.toLowerCase().endsWith(".pdf")) {
    return openTab("file://" + file.filename.split("/").map(encodeURIComponent).join("/"));
  }
  chrome.notifications.create(`download${file.id}`, {
    type: "basic", iconUrl: "mond128.png", title: chrome.i18n.getMessage("saved"), message: file.filename.split("/").pop(),
  });
});
chrome.notifications.onClicked.addListener((id) => {
  if (id.startsWith("download")) chrome.downloads.show(Number(id.slice(8)));
  chrome.notifications.clear(id);
});

// Umbra-Video (D-198): Verlässt man Umbra, springt das laufende Video als kleines Fenster heraus; kommt man
// zurück, geht es wieder in seine Seite. Beim Tabwechsel macht Chromium das selbst.
importScripts("apps.js");

// Beide Tasten drückt Nocta, wenn Umbra minimiert oder verdeckt wird und wenn es wieder da ist. Ohne Tastendruck
// erlaubt Chromium keiner Erweiterung, ein Video herauszuholen.
chrome.commands.onCommand.addListener(async (command, tab) => {
  if (!tab) return;
  // Je Fenster der Tab, dessen Video beim Verlassen herausgesprungen ist
  const key = `out${tab.windowId}`;
  const run = (id, func) =>
    chrome.scripting.executeScript({ target: { tabId: id, allFrames: true }, world: "MAIN", func }).catch(() => []);
  if (command === "leave") {
    if ((await run(tab.id, popOut)).some((f) => f.result)) await chrome.storage.session.set({ [key]: tab.id });
  } else {
    const out = (await chrome.storage.session.get(key))[key];
    if (!out) return;
    await chrome.storage.session.remove(key);
    run(out, () => { if (document.pictureInPictureElement) document.exitPictureInPicture(); });
  }
});

// Das größte Video, das gerade mit Ton läuft. Stumme Werbung zählt nicht.
async function popOut() {
  if (document.pictureInPictureElement) return false;
  const area = (v) => { const r = v.getBoundingClientRect(); return r.width * r.height; };
  const [video] = [...document.querySelectorAll("video")]
    .filter((v) => !v.paused && !v.ended && !v.muted && v.volume > 0 && v.webkitAudioDecodedByteCount > 0 && area(v) > 200 * 110)
    .sort((a, b) => area(b) - area(a));
  if (!video) return false;
  video.disablePictureInPicture = false;
  return video.requestPictureInPicture().then(() => true, () => false);
}

// Qualität: quality.js meldet sich, solange ein YouTube-Video schwebt. Das Zahnrad zeichnet Nocta.
chrome.runtime.onConnect.addListener((page) => {
  const nocta = chrome.runtime.connectNative("de.nocta.umbra_video");
  page.onMessage.addListener((m) => nocta.postMessage(m));
  nocta.onMessage.addListener((m) => page.postMessage(m));
  page.onDisconnect.addListener(() => nocta.disconnect());
  nocta.onDisconnect.addListener(() => { void chrome.runtime.lastError; page.disconnect(); });
});

// Zoom (D-211): Nocta zeigt die Prozentzahl oben im Fenster und setzt sie mit Strg+0 zurück.
let zoomPort, zoomIdle;
const opened = {};
chrome.tabs.onUpdated.addListener((id, change) => {
  if (change.status === "loading" || change.url) opened[id] = Date.now();
});
chrome.tabs.onRemoved.addListener((id) => delete opened[id]);

chrome.tabs.onZoomChange.addListener(async ({ tabId, oldZoomFactor, newZoomFactor }) => {
  if (oldZoomFactor === newZoomFactor) return;
  const tab = await chrome.tabs.get(tabId).catch(() => null);
  // Jede Seite merkt sich ihren Zoom. Beim Öffnen einer anderen Seite hat ihn also niemand verstellt
  if (!tab?.active || Date.now() - (opened[tabId] || 0) < 500) return;
  if (!zoomPort) {
    zoomPort = chrome.runtime.connectNative("de.nocta.umbra_video");
    zoomPort.onDisconnect.addListener(() => { void chrome.runtime.lastError; zoomPort = null; });
  }
  zoomPort.postMessage({ zoom: Math.round(newZoomFactor * 100) });
  clearTimeout(zoomIdle);
  zoomIdle = setTimeout(() => { zoomPort?.disconnect(); zoomPort = null; }, 5000);
});

// Beim allerersten Start öffnet /usr/bin/umbra diese Erweiterung schneller, als Chromium sie
// eingerichtet hat. Einmal neu laden holt die Startseite nach.
chrome.runtime.onInstalled.addListener(async ({ reason }) => {
  if (reason !== "install") return;
  const tabs = await chrome.tabs.query({});
  // Die Adresse sieht eine Erweiterung ohne Rechte nur bei eigenen Seiten
  for (const tab of tabs) {
    if (tabs.length === 1 || tab.url?.startsWith(location.origin)) chrome.tabs.reload(tab.id);
  }
});

// Knopf in der Leiste oder Alt+P: das größte Video der Seite schwebt über allen Fenstern, noch einmal
// holt es zurück (D-155). Nocta legt das Fenster nach unten rechts und hält es oben.
chrome.action.onClicked.addListener(async (tab) => {
  const inject = { target: { tabId: tab.id }, world: "MAIN", func: toggleVideo };
  const [found] = await chrome.scripting.executeScript(inject).catch(() => []);
  if (found?.result) return;
  // Kein Video, oder eine Seite, die Chromium schützt: kurz am Knopf zeigen
  await chrome.action.setBadgeText({ tabId: tab.id, text: "–" });
  setTimeout(() => chrome.action.setBadgeText({ tabId: tab.id, text: "" }), 1500);
});

async function toggleVideo() {
  if (document.pictureInPictureElement) {
    await document.exitPictureInPicture();
    return true;
  }
  const area = (v) => { const r = v.getBoundingClientRect(); return r.width * r.height; };
  const [video] = [...document.querySelectorAll("video")]
    .filter((v) => v.readyState > 0)
    .sort((a, b) => !b.paused - !a.paused || area(b) - area(a));
  if (!video) return false;
  // Manche Seiten schalten es für ihr Video ab; hier hat der Mensch gefragt
  video.disablePictureInPicture = false;
  await video.requestPictureInPicture();
  return true;
}

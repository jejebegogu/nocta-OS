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

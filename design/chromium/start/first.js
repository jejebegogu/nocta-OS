// Beim allerersten Start öffnet /usr/bin/umbra diese Erweiterung schneller, als Chromium sie
// eingerichtet hat. Einmal neu laden holt die Startseite nach.
chrome.runtime.onInstalled.addListener(async ({ reason }) => {
  if (reason !== "install") return;
  const tabs = await chrome.tabs.query({});
  if (tabs.length === 1) chrome.tabs.reload(tabs[0].id);
});

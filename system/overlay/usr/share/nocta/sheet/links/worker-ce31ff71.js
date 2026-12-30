// Eine Zeichenkette ist ein Link, ein Objekt geht unverändert an den Helfer (open-link).
// Der Dateiname trägt die Prüfsumme des Inhalts: Chromium behält den alten Hintergrundteil sonst nach einem Update im
// Profil, und der antwortet dann auf Neues nicht. tests/system/test_sheet.sh prüft das.
chrome.runtime.onMessage.addListener((m, _, reply) => {
  chrome.runtime.sendNativeMessage("de.nocta.sheet", typeof m === "string" ? { url: m } : m, (r) => {
    const e = chrome.runtime.lastError;
    reply(r || { error: e?.message });
  });
  return true;
});

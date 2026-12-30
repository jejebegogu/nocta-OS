// Eine Zeichenkette ist ein Link, ein Objekt { html, name } wird ein PDF
chrome.runtime.onMessage.addListener((m, _, reply) => {
  chrome.runtime.sendNativeMessage("de.nocta.sheet", typeof m === "string" ? { url: m } : m, (r) => {
    const e = chrome.runtime.lastError;
    reply(r || { error: e?.message });
  });
  return true;
});

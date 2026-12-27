// Verbindet die YouTube-Seite mit Nocta, solange ihr Video schwebt (siehe worker.js)
let nocta = null;
document.addEventListener("umbra-quality", ({ detail }) => {
  if (!nocta) {
    nocta = chrome.runtime.connect();
    nocta.onMessage.addListener(({ id }) => document.dispatchEvent(new CustomEvent("umbra-quality-set", { detail: id })));
    nocta.onDisconnect.addListener(() => { nocta = null; });
  }
  nocta.postMessage(JSON.parse(detail));
});
addEventListener("leavepictureinpicture", () => { nocta?.disconnect(); nocta = null; }, true);

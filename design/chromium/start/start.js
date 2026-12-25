// Sucht mit der Suchmaschine, die in Umbra eingestellt ist (Vorgabe DuckDuckGo). Was wie eine
// Adresse aussieht, wird direkt geöffnet.
if (location.hash === "#first") chrome.tabs.update({ url: "chrome://newtab/" }); // siehe first.js

const input = document.getElementById("q");

// Texte in der Sprache von Umbra (_locales)
const t = chrome.i18n.getMessage;
document.documentElement.lang = chrome.i18n.getUILanguage();
document.title = t("title");
input.placeholder = input.ariaLabel = t("placeholder");
document.getElementById("go").ariaLabel = t("search");

function address(text) {
  if (/\s/.test(text)) return null;
  if (/^(https?|file|chrome):\/\//i.test(text)) return text;
  if (/^localhost(:\d+)?(\/|$)/i.test(text)) return "http://" + text;
  return /^([a-z0-9äöüß-]+\.)+[a-zäöü]{2,}(:\d+)?([/?#]|$)/i.test(text) ? "https://" + text : null;
}

document.getElementById("search").addEventListener("submit", (e) => {
  e.preventDefault();
  const text = input.value.trim();
  if (!text) return input.focus();
  const url = address(text);
  // chrome:// darf eine Seite nur über die Tab-Schnittstelle öffnen
  if (url) chrome.tabs.update({ url });
  else chrome.search.query({ text, disposition: "CURRENT_TAB" });
});

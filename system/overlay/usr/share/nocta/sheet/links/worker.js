chrome.runtime.onMessage.addListener((url) => { chrome.runtime.sendNativeMessage("de.nocta.sheet", { url }, () => void chrome.runtime.lastError); });

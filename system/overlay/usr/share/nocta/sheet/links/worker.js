chrome.runtime.onMessage.addListener((url) => { chrome.runtime.sendNativeMessage("de.nocta.sheet", { url }, () => console.log("native", chrome.runtime.lastError?.message)); });

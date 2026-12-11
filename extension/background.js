// Keep the learning pipeline in the worker so closing the popup doesn't cancel it.
import { ready, run_add_learning, run_focus_page_learning } from "./background_wasm.js";

ready.catch((error) => console.error("[OWLS] Could not load the worker:", error));

const handlers = {
  async add_learning(message, sender) {
    if (!isPopup(sender)) throw new Error("Open the OWLS popup to add a URL.");
    await ready;
    await run_add_learning(message.url, message.dateOverride, message.useAiSummary);
  },

  async get_focus_page_target(_message, sender) {
    if (!isPopup(sender)) {
      return { target: checkedTarget(sender.tab?.id, sender.documentId, sender.url, sender.frameId) };
    }

    const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true, windowType: "normal" });
    if (!tab || !isWebUrl(tab.url)) throw new Error("Can't read this page. Open a web page and try again.");

    const [document] = await chrome.scripting.executeScript({
      target: { tabId: tab.id },
      func: () => location.href,
    });
    if (document?.result !== tab.url) throw new Error("The page changed. Try again from the page you want to add.");
    return { target: checkedTarget(tab.id, document.documentId, document.result, document.frameId) };
  },

  async add_focus_page_learning(message, sender) {
    const { tabId, documentId, url } = message.target ?? {};
    checkedTarget(tabId, documentId, url, 0);
    if (!isPopup(sender) && (sender.tab?.id !== tabId || sender.documentId !== documentId || sender.frameId !== 0 || sender.url !== url)) {
      throw new Error("The page changed. Try again from the page you want to add.");
    }
    await ready;
    await run_focus_page_learning(tabId, documentId, url, message.dateOverride, message.summaryApproved === true);
  },
};

function isPopup(sender) {
  return sender.url === chrome.runtime.getURL("index.html");
}

function isWebUrl(url) {
  return /^https?:\/\//.test(url ?? "");
}

function checkedTarget(tabId, documentId, url, frameId) {
  if (!Number.isInteger(tabId) || tabId < 0 || typeof documentId !== "string" || !documentId || !isWebUrl(url) || frameId !== 0) {
    throw new Error("Can't read this page. Open a web page and try again.");
  }
  return { tabId, documentId, url };
}

chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  if (!Object.hasOwn(handlers, message?.type)) return false;

  handlers[message.type](message, sender).then(
    (result) => sendResponse({ ok: true, ...result }),
    (error) => sendResponse({ ok: false, message: String(error?.message ?? error) }),
  );
  return true;
});

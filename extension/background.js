// Keep the learning pipeline in the worker so closing the popup doesn't cancel it.
import { ready, clear_history, run_add_learning, run_focus_page_learning } from "./background_wasm.js";

ready.catch((error) => console.error("[OWLS] Could not load the worker:", error));

const handlers = {
  async add_learning(message, sender) {
    if (!isPopup(sender)) throw new Error("Open the OWLS popup to add a URL.");
    await ready;
    await run_add_learning(message.url, message.dateOverride, message.useAiSummary);
  },

  async get_focus_page_target(_message, sender) {
    let target;
    let expectedUrl;
    if (isPopup(sender)) {
      const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true, windowType: "normal" });
      if (!tab || !isWebUrl(tab.url)) throw new Error("Can't read this page. Open a web page and try again.");
      target = { tabId: tab.id };
      expectedUrl = tab.url;
    } else {
      const { tabId, documentId } = checkedTarget(sender.tab?.id, sender.documentId, sender.url, sender.frameId);
      // sender.url can still be the initial URL after same-document navigation.
      target = { tabId, documentIds: [documentId] };
    }

    const [document] = await chrome.scripting.executeScript({ target, func: () => location.href });
    if (expectedUrl && document?.result !== expectedUrl) {
      throw new Error("The page changed. Try again from the page you want to add.");
    }
    return { target: checkedTarget(target.tabId, document?.documentId, document?.result, document?.frameId) };
  },

  async add_focus_page_learning(message, sender) {
    const { tabId, documentId, url } = message.target ?? {};
    checkedTarget(tabId, documentId, url, 0);
    if (!isPopup(sender) && (sender.tab?.id !== tabId || sender.documentId !== documentId || sender.frameId !== 0)) {
      throw new Error("The page changed. Try again from the page you want to add.");
    }
    await ready;
    await run_focus_page_learning(tabId, documentId, url, message.dateOverride, message.summaryApproved === true);
  },

  async get_learning_draft(_message, sender) {
    const key = formDraftKey(sender);
    const stored = await chrome.storage.session.get(key);
    return { draft: stored[key] };
  },

  async learning_draft_filled(_message, sender) {
    await chrome.storage.session.remove(formDraftKey(sender));
  },

  async clear_history(_message, sender) {
    if (!isPopup(sender)) throw new Error("Open the OWLS popup to clear history.");
    await ready;
    await clear_history();
  },
};

function isPopup(sender) {
  return sender.url === chrome.runtime.getURL("index.html");
}

function formDraftKey(sender) {
  const url = new URL(sender.url ?? "about:blank");
  if (!sender.tab || sender.frameId !== 0 || url.origin !== "https://yourlearning.ibm.com"
    || !["/add-learning", "/add-learning/"].includes(url.pathname)) {
    throw new Error("Only the YourLearning form can read its draft.");
  }
  return `learning_draft:${sender.tab.id}`;
}

chrome.tabs.onRemoved.addListener((tabId) => {
  chrome.storage.session.remove(`learning_draft:${tabId}`).catch(console.error);
});

// Manifest scripts do not replace panels in documents that are already open.
async function restoreOpenTabPanels() {
  try {
    const tabs = await chrome.tabs.query({ discarded: false });
    await Promise.allSettled(tabs
      .filter(({ id, url }) => Number.isInteger(id) && id >= 0 && isWebUrl(url)
        && !url.startsWith("https://yourlearning.ibm.com/add-learning"))
      .map(({ id }) => chrome.scripting.executeScript({ target: { tabId: id }, files: ["panel.js"] })));
  } catch (error) {
    console.warn("[OWLS] Could not restore panels in open tabs:", error);
  }
}

chrome.runtime.onStartup.addListener(restoreOpenTabPanels);
chrome.runtime.onInstalled.addListener(({ reason }) => {
  if (reason === "update") chrome.storage.local.remove("PENDING_ADD_LEARNING").catch(console.error);
  if (reason === "install" || reason === "update" || reason === "chrome_update") return restoreOpenTabPanels();
});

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

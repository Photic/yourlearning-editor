import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { beforeEach, test } from "node:test";
import { setImmediate as tick } from "node:timers/promises";

const bundle = new URL("../dist/public/", import.meta.url);
const wasm = readFileSync(new URL("background_bg.wasm", bundle));
const popup = { url: "chrome-extension://owls/index.html" };
const destination = "https://yourlearning.ibm.com/add-learning";
const sampleText = "Reading and reflection help us learn new things. A short break gives us time to think about today's lesson. ".repeat(12);
const firstUrl = "https://reading.example.invalid/first";
const secondUrl = "https://reading.example.invalid/second";
const fakeToken = "synthetic-test-token";
const local = new Map();
const session = new Map();
const pages = new Map();
const draftsOpened = [];
const requests = [];
let onMessage, onClosed, activeTab, id, holdHistoryRead, failOpening, respond, wasmLoads = 0;

function page(url, title = "Reading notes", text = sampleText) {
  return { url, title, text, html: `<title>${title}</title><article><h1>${title}</h1><p>${text}</p></article>` };
}

function tabPage(tabId, url, title, text) {
  pages.set(tabId, { ...page(url, title, text), documentId: `doc-${tabId}` });
}

function mockStorage(store) {
  return {
    async get(keys) {
      const list = Array.isArray(keys) ? keys : [keys];
      const snapshot = Object.fromEntries(list.map((key) => [key, structuredClone(store.get(key))]));
      if (list.includes("learning_history")) {
        const hold = holdHistoryRead;
        holdHistoryRead = null;
        if (hold) await hold();
        await tick();
      }
      return snapshot;
    },
    async set(items) {
      for (const [key, value] of Object.entries(items)) store.set(key, structuredClone(value));
    },
    async remove(key) {
      store.delete(key);
    },
  };
}

globalThis.chrome = {
  runtime: {
    getURL: (path) => `chrome-extension://owls/${path}`,
    onInstalled: { addListener() {} },
    onMessage: { addListener: (fn) => { onMessage = fn; } },
  },
  storage: { local: mockStorage(local), session: mockStorage(session) },
  tabs: {
    query: async () => [{ id: activeTab, url: pages.get(activeTab).url }],
    get: async () => ({ status: "complete" }),
    async create({ url }) {
      const tabId = ++id;
      if (url !== "about:blank") tabPage(tabId, url);
      return { id: tabId };
    },
    async update(tabId, { url }) {
      assert.equal(url, destination);
      assert.ok(session.has(`learning_draft:${tabId}`), "draft must exist before navigation");
      if (failOpening) throw new Error("Tab could not navigate");
      draftsOpened.push(tabId);
    },
    remove: async (tabId) => { pages.delete(tabId); onClosed(tabId); },
    onRemoved: { addListener: (fn) => { onClosed = fn; } },
  },
  scripting: {
    async executeScript({ target, func, args = [] }) {
      const current = pages.get(target.tabId);
      if (!current || (target.documentIds && !target.documentIds.includes(current.documentId))) {
        throw new Error("No matching document in the selected tab.");
      }
      globalThis.location = { href: current.url };
      globalThis.document = {
        title: current.title,
        body: { innerText: current.text },
        documentElement: { outerHTML: current.html },
      };
      try {
        return [{ documentId: current.documentId, frameId: 0, result: func(...args) }];
      } finally {
        delete globalThis.location;
        delete globalThis.document;
      }
    },
  },
};

globalThis.fetch = async (input, init) => {
  const url = String(input);
  if (url === "./background_bg.wasm" || url === new URL("background_bg.wasm", bundle).href) {
    wasmLoads += 1;
    return new Response(wasm, { headers: { "Content-Type": "application/wasm" } });
  }
  requests.push({ url, init });
  return respond(url, init);
};

await import(new URL("background.js", bundle));
await (await import(new URL("background_wasm.js", bundle))).ready;

beforeEach(() => {
  local.clear();
  session.clear();
  pages.clear();
  draftsOpened.length = 0;
  requests.length = 0;
  id = 100;
  activeTab = 1;
  failOpening = false;
  holdHistoryRead = null;
  respond = (url) => [firstUrl, secondUrl].includes(url)
    ? new Response(page(url).html)
    : new Response(null, { status: 503 });
});

function message(type, fields = {}, sender = popup) {
  return new Promise((resolve, reject) => {
    if (!onMessage({ type, ...fields }, sender, resolve)) reject(new Error(`Unknown message ${type}`));
  });
}

function add(url, useAiSummary = false) {
  return message("add_learning", { url, useAiSummary, dateOverride: "2026-03-20" });
}

function capture(target, summaryApproved, sender = popup) {
  return message("add_focus_page_learning", { target, summaryApproved, dateOverride: "2026-03-20" }, sender);
}

function form(tabId) {
  return { tab: { id: tabId }, frameId: 0, url: destination };
}

function history() {
  return local.get("learning_history");
}

test("summary consent stays with the selected document when focus changes", async () => {
  tabPage(1, firstUrl, "First page", `First page notes. ${sampleText}`);
  tabPage(2, secondUrl, "Second page", `Second page notes. ${sampleText}`);
  local.set("HF_API_TOKEN", fakeToken);
  const chosen = await message("get_focus_page_target");
  assert.equal(chosen.target.tabId, 1);
  assert.equal(requests.length, 0);
  activeTab = 2;
  respond = (url, init) => {
    assert.equal(new URL(url).hostname, "router.huggingface.co");
    assert.match(JSON.parse(init.body).inputs, /First page notes/);
    return Response.json([{ summary_text: `${"a".repeat(181)}é İstanbul` }]);
  };
  assert.equal((await capture(chosen.target, true)).ok, true);
  assert.equal(requests.length, 1);
  const { draft } = await message("get_learning_draft", {}, form(draftsOpened[0]));
  assert.equal(draft.url, firstUrl);
  assert.match(draft.description, /İstanbul/);
  assert.equal(wasmLoads, 1);
});

test("navigation or a changed URL invalidates approval", async () => {
  local.set("HF_API_TOKEN", fakeToken);
  tabPage(1, firstUrl);
  const { target } = await message("get_focus_page_target");
  pages.get(1).url = secondUrl;
  assert.equal((await capture(target, true)).ok, false);
  pages.get(1).url = firstUrl;
  pages.get(1).documentId = "new-document-at-same-url";
  assert.equal((await capture(target, true)).ok, false);
  assert.deepEqual(requests, []);
  assert.deepEqual(draftsOpened, []);
});

test("the panel uses its own tab and only explicit approval enables a summary", async () => {
  tabPage(1, firstUrl);
  tabPage(2, secondUrl);
  const sender = { tab: { id: 2 }, frameId: 0, documentId: "doc-2", url: secondUrl };
  const { target } = await message("get_focus_page_target", {}, sender);
  assert.equal(target.tabId, 2);
  local.set("HF_API_TOKEN", fakeToken);
  assert.equal((await capture({ ...target, tabId: 1 }, true, sender)).ok, false);
  assert.equal((await capture(target, undefined, sender)).ok, true);
  assert.deepEqual(requests, []);
  assert.equal(history()[0].url, secondUrl);
});

test("concurrent adds keep their own drafts and the same-title history entries", async () => {
  const results = await Promise.all([add(firstUrl), add(secondUrl)]);
  assert.ok(results.every(({ ok }) => ok), JSON.stringify(results));
  const [first, second] = draftsOpened;
  const firstForm = form(first);
  const secondForm = form(second);
  const firstDraft = await message("get_learning_draft", { tabId: second }, firstForm);
  const secondDraft = await message("get_learning_draft", {}, secondForm);
  assert.equal(firstDraft.draft.isVideo, false);
  assert.deepEqual(new Set([firstDraft.draft.url, secondDraft.draft.url]), new Set([firstUrl, secondUrl]));
  assert.deepEqual(new Set(history().map(({ url }) => url)), new Set([firstUrl, secondUrl]));
  assert.equal((await message("get_learning_draft", {}, { ...firstForm, url: firstUrl })).ok, false);
  assert.equal((await message("get_learning_draft", {}, form(50))).draft, undefined);
  await message("learning_draft_filled", {}, firstForm);
  assert.equal((await message("get_learning_draft", {}, firstForm)).draft, undefined);
  assert.equal((await message("get_learning_draft", {}, secondForm)).draft.url, secondDraft.draft.url);
  onClosed(second);
  assert.equal(session.size, 0);
  await add(secondUrl);
  assert.deepEqual(history().map(({ url }) => url), [secondUrl, firstUrl]);
});

test("clearing history waits for an in-flight history write", async () => {
  const read = Promise.withResolvers();
  const release = Promise.withResolvers();
  holdHistoryRead = async () => { read.resolve(); await release.promise; };
  const adding = add(firstUrl);
  await Promise.race([read.promise, adding.then(() => assert.fail("Add finished before writing history"))]);
  let cleared = false;
  const clearing = message("clear_history").then((result) => {
    assert.equal(result.ok, true);
    cleared = true;
  });
  await tick();
  try {
    assert.equal(cleared, false);
  } finally {
    release.resolve();
    await Promise.all([adding, clearing]);
  }
  assert.deepEqual(history(), []);
});

test("a failed tab navigation leaves no stale draft", async () => {
  failOpening = true;
  const result = await add(firstUrl);
  assert.equal(result.ok, false);
  assert.match(result.message, /could not navigate/i);
  assert.equal(session.size, 0);
  assert.equal(history(), undefined);
});

test("unavailable Spotify metadata does not open a blank draft", async () => {
  const result = await add("https://open.spotify.com/episode/test123");
  assert.equal(result.ok, false);
  assert.match(result.message, /metadata from Spotify/);
  assert.equal(requests.length, 3);
  assert.deepEqual(draftsOpened, []);
});

test("only video sources ask the form to select Video", async () => {
  respond = () => Response.json({ title: "Video title", duration: 125 });
  assert.equal((await add("https://vimeo.com/100")).ok, true);
  assert.equal((await message("get_learning_draft", {}, form(draftsOpened[0]))).draft.isVideo, true);
});

test("pasted links never auto-summarize text from the browser-tab fallback", async () => {
  local.set("HF_API_TOKEN", fakeToken);
  respond = () => new Response(null, { status: 403 });
  assert.equal((await add(firstUrl, true)).ok, true);
  assert.deepEqual(requests.map(({ url }) => url), [firstUrl]);
  assert.match(history()[0].info.warning, /summary skipped for browser-loaded content/);
});

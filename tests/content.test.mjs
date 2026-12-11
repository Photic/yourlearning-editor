import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const script = readFileSync(new URL("../extension/content.js", import.meta.url), "utf8");

async function fill({ readyAt = 400, video = false, resetTitle = false, keepEndDateDisabled = false } = {}) {
  let now = 0;
  let menuOpened;
  let selectedVideo = false;
  const messages = [];
  const statuses = [];
  const draft = {
    title: "Reading notes",
    url: "https://example.invalid/reading",
    description: "Readable text",
    today: "2026/03/20",
    hours: 1,
    minutes: 10,
    isVideo: video,
  };

  class Field {
    tagName = "INPUT";
    set value(value) { this.text = value; }
    get value() { return this.text; }
    dispatchEvent(event) {
      if (resetTitle && this === title && event.type === "change") this.value = "";
    }
  }
  const [title, url, start, end, hours, minutes] = Array.from({ length: 6 }, () => new Field());
  start.placeholder = end.placeholder = "yyyy/mm/dd";
  end.disabled = keepEndDateDisabled;
  const description = Object.assign(new Field(), { tagName: "TEXTAREA", closest: () => document });
  const list = { querySelectorAll: () => now < menuOpened + 400 ? [{ textContent: "Other" }] : [
    { textContent: "Video", click() { selectedVideo = true; } },
  ] };
  const activity = { click() { menuOpened = now; }, getAttribute: () => "activity-list" };
  const document = {
    querySelector(selector) {
      if (now < readyAt) return null;
      return selector === "textarea" ? description : activity;
    },
    querySelectorAll(selector) {
      if (now < readyAt) return [];
      if (selector.startsWith('input[type="text"]')) return [title, url];
      if (selector.startsWith("input[placeholder")) return [start, end].filter((field) => !field.disabled);
      if (selector.startsWith('input[type="number"]')) return [hours, minutes];
      return [];
    },
    getElementById: () => list,
    createElement: () => ({ setAttribute() {} }),
    body: { prepend: (status) => statuses.push(status.textContent) },
  };
  await runInNewContext(script, {
    document,
    HTMLInputElement: Field,
    HTMLTextAreaElement: Field,
    Event,
    FocusEvent: Event,
    Date: { now: () => now },
    setTimeout(fn, delay) { now += delay; queueMicrotask(fn); },
    chrome: { runtime: { async sendMessage({ type }) {
      messages.push(type);
      return { ok: true, draft };
    } } },
  });
  return { messages, statuses, title: title.value, selectedVideo, menuOpened };
}

test("acknowledges a late form after filling it without setting a non-video activity", async () => {
  const result = await fill();
  assert.equal(result.title, "Reading notes");
  assert.equal(result.menuOpened, undefined);
  assert.deepEqual(result.messages, ["get_learning_draft", "learning_draft_filled"]);
  assert.match(result.statuses[0], /Choose an activity type/);
});

test("waits for the Video option instead of stopping at an unrelated menu item", async () => {
  const result = await fill({ video: true });
  assert.equal(result.selectedVideo, true);
  assert.deepEqual(result.messages, ["get_learning_draft", "learning_draft_filled"]);
  assert.match(result.statuses[0], /Review and submit/);
});

test("can autofill using the start date when the end date is disabled", async () => {
  const result = await fill({ keepEndDateDisabled: true });
  assert.deepEqual(result.messages, ["get_learning_draft", "learning_draft_filled"]);
});

test("leaves the draft for retry when the form is missing or rejects a value", async () => {
  for (const options of [{ readyAt: 16000 }, { resetTitle: true }]) {
    const result = await fill(options);
    assert.deepEqual(result.messages, ["get_learning_draft"]);
    assert.match(result.statuses[0], /Reload this tab to retry/);
  }
});

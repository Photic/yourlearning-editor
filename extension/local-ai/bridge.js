let opening;

async function openModelDocument() {
  if (!chrome.offscreen || !chrome.runtime.getContexts) {
    throw new Error("This browser does not support the Local AI edition.");
  }
  const url = "local-ai/offscreen.html";
  const contexts = await chrome.runtime.getContexts({
    contextTypes: ["OFFSCREEN_DOCUMENT"],
    documentUrls: [chrome.runtime.getURL(url)],
  });
  if (!contexts.length) {
    await chrome.offscreen.createDocument({
      url,
      reasons: ["WORKERS"],
      justification: "Run the bundled summarization model in a dedicated worker.",
    });
  }
}

export async function summarizeLocally(text) {
  // Concurrent adds can share the one offscreen document.
  await (opening ??= openModelDocument().finally(() => { opening = undefined; }));
  const result = await chrome.runtime.sendMessage({ type: "summarize_locally", text });
  if (!result?.ok) throw new Error(result?.message ?? "The local model did not respond.");
  return result.summary;
}

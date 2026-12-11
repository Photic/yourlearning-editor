const SUMMARY_LIMIT_MS = 25_000;
const IDLE_LIMIT_MS = 60_000;
const TIMEOUT_MESSAGE = "The local model took too long on this device.";
let modelWorker;
let idleTimer;
let queue = Promise.resolve();

function stopModel() {
  modelWorker?.terminate();
  modelWorker = undefined;
}

async function summarize(text, signal) {
  signal.throwIfAborted();
  clearTimeout(idleTimer);
  try {
    const worker = modelWorker ??= new Worker("inference.js", { type: "module" });
    return await new Promise((resolve, reject) => {
      const timeout = () => reject(new Error(TIMEOUT_MESSAGE));
      signal.addEventListener("abort", timeout, { once: true });
      worker.onmessage = ({ data }) => {
        signal.removeEventListener("abort", timeout);
        if (data.summary) resolve(data.summary);
        else reject(new Error("The bundled model could not produce a summary."));
      };
      worker.onerror = () => {
        signal.removeEventListener("abort", timeout);
        reject(new Error("Could not start the bundled model."));
      };
      worker.postMessage(text);
    });
  } catch (error) {
    stopModel();
    throw error;
  } finally {
    idleTimer = setTimeout(stopModel, IDLE_LIMIT_MS);
  }
}

chrome.runtime.onMessage.addListener((message, sender, reply) => {
  if (message?.type !== "summarize_locally" || sender.url !== chrome.runtime.getURL("background.js")) return false;
  if (typeof message.text !== "string" || !message.text.trim() || message.text.length > 6000) {
    reply({ ok: false, message: "The local model received invalid input." });
    return false;
  }
  const signal = AbortSignal.timeout(SUMMARY_LIMIT_MS);
  const timeout = () => reply({ ok: false, message: TIMEOUT_MESSAGE });
  signal.addEventListener("abort", timeout, { once: true });
  queue = queue.then(async () => {
    try {
      const summary = await summarize(message.text, signal);
      if (!signal.aborted) reply({ ok: true, summary });
    } catch (error) {
      if (!signal.aborted) reply({ ok: false, message: error.message });
    } finally {
      signal.removeEventListener("abort", timeout);
    }
  });
  return true;
});

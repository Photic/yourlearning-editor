import { env, pipeline } from "./vendor/transformers.js";

env.allowRemoteModels = false;
env.allowLocalModels = true;
env.useBrowserCache = false;
env.localModelPath = new URL("./models/", import.meta.url).href;
env.backends.onnx.wasm.wasmPaths = new URL("./vendor/", import.meta.url).href;
env.backends.onnx.wasm.numThreads = 1; // CPU WASM also works without WebGPU.

let model;
self.onmessage = async ({ data: text }) => {
  try {
    const summarize = await (model ??= pipeline("summarization", "distilbart-cnn-6-6", {
      device: "wasm",
      dtype: "q8",
      local_files_only: true,
    }));
    const [result] = await summarize(text, { max_new_tokens: 96, num_beams: 2 });
    self.postMessage({ summary: result?.summary_text?.trim() });
  } catch {
    self.postMessage({});
  }
};

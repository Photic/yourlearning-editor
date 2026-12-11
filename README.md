# OWLS

**OWLS** (Organising Web Links & Summaries) is a Chrome extension that turns articles, videos, and podcasts into prefilled [IBM YourLearning](https://yourlearning.ibm.com/add-learning) drafts. Paste a link or use **Add Page Learning** in the popup or **Add this page** on the in-page panel. Review the draft in YourLearning, choose an activity type if needed, and submit it yourself.

Settings and draft history stay in the browser. Spotify may send the episode URL to Jina Reader to recover its metadata. The extension does not track whether you submit a draft.

## Install

Choose one ZIP from [GitHub Releases](https://github.com/Photic/yourlearning-editor/releases):

| Edition | Summary options | Browser |
|---|---|---|
| **Standard** — `owls-extension-<version>.zip` (~1 MB) | No bundled model. Optional cloud summaries require a Hugging Face token and inference credits. OWLS asks before sending text from the current page. | Chrome 106+ or compatible Chromium |
| **Local AI** — `owls-extension-local-ai-<version>.zip` (~206 MB) | Includes an 8-bit DistilBART model. No token, no inference fees, and no cloud fallback. | Chrome 116+ or compatible Chromium. Tested on Chrome 158 and Helium 0.22.5.1. |

Unzip the chosen archive. In your browser's extensions page (`chrome://extensions` in Chrome), enable **Developer mode**, click **Load unpacked**, and select the folder. Enable only one edition at a time; separate unpacked installs have separate settings and history.

In Local AI, turn on **Use local AI summary** in the popup. The model runs on the CPU; it doesn't need WebGPU or the browser's built-in AI. It summarizes the first 3,000 characters of the extracted text or YouTube captions and works best in English. Loading a source URL or fetching captions still needs internet access. Firefox is not supported by either package yet.

OWLS restores the side panel on open web pages after browser startup or an update without reloading the pages. If an old panel stops responding, refresh just the source tab or use **Add Page Learning** in the popup.

If the form takes too long to load, reload the draft's YourLearning tab to retry. Pending autofill drafts last until they're filled, their tab closes, or the browser or extension restarts.

## Build and test

The popup and service worker are built with Rust and WebAssembly. Use Rust stable, Dioxus CLI 0.7.9, and Node.js 24:

```sh
rustup target add wasm32-unknown-unknown
cargo install dioxus-cli --version '=0.7.9' --locked
cargo test --locked --all-targets
./build-extension.sh            # Standard
node --test tests/*.test.mjs

cargo test --locked --all-targets --features local-ai
./build-extension.sh --local-ai  # Bundles the model and its runtime
node --test tests/*.test.mjs
```

Each build replaces `dist/public`. Load that folder as an unpacked extension. The Local AI build downloads checksum-verified assets into `target/owls-local-ai`; the weights are not stored in Git. The tests use mock browser APIs and don't require an IBM account, a Hugging Face token, or access to the source sites.

## Release versions

Push a `vMAJOR.MINOR.PATCH` tag like `v1.2.1` and GitHub Actions sets the browser-visible version to `1.2.1` in both ZIPs. No manual manifest or Cargo version bump is needed.

Local builds use the nearest version tag reachable from `HEAD`, or the manifest's default if no version tag is available. To test a specific version locally, use `OWLS_RELEASE_TAG=v1.2.1 ./build-extension.sh`.

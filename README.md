# OWLS

**OWLS** (Organising Web Links & Summaries) is a Chrome extension that turns articles, videos, and podcasts into prefilled [IBM YourLearning](https://yourlearning.ibm.com/add-learning) drafts. Paste a link or use **Add Page Learning** in the popup or **Add this page** on the in-page panel. Review the draft in YourLearning, choose an activity type if needed, and submit it yourself.

Settings and draft history stay in the browser. When you enable AI summaries and add the current page, OWLS asks before sending text to Hugging Face. Spotify may send the episode URL to Jina Reader to recover its metadata. The extension does not track whether you submit a draft.

## Install

1. Download and unzip an extension bundle from [Releases](https://github.com/Photic/yourlearning-editor/releases).
2. In Chrome 106 or newer, go to `chrome://extensions` and enable **Developer mode**.
3. Click **Load unpacked** and select the unzipped folder.

If the form takes too long to load, reload the draft's YourLearning tab to retry. Pending autofill drafts last until they're filled, their tab closes, or the browser or extension restarts.

## Build and test

The popup and service worker are built with Rust and WebAssembly. Use Rust stable, Dioxus CLI 0.7.9, and Node.js 24 for the tests:

```sh
rustup target add wasm32-unknown-unknown
cargo install dioxus-cli --version '=0.7.9' --locked
cargo test --locked --all-targets
./build-extension.sh
node --test tests/*.test.mjs
```

Load `dist/public` as an unpacked extension. The tests use mock browser APIs and don't require an IBM account, a Hugging Face token, or access to the source sites.

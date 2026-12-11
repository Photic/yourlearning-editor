# AGENTS.md

This file provides context for any AI agent working on this project. **Keep it up to date.**

> **Maintenance rule:** If you make a user-requested change that affects the application's functionality, UI, or style, you must update the relevant sections of this file in the same task.

---

## What is OWLS?

**OWLS** (Organising Web Links & Summaries) is a Chrome extension (Manifest V3)
for logging personal learning entries. The user supplies a URL — by pasting one
into the popup, or by capturing the page they're already on — and the extension
fetches metadata, optionally generates an AI summary, and opens a prefilled
IBM YourLearning draft. The extension records the draft in local history, not
whether it's submitted. The user reviews it, chooses an activity type if needed,
and submits it.

Both halves are Rust compiled to WASM: the popup UI and the background service
worker are two binary targets of one crate. There is no server, no database,
and no native host. Settings and history use `chrome.storage.local`; pending
form drafts use `chrome.storage.session`, one per destination tab.

**Supported content sources:**
- YouTube (`youtube.com/watch`, `youtu.be/`)
- Apple Podcasts (`podcasts.apple.com`)
- Spotify Episodes (`open.spotify.com/episode/`)
- Vimeo (`vimeo.com/`)
- RSS/podcast feeds (well-known feed hosts, `/feed`, `.rss`, `.xml`)
- Articles (any other `https://` URL) — the markup is fetched directly and the
  article read out of it locally. A plain fetch can't run a page's JS, so when
  it yields no article (an SPA shell, a bot check, an empty page), the URL is
  loaded in an inactive background tab and read from that tab's rendered DOM
  instead — a real tab runs the scripts and clears the checks a bare request
  cannot.
- **Focus page** — instead of pasting a URL, the "Add Page Learning" button in
  the popup captures the DOM of the browser's currently active tab (only on
  that explicit click — never passively). Requires the `scripting` extension
  permission.
- **In-page panel** — the same capture, reachable without opening the popup.
  `extension/panel.js` runs on every page and draws a thin rail against the
  right edge of the viewport; hovering it slides out a card with one button.
  Both entry points send the identical `add_focus_page_learning` message and
  are subject to the identical consent rules — see **In-page panel** below.

**Page content is parsed locally.** Captured HTML goes through
`extract_article` in `learning/common.rs`, a readability pass
(`dom_smoothie`, a Rust port of the algorithm behind Firefox's Reader View)
that scores the document and returns the article's title and text. Site
structure varies too much to hand-parse, and raw `innerText` can't separate
nav/ads/boilerplate from the article — but a body under
`MIN_ARTICLE_WORDS` is rejected rather than used, since that's what a
bot-check interstitial or a consent wall looks like. When readability fails on
a DOM already in hand, `innerText` is the last resort and the entry carries a
warning saying so.

Only YouTube/Apple/Spotify/RSS/Vimeo handlers skip reading the rendered HTML;
they fetch metadata from the source instead. Routing uses the parsed hostname
and path, not substrings of the whole URL.

Spotify may call Jina Reader (`GET https://r.jina.ai/<episode-url>`) when
its episode title or description is missing from the direct responses. That
fallback sends the episode URL, not the captured page. It can fail if Jina's
anonymous rate limit is hit.

**Summaries** are off by default in both editions. In Standard, current-page
capture asks before sending text to Hugging Face. Pasted articles whose text
comes from the background-tab fallback are never sent to Hugging Face; use
current-page capture to approve sharing instead. Local AI runs the bundled
DistilBART model on the CPU and can summarize browser-loaded articles without
a cloud consent prompt. It doesn't read the HF token or fall back to the cloud.
Both editions pin current-page capture to the tab ID, document ID, and URL
and reject navigation or a changed URL.

**Entry date** — a user-supplied date wins. Articles and captured pages use
today; videos and podcasts can use their publication date when available.

---

## Tech Stack

| Layer | Technology |
|---|---|
| Packaging | Manifest V3; Chrome 106+ for Standard, 116+ for Local AI |
| Popup UI | Rust + [Dioxus](https://dioxuslabs.com/) 0.7, compiled to WASM (`src/main.rs`) |
| Background worker | Rust compiled to WASM (`src/bin/background.rs`), loaded by `extension/background.js` |
| Browser APIs | `wasm-bindgen` bindings to `chrome.*` — no JS wrapper library |
| HTTP | JS `fetch()` via `wasm-bindgen` (`src/http.rs`) |
| Persistence | `chrome.storage.local` for settings/history, `chrome.storage.session` for pending drafts |
| Readability | [`dom_smoothie`](https://crates.io/crates/dom_smoothie) 0.18 |
| AI summaries | Standard: Hugging Face Inference API. Local AI: bundled DistilBART and Transformers.js over CPU WASM |

The pipeline runs in the **background worker**, not the popup: Chrome tears a
popup's JS down when it loses focus, but the service worker can keep running
subject to Chrome's time limits.
The popup hands requests off via `chrome.runtime.sendMessage`. History writes
and clears run in the worker under one lock. Adding a URL that is already in
history moves it to the top; different URLs can have the same title.

In Local AI, a WASM binding calls `extension/local-ai/bridge.js`, which opens
an offscreen extension document. Its dedicated worker runs the local model
with queued requests, a 25-second request limit, and a 60-second idle timeout
to free the model. Only the bundled assets are used; the first 3,000 characters
of source text are passed to it. Source metadata and captions still come from
the internet. Firefox needs a separate extension port; the current manifest
and capture path depend on Chromium APIs.

The YourLearning content script requests only its own tab's draft. It waits for
the form, verifies that the fields kept their values, then acknowledges autofill.
On failure the draft remains available if the user reloads the same tab. Closing
the tab or restarting the browser or extension discards pending autofill drafts.
Only YouTube and Vimeo drafts try to select Video; other types are chosen by the
user.

---

## Project Layout

```text
src/                    # One crate (`owls-ui`), two WASM binary targets
  main.rs               # Popup entry point — launches the Dioxus app
  app.rs                # Every UI component, tab, and the toast system
  lib.rs                # Module declarations, shared by both targets
  bin/background.rs     # Worker entry point — the #[wasm_bindgen] exports
  browser.rs            # chrome.tabs / chrome.scripting / chrome.runtime bindings
  storage.rs            # chrome.storage.local — settings + history
  http.rs               # JS fetch() bindings: GET / POST-JSON with timeout
  learning/
    mod.rs              # Re-exports the learning entry points
    common.rs           # URL routing, readability, LIX, summaries, draft handoff
    article.rs          # Article + focus-page handlers
    youtube.rs
    apple_podcast.rs
    spotify_podcast.rs
    rss_podcast.rs
    vimeo.rs
assets/
  styles.css            # All popup styles (single stylesheet)
extension/              # Static extension files, copied into the bundle as-is
  manifest.json         # MV3 manifest template and untagged fallback version
  background.js         # Service worker: waits for WASM and routes messages
  content.js            # Autofills the YourLearning form
  panel.js              # The in-page rail (see below)
  local-ai/             # Offscreen bridge and model worker, Local AI only
  icon{16,32,48,128}.png
dist/public/            # Build output — this is what you load unpacked
build-extension.sh      # Builds Standard, or Local AI with --local-ai
scripts/build-manifest.mjs # Set the packaged version from the Git tag and configure the edition
scripts/bundle-local-ai.sh # Packages checksummed model/runtime assets
tests/                  # Node tests for the manifests, form and packaged worker
release.sh              # Tag the current commit, push and publish the release
add-learning.sh         # Standalone bash predecessor (yt-dlp → form fill);
                        # not part of the extension or its build
```

**The two targets are built differently**, which `build-extension.sh` exists to
paper over. The popup goes through `dx bundle` (it's a real Dioxus app with
HTML and assets); the worker goes through `dx build --bin background`, since it
has no UI and needs none of that packaging. The worker's generated glue
hardcodes a hashed `.wasm` filename. The script renames the worker outputs and
exports Dioxus's existing initialization promise so the worker waits for one
WASM instance. `dist` and the `target/dx` output for both binaries are cleared
before rebuilding to avoid shipping stale assets. Use dx 0.7.9 and the checked-in
Cargo lockfile. The workflow builds and tests both editions on pull requests,
`main`, and version tags. A `vMAJOR.MINOR.PATCH` tag sets `version` in both
packaged manifests; it does not modify the source manifest or Cargo files. Local
builds use the nearest reachable version tag unless `OWLS_RELEASE_TAG` is set.
Version tags produce two ZIPs on the same draft GitHub release. Model weights
and vendor files are verified and cached under `target/owls-local-ai`, not checked
into Git.

---

## UI Structure

The popup is a tabbed interface in a fixed 400px-wide window. That width lives
directly on `body` (see the comment at the top of `styles.css`): Chrome sizes
the popup from `body`'s own rendered box, so a centred-but-narrower `.container`
would just float in the middle of a too-large window.

- **Add Learning** — URL input, optional date override, optional AI summary
  toggle, and the "Add Page Learning" button that captures the active tab
- **HF Token** (Standard only) — store/update the Hugging Face API token (`HF_API_TOKEN`)
- **History** — every stored entry, newest first, with a total count and a
  Clear History button. Not paginated: `get_all_history` returns the lot
- **Help** — FAQ and usage guide
- **Settings** — a cogwheel (U+2699, the text glyph rather than the emoji, so
  it takes the tab's own color) parked at the right edge of the tab bar. Holds
  one switch today: **Show the in-page panel** (`SHOW_PAGE_PANEL`)

The tab bar distributes its width with `flex-grow` rather than letting each tab
size to its own text, because the font stack's resolved width varies far more
than it looks: the same four labels measure ~158px in Avenir (what the popup
gets on macOS) and ~228px in the Helvetica fallback. Sized to content, the
Avenir case leaves nearly a third of the bar empty. Growing them equally keeps
the row evenly spaced either way, since each label is centred in its tab.

The type size and padding still matter at the bottom end: the tabs are
`white-space: nowrap` and so can't shrink below their text, and Chrome sizes
the popup from the document's scroll width — a bar that overflows doesn't clip,
it stretches the whole window past the 400px `body` asks for.

Measuring this in headless Chrome does not work: it resolves the fallback font,
not Avenir, so its numbers are ~45% wide and describe a layout nobody sees.

**Toasts** — a single shared toast (`app.rs`, provided via Dioxus context so
any tab can raise one) replaces one-off inline confirm banners. A toast with
an action (e.g. "Yes, send it" / "Cancel") stays up until the user picks one;
a plain info toast (no action) auto-dismisses after 8 seconds. Used today for the
AI-consent prompt on "Add Page Learning" and the Clear History confirmation.

---

## In-page panel

`extension/panel.js` is a content script matched on `<all_urls>` (excluding the
YourLearning add-learning page, where `content.js` already runs and where
capturing the form itself would be meaningless). It renders a 4px rail against
the right edge of the viewport that expands into a card on hover.

- **Isolation** — the UI lives in a `mode: "closed"` shadow root under an
  `<owls-panel>` host, so the host page's CSS can't reach it and page scripts
  can't reach in. Styles are applied via a constructed `CSSStyleSheet`
  (`adoptedStyleSheets`) rather than a `<style>` element, because a page with a
  strict `style-src` CSP can block markup-parsed styles a content script
  injects. The few properties that decide *where* the host sits are set
  `!important` inline, since a page-wide `* { }` rule could otherwise move it.
- **Hit area** — only the 4px rail opens the card on hover. Once open, the card
  is part of the hover area.
- **Restart/update recovery** — on startup, installation, or a browser or
  extension update, `background.js` injects `panel.js` into already open web
  tabs without reloading them. YourLearning forms and discarded tabs are skipped.
  The script replaces its edition's stale panel and does not duplicate a live one.
- **It reads nothing.** The panel only draws itself and sends a message; the
  DOM capture still happens in the background worker via
  `chrome.scripting.executeScript`, and still only after an explicit click.
- **Consent parity** — both entry points request a document through
  `get_focus_page_target`. For the panel the worker reads the sending document's
  current URL, not the URL Chrome recorded when the script loaded. This handles
  YouTube switching from home to a video without a page reload. The popup uses
  the active tab. Standard asks before sharing text with Hugging Face; Local AI
  runs without a cloud consent prompt. Both send the pinned target with
  `add_focus_page_learning`, which rejects changes after selection.
- **Settings** — the popup and rail share the edition's summary preference
  (`USE_AI_SUMMARY` for Standard, `USE_LOCAL_AI_SUMMARY` for Local AI); unset
  means off. The panel checks the manifest's Local AI-only `offscreen`
  permission to choose the preference. It sends an empty `dateOverride`.
- **On/off** — the popup's Settings tab writes `SHOW_PAGE_PANEL`, and the panel
  hides itself (a `display: none` class on the dock, not a teardown, so it can
  come back) when it reads the literal `"false"`. Anything else, including an
  unset key, means shown — a fresh install gets the rail without the popup
  having been opened. The dock starts out hidden and is revealed once the read
  resolves, since a rail that flashes up on a page where it was switched off is
  worse than one that arrives a few milliseconds late. A
  `chrome.storage.onChanged` listener applies later flips live without
  reloading the tabs.
- **Fullscreen** — `fullscreenchange` (and the `webkit` variant) toggles
  `display: none` on the dock, so the rail disappears while a video is playing
  edge to edge. Chrome hides it for free in the common case, because the
  fullscreen element is promoted to the top layer and paints above everything
  else regardless of z-index — but that only holds while the panel is *outside*
  the fullscreen element. A player that fullscreens the whole document
  (`documentElement.requestFullscreen()`) makes the panel a descendant of the
  fullscreen element, and it then renders on top of the video; verified by
  hit-testing the rail's centre point with and without the handler. Embeds are
  covered too: an iframe going fullscreen sets the *host* document's
  `fullscreenElement`, and the top frame is the only one running this script.

Adding this cost no new install-time permission warnings: the manifest already
declared `host_permissions: ["<all_urls>"]` for the fetch paths, which is the
warning users see.

---

## Style Conventions

- Single stylesheet: [`assets/styles.css`](assets/styles.css) — popup only. The
  in-page panel carries its own styles inside its shadow root and deliberately
  shares nothing with this file, since it renders on other people's pages.
- Font stack: `Inter, Avenir, Helvetica, Arial, sans-serif`
- Light mode: bg `#f6f6f6`, text `#0f0f0f`; Dark mode: bg `#2f2f2f`, text `#f6f6f6` (via `prefers-color-scheme`)
- Accent / interactive colour: `#396cd8` (hover `#2d5bbf`); warning `#d9a02c`; error `#d83939`
- `border-radius: 8px` on inputs and buttons; subtle `box-shadow` on interactive elements
- No external CSS frameworks — all styles are written by hand in `styles.css`

---

## Code Conventions

- Rust edition 2024, one crate, two binary targets
- Each content source lives in its own module under [`src/learning/`](src/learning/)
- Rust `chrome.*` bindings live in [`browser.rs`](src/browser.rs) (tabs,
  scripting, messaging, pending drafts) and [`storage.rs`](src/storage.rs)
  (settings and history).
- Anything the worker should expose to JS needs a `#[wasm_bindgen]` export in
  [`src/bin/background.rs`](src/bin/background.rs) **and** a matching handler in
  [`extension/background.js`](extension/background.js) — the two are edited together
- The popup never runs the pipeline itself; it sends a message and awaits the
  result, so work survives the popup closing mid-flight
- Add new static files to `build-extension.sh` (shared) or
  `scripts/bundle-local-ai.sh` (Local AI only) so they reach `dist/public`.
- `chrome.scripting.executeScript`'s `func` needs a real function reference, and
  the extension CSP forbids `unsafe-eval` — so injected functions are declared
  as `#[wasm_bindgen(inline_js = "…")]` rather than built from a string
- Prefer minimal, targeted changes — do not refactor unrelated code

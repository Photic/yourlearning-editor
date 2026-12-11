#!/usr/bin/env bash
set -euo pipefail

# Builds the Dioxus popup and the background service worker, and assembles
# them with the extension package (manifest.json, background.js, content.js,
# panel.js) into dist/public, ready to be loaded unpacked via
# chrome://extensions.

edition=${1:-}
case "$#:$edition" in
  0:) ;;
  1:--local-ai) set -- --features local-ai ;;
  *) echo 'Usage: ./build-extension.sh [--local-ai]' >&2; exit 2 ;;
esac

release_tag=${OWLS_RELEASE_TAG:-$(git describe --tags --abbrev=0 --match 'v[0-9]*' HEAD 2>/dev/null || true)}
manifest=$(node scripts/build-manifest.mjs "$release_tag" "$edition")

# Start both the output directory and the popup's build directory from empty.
#
# dx names its assets by content hash and never removes the ones a previous
# build left behind, and `dx bundle` copies that whole directory into
# dist/public — so without the second wipe the bundle accumulates every
# stylesheet and wasm blob this project has ever produced (164 files / 133MB
# at the time of writing, against 3 files / 4.7MB for one build's worth). Only
# the hashes the current wasm references are ever loaded; the rest is dead
# weight that still ships in the unpacked extension, and makes it needlessly
# hard to tell which stylesheet is the live one when debugging. Clearing it is
# not even a cost — copying the stale pile took longer than rebuilding.
#
# Wiping dist as well means it only ever holds what this run produced: when a
# step below fails, the result is a visibly missing file rather than the last
# build's copy sitting there looking current.
rm -rf dist target/dx/owls-ui

dx bundle --bin owls-ui --release --locked --debug-symbols false "$@"

# dx's generated index.html preloads the module script with `crossorigin`,
# but the <script type="module"> tag that actually loads it doesn't carry
# that attribute — on a chrome-extension:// page the mismatch makes Chrome
# log a "cross-world extension resource mismatch" warning and re-fetch the
# script instead of reusing the preload. It's just a perf hint, so drop it.
# (Writing to a temp file instead of using `sed -i` keeps this portable
# between BSD sed on macOS and GNU sed on Linux CI runners.)
sed -E 's#<link rel="preload" as="script" href="[^"]*" crossorigin>##' dist/public/index.html > dist/public/index.html.tmp
mv dist/public/index.html.tmp dist/public/index.html

# The background worker isn't a Dioxus "app" (no UI, no asset_dir usage), so
# it's built as a plain wasm binary via `dx build --bin` rather than
# `dx bundle`, which skips the HTML-app packaging we don't need here.
# Old hashed outputs aren't cleaned between runs, so wipe them first —
# otherwise the glob below can pair a stale .js with a fresh .wasm (or vice
# versa) from a previous build.
rm -rf target/dx/background

dx build --bin background --platform web --release --locked --debug-symbols false --inject-loading-scripts false "$@"

BG_ASSETS="target/dx/background/release/web/public/assets"
BG_JS=$(find "$BG_ASSETS" -name 'background-*.js' | head -1)
BG_WASM=$(find "$BG_ASSETS" -name 'background_bg-*.wasm' | head -1)

if [[ -z "$BG_JS" || -z "$BG_WASM" ]]; then
  echo "Could not find built background worker assets under $BG_ASSETS" >&2
  exit 1
fi

# Dioxus starts WASM when the glue loads. Export that promise so the worker
# can wait for the same instance instead of starting a second one.
cp "$BG_WASM" dist/public/background_bg.wasm
stem=$(basename "$BG_WASM" .wasm)
sed -E 's#;([[:alnum:]_$]+\(\{module_or_path:")/\./assets/'"$stem"'\.wasm#;export const ready=\1./background_bg.wasm#' \
  "$BG_JS" > dist/public/background_wasm.js
if ! grep -q 'export const ready=' dist/public/background_wasm.js; then
  echo "Could not locate the Dioxus worker bootstrap. Use dx 0.7.9." >&2
  exit 1
fi

printf '%s\n' "$manifest" > dist/public/manifest.json
cp extension/background.js extension/content.js extension/panel.js dist/public/
cp extension/icon16.png extension/icon32.png extension/icon48.png extension/icon128.png LICENSE dist/public/

if [[ "$edition" == --local-ai ]]; then
  bash scripts/bundle-local-ai.sh
fi

echo ""
echo "✓ Extension assembled at dist/public"
echo "  Load it via chrome://extensions → Developer mode → Load unpacked → dist/public"

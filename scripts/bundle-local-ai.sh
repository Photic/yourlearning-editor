#!/usr/bin/env bash
set -euo pipefail

# Bundled at build time, not downloaded by the extension.
output=dist/public/local-ai
cache=target/owls-local-ai
model=distilbart-cnn-6-6
revision=6b476295a3cf27d5b20e8c8b847a54ab8e5d0df9
model_url="https://huggingface.co/Xenova/$model/resolve/$revision"

fetch_checked() {
  local hash=$1 url=$2 file=$3
  if [[ -f "$file" ]] && printf '%s  %s\n' "$hash" "$file" | shasum -a 256 -c --status; then
    return
  fi
  mkdir -p "$(dirname "$file")"
  curl --fail --location --silent --show-error --retry 2 --max-time 240 "$url" -o "$file.part"
  printf '%s  %s\n' "$hash" "$file.part" | shasum -a 256 -c
  mv "$file.part" "$file"
}

mkdir -p "$output/models/$model/onnx" "$output/vendor"
cp extension/local-ai/{offscreen.html,offscreen.js,inference.js,THIRD-PARTY.md} "$output/"
while read -r hash file; do
  fetch_checked "$hash" "$model_url/$file" "$cache/$model/$file"
  cp "$cache/$model/$file" "$output/models/$model/$file"
done <<'MODEL'
fe5a943b9e7c82f50ee96f8946f662b062c863a38d20384b7bdfa2154e8082a8  README.md
2e16f80f1dbbda53094b15f45d6e2953ced17bff4c6f9dc3f8e24ebbe701e09d  config.json
85c3e01442b11210b4a8f07fccadb863288720812e4b073f67ede39fae1feeba  generation_config.json
2f1a555a1ee93656b4e6f67aa75d492a843c225e5ef754bae24c36bd85851cd7  tokenizer.json
c56f73109691e1540cff519360cd1472045cd3d9d42f687d4478fe87f5f10c06  tokenizer_config.json
14d9b2d8fb1b6ebf7133046eaba3ea0dc0539be0523caa14c3e9b22131518a02  onnx/encoder_model_quantized.onnx
7a584dce621f77e39008055b6ef4ae9d3698241758e568edf3e5b0ad5fd6ccb2  onnx/decoder_model_merged_quantized.onnx
MODEL

runtime="$cache/transformers-3.8.1.tgz"
fetch_checked 207714c36765b87accfd9b7b0672c3505805af97140990e0d9f8ac6e3cd5471e \
  'https://registry.npmjs.org/@huggingface/transformers/-/transformers-3.8.1.tgz' "$runtime"
tar -xOf "$runtime" package/dist/transformers.min.js > "$output/vendor/transformers.js"
tar -xOf "$runtime" package/dist/ort-wasm-simd-threaded.jsep.mjs > "$output/vendor/ort-wasm-simd-threaded.jsep.mjs"
tar -xOf "$runtime" package/dist/ort-wasm-simd-threaded.jsep.wasm > "$output/vendor/ort-wasm-simd-threaded.jsep.wasm"
tar -xOf "$runtime" package/LICENSE > "$output/Apache-2.0.txt"

jinja="$cache/jinja-0.5.3.tgz"
fetch_checked faf5561325c1d7662ec482d07692ad072eda3d19f8e4290a71bff684ebf5e1a8 \
  'https://registry.npmjs.org/@huggingface/jinja/-/jinja-0.5.3.tgz' "$jinja"
tar -xOf "$jinja" package/LICENSE > "$output/Jinja-LICENSE.txt"

ort_url='https://raw.githubusercontent.com/microsoft/onnxruntime/89f8206ba4'
fetch_checked 2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c \
  "$ort_url/LICENSE" "$cache/ONNX-Runtime-LICENSE.txt"
fetch_checked e9e90971a8e75a9a8ac0c6412e29c1202d079998389915aa485f46c816c3b4cc \
  "$ort_url/ThirdPartyNotices.txt" "$cache/ONNX-Runtime-NOTICES.txt"
cp "$cache"/ONNX-Runtime-{LICENSE,NOTICES}.txt "$output/"

node --input-type=module <<'JS'
import { readFileSync, writeFileSync } from 'node:fs';
const path = 'dist/public/manifest.json';
const manifest = JSON.parse(readFileSync(path, 'utf8'));
manifest.name = 'OWLS Local AI';
manifest.minimum_chrome_version = '116'; // chrome.runtime.getContexts
manifest.permissions.push('offscreen');
writeFileSync(path, JSON.stringify(manifest, null, 2) + '\n');
JS

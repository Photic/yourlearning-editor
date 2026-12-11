import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("../scripts/build-manifest.mjs", import.meta.url));
const template = JSON.parse(readFileSync(new URL("../extension/manifest.json", import.meta.url), "utf8"));

function manifest(...args) {
  return JSON.parse(execFileSync(process.execPath, [script, ...args], { encoding: "utf8" }));
}

test("both editions use the release tag as the browser-visible version", () => {
  const standard = manifest("v1.2.1");
  assert.deepEqual(standard, { ...template, version: "1.2.1" });
  assert.deepEqual(manifest("v1.2.1", "--local-ai"), {
    ...standard,
    name: "OWLS Local AI",
    minimum_chrome_version: "116",
    permissions: [...standard.permissions, "offscreen"],
  });
});

test("untagged builds keep the template version", () => {
  assert.deepEqual(manifest(), template);
});

test("invalid release tags cannot produce a manifest", () => {
  for (const tag of ["1.2.1", "v01.2.1", "v0.0.0", "v1.2.65536", "v1.2.1-rc.1"]) {
    const result = spawnSync(process.execPath, [script, tag], { encoding: "utf8" });
    assert.equal(result.status, 1, tag);
    assert.match(result.stderr, /Invalid release tag/);
  }
});

if (process.env.OWLS_RELEASE_TAG) {
  test("the packaged manifest matches the release tag", () => {
    const packaged = JSON.parse(readFileSync(new URL("../dist/public/manifest.json", import.meta.url), "utf8"));
    assert.equal(packaged.version, process.env.OWLS_RELEASE_TAG.slice(1));
  });
}

import { readFileSync } from 'node:fs';

const [tag, edition] = process.argv.slice(2);
const manifest = JSON.parse(readFileSync(new URL('../extension/manifest.json', import.meta.url), 'utf8'));

if (tag) {
  const version = tag.slice(1);
  if (!/^v(0|[1-9]\d{0,4})(\.(0|[1-9]\d{0,4})){2}$/.test(tag) || version === '0.0.0'
    || version.split('.').some(part => Number(part) > 65535)) {
    console.error(`Invalid release tag ${JSON.stringify(tag)}. Use vMAJOR.MINOR.PATCH with numbers from 0 to 65535 (not all zero).`);
    process.exit(1);
  }
  manifest.version = version;
}

if (edition === '--local-ai') {
  manifest.name = 'OWLS Local AI';
  manifest.minimum_chrome_version = '116'; // chrome.runtime.getContexts
  manifest.permissions.push('offscreen');
}

console.log(JSON.stringify(manifest, null, 2));

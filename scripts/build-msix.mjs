// Builds the Microsoft Store package: target/msix/Burnrate_<version>_x64.msix.
//
//   node scripts/build-msix.mjs            build the Store build of the app, then package it
//   node scripts/build-msix.mjs --no-build package what the last run built
//
// The package's identity comes from msix/identity.json (copied from Partner Center).
// Left empty, it builds a test package with a made-up identity, for installing
// locally (see docs/microsoft-store.md); the Store would refuse that one.
// The package is not signed: the Store signs what it accepts.
// Needs the Windows SDK (makeappx.exe), which GitHub's Windows runners have.

import { execFileSync, execSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const out = join(root, 'target', 'msix');
const layout = join(out, 'layout');

const pkg = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
// The Store wants four parts, the last one 0.
const version = `${pkg.version.replace(/-.*/, '')}.0`;
if (!/^\d+\.\d+\.\d+\.0$/.test(version)) throw new Error(`Can't make an MSIX version from ${pkg.version}`);

const identity = JSON.parse(readFileSync(join(root, 'msix', 'identity.json'), 'utf8'));
const test = !identity.identityName || !identity.publisher;
const values = {
  IDENTITY_NAME: identity.identityName || 'Burnrate.Test',
  PUBLISHER: identity.publisher || 'CN=Burnrate Test',
  PUBLISHER_DISPLAY_NAME: identity.publisherDisplayName || 'Burnrate (test build)',
  VERSION: version,
};
const xml = (s) => s.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

if (!process.argv.includes('--no-build')) {
  // Without the default "installer" feature: no self-updater, no Run-key autostart.
  // tauri.store.conf.json also drops the updater's settings from the app.
  execSync('npx tauri build --no-bundle --config src-tauri/tauri.store.conf.json --features store -- --no-default-features', {
    stdio: 'inherit',
    cwd: root,
  });
}

const release = join(root, 'src-tauri', 'target', 'release');
const relay = join(root, 'statusline', 'target', 'release', 'burnrate-statusline.exe');
for (const f of [join(release, 'burnrate.exe'), relay]) {
  if (!existsSync(f)) throw new Error(`Missing ${f}: run without --no-build`);
}

rmSync(out, { recursive: true, force: true });
mkdirSync(join(layout, 'Assets'), { recursive: true });
copyFileSync(join(release, 'burnrate.exe'), join(layout, 'Burnrate.exe'));
copyFileSync(relay, join(layout, 'burnrate-statusline.exe'));
for (const icon of ['StoreLogo', 'Square44x44Logo', 'Square71x71Logo', 'Square150x150Logo']) {
  copyFileSync(join(root, 'src-tauri', 'icons', `${icon}.png`), join(layout, 'Assets', `${icon}.png`));
}
copyFileSync(join(root, 'LICENSE'), join(layout, 'LICENSE.txt'));

let manifest = readFileSync(join(root, 'msix', 'AppxManifest.xml'), 'utf8');
for (const [k, v] of Object.entries(values)) manifest = manifest.replaceAll(`{{${k}}}`, xml(v));
const left = manifest.match(/\{\{\w+\}\}/);
if (left) throw new Error(`AppxManifest.xml: no value for ${left[0]}`);
writeFileSync(join(layout, 'AppxManifest.xml'), manifest);

const msix = join(out, `Burnrate_${version}_x64${test ? '_test' : ''}.msix`);
execFileSync(findMakeAppx(), ['pack', '/o', '/h', 'SHA256', '/d', layout, '/p', msix], { stdio: 'inherit' });
console.log(`\nmsix -> ${msix}`);
if (test) console.log('Test identity (msix/identity.json is empty): for local installs only, not for the Store.');

function findMakeAppx() {
  const bin = join(process.env['ProgramFiles(x86)'] || 'C:\\Program Files (x86)', 'Windows Kits', '10', 'bin');
  const sdks = existsSync(bin) ? readdirSync(bin).filter((d) => /^10\./.test(d)).sort(byVersion).reverse() : [];
  for (const sdk of sdks) {
    const exe = join(bin, sdk, 'x64', 'makeappx.exe');
    if (existsSync(exe)) return exe;
  }
  throw new Error('makeappx.exe not found: install the Windows SDK');
}

function byVersion(a, b) {
  const pa = a.split('.').map(Number), pb = b.split('.').map(Number);
  for (let i = 0; i < 4; i++) if ((pa[i] || 0) !== (pb[i] || 0)) return (pa[i] || 0) - (pb[i] || 0);
  return 0;
}

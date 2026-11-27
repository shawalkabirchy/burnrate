// Builds the statusline relay and puts it where Tauri bundles it from
// (src-tauri/binaries/burnrate-statusline-<target-triple>.exe).
// Runs before `tauri dev`, `tauri build` and `npm test`.

import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const manifest = join(root, 'statusline', 'Cargo.toml');

execFileSync('cargo', ['build', '--release', '--manifest-path', manifest], { stdio: 'inherit' });

const triple = /host: (\S+)/.exec(execFileSync('rustc', ['-vV']).toString())[1];
const ext = process.platform === 'win32' ? '.exe' : '';
const outDir = join(root, 'src-tauri', 'binaries');
mkdirSync(outDir, { recursive: true });
copyFileSync(
  join(root, 'statusline', 'target', 'release', `burnrate-statusline${ext}`),
  join(outDir, `burnrate-statusline-${triple}${ext}`),
);
console.log(`relay -> src-tauri/binaries/burnrate-statusline-${triple}${ext}`);

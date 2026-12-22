// Render every mockup screen at 1280x800 and 900x700 with headless Chrome/Edge.
// Usage: node scripts/shoot.mjs [screenId ...]   (run from qa/uiux-v3)
import { readdirSync, existsSync, mkdirSync, statSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const root = path.resolve(import.meta.dirname, '..');
const mockDir = path.join(root, 'mockups');
const outDir = path.join(root, 'screenshots');
mkdirSync(outDir, { recursive: true });

const candidates = [
  'C:/Program Files/Google/Chrome/Application/chrome.exe',
  'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
  'C:/Program Files/Microsoft/Edge/Application/msedge.exe',
];
const chrome = process.env.CHROME_PATH || candidates.find((p) => existsSync(p));
if (!chrome) { console.error('No Chrome/Edge found'); process.exit(1); }

const filter = new Set(process.argv.slice(2));
const files = readdirSync(mockDir)
  .filter((f) => /^\d\d-.*\.html$/.test(f))
  .filter((f) => !filter.size || filter.has(f.replace(/\.html$/, '')))
  .sort();

const sizes = [[1280, 800], [900, 700]];
let ok = 0, fail = 0;
for (const f of files) {
  const id = f.replace(/\.html$/, '');
  for (const [w, h] of sizes) {
    const out = path.join(outDir, `${id}_${w}x${h}.png`);
    const url = pathToFileURL(path.join(mockDir, f)).href;
    const r = spawnSync(chrome, [
      '--headless=new', '--disable-gpu', '--hide-scrollbars',
      '--force-device-scale-factor=1', '--no-first-run', '--no-default-browser-check',
      `--window-size=${w},${h}`, `--screenshot=${out}`, url,
    ], { encoding: 'utf8', timeout: 60000 });
    if (r.status === 0 && existsSync(out) && statSync(out).size > 5000) {
      ok++;
      console.log(`ok  ${id}_${w}x${h}.png  (${Math.round(statSync(out).size / 1024)} KB)`);
    } else {
      fail++;
      console.error(`FAIL ${id}_${w}x${h}:`, (r.stderr || r.stdout || '').slice(-300));
    }
  }
}
console.log(`\n${ok} screenshots, ${fail} failed -> ${outDir}`);
process.exit(fail ? 1 : 0);

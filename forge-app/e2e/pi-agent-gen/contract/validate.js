// Local validate tool for the Pi round-generation experiment.
// Usage: node validate.js <doc.json> [--save <out.json>]
// Runs the product ArtboardDoc normalizer/validator/render-check/leak-report.
'use strict';
const fs = require('fs');
const path = require('path');
const { spawnSync } = require('child_process');
const args = process.argv.slice(2);
const doc = args[0];
if (!doc) { console.error('usage: node validate.js <doc.json> [--save <out.json>]'); process.exit(2); }
const bin = process.env.FORGE_PI_VALIDATE_BIN || path.join(__dirname, 'pi_validate.exe');
const input = path.join(__dirname, 'input.json');
const r = spawnSync(bin, [doc, '--input', input, ...args.slice(1)], { encoding: 'utf8', timeout: 20000 });
if (r.error) { console.log(JSON.stringify({ ok: false, error: String(r.error.message || r.error) })); process.exit(1); }
const out = (r.stdout || '').trim();
console.log(out || JSON.stringify({ ok: false, error: (r.stderr || 'validator produced no output').slice(0, 500) }));
process.exit(r.status === 0 && out.includes('"ok":true') ? 0 : 1);

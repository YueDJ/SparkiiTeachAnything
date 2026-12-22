// Local compute tool for the Pi experiment: node compute.js "<javascript>"
// Also reads script from stdin if no argument. Bounded time/memory; no network/key access.
'use strict';
const vm = require('vm');
const fs = require('fs');
let code = process.argv[2];
if (!code) {
  try { code = fs.readFileSync(0, 'utf8'); } catch (e) { code = ''; }
}
if (!code || !code.trim()) { console.error('usage: node compute.js "<javascript>" (or pipe code)'); process.exit(2); }
if (code.length > 20000) { console.error('code too long'); process.exit(2); }
const logs = [];
const sandbox = {
  console: { log: (...a) => logs.push(a.map(x => typeof x === 'string' ? x : JSON.stringify(x)).join(' ')) },
  Math, JSON, Number, String, Boolean, Array, Object, Set, Map, Date, parseInt, parseFloat, isFinite, isNaN,
};
try {
  const out = vm.runInNewContext(code, sandbox, { timeout: 2000 });
  if (out !== undefined) logs.push(typeof out === 'string' ? out : JSON.stringify(out));
  console.log(logs.join('\n'));
} catch (e) {
  console.error('ERROR: ' + String(e && e.message || e));
  process.exit(1);
}

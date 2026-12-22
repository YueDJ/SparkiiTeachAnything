// Local submission self-check for the agent-page prototype.
// Usage: node validate_submission.js manifest.json page.html
'use strict';
const fs = require('fs');
const path = require('path');
const { validateSubmission } = require('./validate-page');
const mPath = process.argv[2] || 'manifest.json';
const pPath = process.argv[3] || 'page.html';
let manifest = null, html = '';
const issues = [], warnings = [];
try { manifest = JSON.parse(fs.readFileSync(mPath, 'utf8')); }
catch (e) { issues.push('manifest.json parse error: ' + e.message); }
try { html = fs.readFileSync(pPath, 'utf8'); }
catch (e) { issues.push('page.html read error: ' + e.message); }
if (manifest && html) {
  const r = validateSubmission(manifest, html);
  issues.push(...r.issues);
  warnings.push(...r.warnings);
  console.log(JSON.stringify({ ok: r.ok, issue_count: r.issues.length, issues: r.issues, warning_count: r.warnings.length, warnings: r.warnings, stats: r.page && r.page.stats }, null, 2));
  process.exit(r.ok ? 0 : 1);
} else {
  console.log(JSON.stringify({ ok: false, issue_count: issues.length, issues, warnings }, null, 2));
  process.exit(1);
}

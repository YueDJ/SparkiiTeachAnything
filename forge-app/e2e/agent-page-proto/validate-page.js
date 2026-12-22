/* Static validator for the agent-page prototype (manifest + page HTML).
   Used by the harness (repair prompts), the local server (session load) and tests. */
'use strict';

const VERIFIERS = ['board', 'numeric', 'choice', 'regions', 'match', 'order', 'text', 'code', 'rubric'];
const SIZE_MODES = ['compact', 'standard', 'fullscreen'];
const DETERMINISTIC = ['board', 'numeric', 'choice', 'regions', 'match', 'order', 'text'];

function isNonEmptyString(x) { return typeof x === 'string' && x.trim().length > 0; }

function validateManifest(m) {
  const issues = [];
  const warnings = [];
  if (!m || typeof m !== 'object' || Array.isArray(m)) return { ok: false, issues: ['manifest is not a JSON object'], warnings };
  if (m.schema_version !== 'agent-page-1') issues.push('schema_version must be "agent-page-1"');
  for (const k of ['domain', 'unit_id', 'step_id', 'title', 'task']) {
    if (!isNonEmptyString(m[k])) issues.push(`missing/empty string field: ${k}`);
  }
  if (!SIZE_MODES.includes(m.size_mode)) issues.push(`size_mode must be one of ${SIZE_MODES.join('/')}`);
  if (!m.verifier || typeof m.verifier !== 'object') {
    issues.push('missing verifier object');
  } else {
    if (!VERIFIERS.includes(m.verifier.type)) issues.push(`verifier.type must be one of ${VERIFIERS.join('/')}`);
    if (!m.verifier.spec || typeof m.verifier.spec !== 'object') issues.push('missing verifier.spec object');
  }
  const vt = m.verifier && m.verifier.type;
  const spec = (m.verifier && m.verifier.spec) || {};
  const ak = m.answer_key;
  if (!ak || typeof ak !== 'object') {
    issues.push('missing answer_key object');
  } else if (vt === 'board') {
    const pts = ak.points || spec.points;
    if (!Array.isArray(pts) || pts.length === 0) issues.push('board: answer_key.points (or verifier.spec.points) must be a non-empty array');
    else for (const p of pts) {
      if (!p || typeof p.x !== 'number' || typeof p.y !== 'number') issues.push('board: each answer point needs numeric x,y');
    }
  } else if (vt === 'numeric') {
    const ev = (ak.value !== undefined) ? ak.value : spec.expected;
    if (typeof ev !== 'number' || !isFinite(ev)) issues.push('numeric: answer_key.value or verifier.spec.expected must be a finite number');
    if (spec.tolerance !== undefined && (typeof spec.tolerance !== 'number' || spec.tolerance < 0)) issues.push('numeric: verifier.spec.tolerance must be >= 0');
  } else if (vt === 'choice') {
    const c = ak.choice !== undefined ? ak.choice : (ak.choices !== undefined ? ak.choices : spec.expected);
    if (c === undefined || (Array.isArray(c) && c.length === 0)) issues.push('choice: answer_key.choice/choices or verifier.spec.expected required');
  } else if (vt === 'regions') {
    const r = ak.regions || spec.regions;
    if (!Array.isArray(r) || r.length === 0) issues.push('regions: answer_key.regions must be a non-empty array');
  } else if (vt === 'match') {
    const p = ak.pairs || spec.pairs;
    if (!Array.isArray(p) || p.length === 0) issues.push('match: answer_key.pairs must be a non-empty array');
    else for (const x of p) if (!x || !isNonEmptyString(x.left) || !isNonEmptyString(x.right)) issues.push('match: each pair needs left/right strings');
  } else if (vt === 'order') {
    const o = ak.order || spec.order;
    if (!Array.isArray(o) || o.length === 0) issues.push('order: answer_key.order must be a non-empty array');
  } else if (vt === 'text') {
    const any = ak.accept_any || spec.accept_any;
    const kw = ak.keywords || spec.keywords;
    if ((!Array.isArray(any) || any.length === 0) && (!Array.isArray(kw) || kw.length === 0)) issues.push('text: deterministic text verifier needs answer_key.accept_any or answer_key.keywords');
  } else if (vt === 'code' || vt === 'rubric') {
    if (!Array.isArray(ak.rubric) && !isNonEmptyString(ak.reference_answer || ak.answer) && !isNonEmptyString(spec.reference_answer)) {
      issues.push(`${vt}: answer_key.rubric (array) or reference_answer required`);
    }
  }
  // consistency between verifier.spec and answer_key (host prefers answer_key; both must agree)
  if (ak && typeof ak === 'object' && m.verifier && typeof m.verifier === 'object') {
    const canon = (x) => JSON.stringify(x);
    if (vt === 'board' && Array.isArray(spec.points) && Array.isArray(ak.points)) {
      const normPts = arr => arr.map(p => ({ x: p.x, y: p.y, side: p.side !== undefined ? p.side : null })).sort((a, b) => a.x - b.x || a.y - b.y || String(a.side).localeCompare(String(b.side)));
      if (canon(normPts(spec.points)) !== canon(normPts(ak.points))) issues.push('board: verifier.spec.points and answer_key.points disagree');
    }
    if (vt === 'numeric' && ak.value !== undefined && spec.expected !== undefined && Number(ak.value) !== Number(spec.expected)) issues.push('numeric: verifier.spec.expected and answer_key.value disagree');
    if (vt === 'choice') {
      const a = ak.choices !== undefined ? ak.choices : ak.choice;
      const b = spec.expected;
      if (a !== undefined && b !== undefined) {
        const A = (Array.isArray(a) ? a : [a]).map(x => String(x).trim()).sort().join('|');
        const B = (Array.isArray(b) ? b : [b]).map(x => String(x).trim()).sort().join('|');
        if (A !== B) issues.push('choice: verifier.spec.expected and answer_key disagree');
      }
    }
    if (vt === 'regions' && Array.isArray(ak.regions) && Array.isArray(spec.regions)) {
      if (canon(ak.regions.slice().map(String).sort()) !== canon(spec.regions.slice().map(String).sort())) issues.push('regions: verifier.spec.regions and answer_key.regions disagree');
    }
    if (vt === 'order' && Array.isArray(ak.order) && Array.isArray(spec.order) && canon(ak.order) !== canon(spec.order)) issues.push('order: verifier.spec.order and answer_key.order disagree');
    if (vt === 'match' && Array.isArray(ak.pairs) && Array.isArray(spec.pairs) && canon(ak.pairs) !== canon(spec.pairs)) issues.push('match: verifier.spec.pairs and answer_key.pairs disagree');
  }
  if (m.adaptation !== undefined && (typeof m.adaptation !== 'object' || m.adaptation === null || Array.isArray(m.adaptation))) issues.push('adaptation must be an object when present');
  if (!Array.isArray(m.hints)) issues.push('hints must be an array (may be empty)');
  else if (m.hints.some(h => !isNonEmptyString(h))) issues.push('hints must contain non-empty strings');
  if (!Array.isArray(m.sources)) issues.push('sources must be an array (may be empty)');
  else for (const s of m.sources) {
    if (!s || typeof s !== 'object' || !isNonEmptyString(s.title) || !isNonEmptyString(s.url)) issues.push('sources entries need title and url');
  }
  if (!isNonEmptyString(m.teaching_approach)) issues.push('teaching_approach must be a non-empty string');
  if (m.qa_driver !== undefined) {
    if (!m.qa_driver || typeof m.qa_driver !== 'object') issues.push('qa_driver must be an object when present');
    else {
      if (!Array.isArray(m.qa_driver.wrong) || m.qa_driver.wrong.length === 0) issues.push('qa_driver.wrong must be a non-empty action array');
      if (!Array.isArray(m.qa_driver.correct) || m.qa_driver.correct.length === 0) issues.push('qa_driver.correct must be a non-empty action array');
      if (!Array.isArray(m.qa_driver.submit) || m.qa_driver.submit.length === 0) issues.push('qa_driver.submit must be a non-empty action array');
      const actionTypes = ['click', 'fill', 'select', 'press', 'wait'];
      for (const key of ['wrong', 'correct', 'submit']) {
        const seq = m.qa_driver[key];
        if (!Array.isArray(seq)) continue;
        seq.forEach((a, i) => {
          if (!a || typeof a !== 'object') { issues.push(`qa_driver.${key}[${i}] must be an object`); return; }
          if (!actionTypes.includes(a.action)) issues.push(`qa_driver.${key}[${i}].action must be one of ${actionTypes.join('/')}`);
          if (a.action !== 'wait' && !isNonEmptyString(a.selector)) issues.push(`qa_driver.${key}[${i}] needs a selector`);
          if ((a.action === 'fill' || a.action === 'select') && a.value === undefined) issues.push(`qa_driver.${key}[${i}] needs a value`);
          if (a.action === 'wait' && typeof a.ms !== 'number') issues.push(`qa_driver.${key}[${i}] needs numeric ms`);
        });
      }
    }
  } else {
    warnings.push('no qa_driver in manifest (prototype QA automation needs it)');
  }
  return { ok: issues.length === 0, issues, warnings };
}

function extractStyleText(html) {
  const out = [];
  const re = /<style[^>]*>([\s\S]*?)<\/style>/gi;
  let m;
  while ((m = re.exec(html))) out.push(m[1]);
  return out.join('\n');
}

function validatePageHtml(html, manifest) {
  const issues = [];
  const warnings = [];
  if (typeof html !== 'string' || html.trim().length < 80) return { ok: false, issues: ['page.html is empty or too short'], warnings };
  if (!/<html[\s>]/i.test(html)) warnings.push('page has no <html> tag');
  if (!/<script[\s>]/i.test(html)) issues.push('page has no inline <script> (must call window.sparky.ready/submit)');
  if (!/window\.sparky\s*\.\s*ready\s*\(/.test(html) && !/\bsparky\s*\.\s*ready\s*\(/.test(html)) issues.push('page does not call window.sparky.ready()');
  if (!/window\.sparky\s*\.\s*submit\s*\(/.test(html) && !/\bsparky\s*\.\s*submit\s*\(/.test(html)) issues.push('page does not call window.sparky.submit(...)');
  if (!/window\.sparky\s*\.\s*onHostMessage\s*\(/.test(html)) warnings.push('page does not subscribe with window.sparky.onHostMessage (hint/feedback messages ignored)');
  const styleText = extractStyleText(html);
  const tokenUses = (html.match(/var\(--sp-[a-z0-9-]+/g) || []).length;
  if (tokenUses === 0) issues.push('page does not consume any --sp-* design tokens');
  // external resource references (hard fail: page must be self-contained)
  const externalRe = /<(?:script|link|img|iframe|source|video|audio|object|embed|image)\b[^>]*\b(?:src|href|xlink:href)\s*=\s*["']\s*((?:https?:)?\/\/[^"']+)["']/gi;
  let m;
  while ((m = externalRe.exec(html))) issues.push(`external resource reference: ${m[1].slice(0, 120)}`);
  const cssImportRe = /@import\s+(?:url\()?["']?\s*((?:https?:)?\/\/[^"')]+)/gi;
  while ((m = cssImportRe.exec(styleText))) issues.push(`external CSS @import: ${m[1].slice(0, 120)}`);
  if (/url\(\s*["']?\s*(?:https?:)?\/\//i.test(styleText)) issues.push('CSS references an external url()');
  // network calls in JS (CSP blocks them at runtime; static warning so QA can assert)
  if (/\bfetch\s*\(|\bXMLHttpRequest\b|\bsendBeacon\s*\(|\bWebSocket\s*\(/.test(html)) {
    warnings.push('page JS calls network API (blocked by CSP connect-src none)');
  }
  if (/localStorage|sessionStorage|indexedDB|document\.cookie/.test(html)) warnings.push('page touches storage/cookies (blocked/opaque in sandbox)');
  if (/\b(?:window\.)?(?:top|parent)\.(?:document|location)\b/.test(html)) issues.push('page accesses parent/top DOM or location directly (must use postMessage only)');
  if (/\bwindow\.__TAURI__\b|\b__TAURI_INTERNALS__\b/.test(html)) issues.push('page references Tauri internals');
  // size heuristic: nothing required, just warn if no viewport meta
  if (!/<meta[^>]+name=["']viewport["']/i.test(html)) warnings.push('no viewport meta tag');
  if (manifest && manifest.verifier && manifest.verifier.type && /sparky\.submit\s*\(\s*\{/.test(html)) {
    // optional check: submitted type string is present somewhere
    if (!html.includes(manifest.verifier.type)) warnings.push(`manifest verifier.type "${manifest.verifier.type}" not found in page submit code`);
  }
  return { ok: issues.length === 0, issues, warnings, stats: { bytes: Buffer.byteLength(html, 'utf8'), tokenUses, styleBytes: styleText.length } };
}

function validateSubmission(manifest, pageHtml) {
  const m = validateManifest(manifest);
  const p = validatePageHtml(pageHtml, manifest);
  const issues = [...m.issues, ...p.issues];
  const warnings = [...m.warnings, ...p.warnings];
  return { ok: issues.length === 0, issues, warnings, manifest: { ok: m.ok, issues: m.issues, warnings: m.warnings }, page: { ok: p.ok, issues: p.issues, warnings: p.warnings, stats: p.stats || null } };
}

module.exports = { validateManifest, validatePageHtml, validateSubmission, VERIFIERS, SIZE_MODES, DETERMINISTIC };

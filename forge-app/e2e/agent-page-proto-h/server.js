/* Phase H local server: host shell + plan/progress workbench + grader callback + artifacts.
   Reuses the Phase G thin-contract validator, tokens.css, bridge.js and probe.js. */
'use strict';
const fs = require('fs');
const path = require('path');
const http = require('http');
const { URL } = require('url');
const { validateSubmission } = require('../agent-page-proto/validate-page');
const { buildFallbackDoc, CSP_PAGE } = require('../agent-page-proto/server');
const { scrubText } = require('./flash');

const SHELL_DIR = path.join(__dirname, 'host');
const G_SHELL_DIR = path.join(__dirname, '..', 'agent-page-proto', 'shell');
const UI_DIR = path.join(__dirname, 'ui');
const MIME = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8', '.json': 'application/json; charset=utf-8',
  '.png': 'image/png', '.svg': 'image/svg+xml', '.md': 'text/markdown; charset=utf-8',
};

function safeJoin(root, rel) {
  const p = path.resolve(root, String(rel || '').replace(/^[/\\]+/, ''));
  const r = path.resolve(root);
  if (p !== r && !p.startsWith(r + path.sep)) throw new Error('path escapes root');
  return p;
}
function readBody(req, limit = 4 * 1024 * 1024) {
  return new Promise((resolve, reject) => {
    const chunks = []; let size = 0;
    req.on('data', c => { size += c.length; if (size > limit) { reject(new Error('body too large')); req.destroy(); return; } chunks.push(c); });
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    req.on('error', reject);
  });
}

function createServer(root, opts) {
  const ROOT = path.resolve(root);
  fs.mkdirSync(ROOT, { recursive: true });
  const gradeHandler = opts && opts.gradeHandler;
  const key = (() => { try { return require('./flash').loadOwnerKey(); } catch (e) { return ''; } })();
  const server = http.createServer(async (req, res) => {
    const u = new URL(req.url, 'http://127.0.0.1');
    const p = u.pathname;
    const send = (code, type, body) => { res.writeHead(code, { 'Content-Type': type, 'Cache-Control': 'no-store' }); res.end(body); };
    const sendJson = (code, obj) => send(code, MIME['.json'], JSON.stringify(obj));
    try {
      if (req.method === 'GET' && (p === '/' || p === '/index.html')) return send(200, MIME['.html'], fs.readFileSync(path.join(SHELL_DIR, 'host.html')));
      if (req.method === 'GET' && p === '/host.js') return send(200, MIME['.js'], fs.readFileSync(path.join(SHELL_DIR, 'host.js')));
      if (req.method === 'GET' && p === '/host.css') return send(200, MIME['.css'], fs.readFileSync(path.join(SHELL_DIR, 'host.css')));
      if (req.method === 'GET' && p === '/tokens.css') return send(200, MIME['.css'], fs.readFileSync(path.join(G_SHELL_DIR, 'tokens.css')));
      if (req.method === 'GET' && p === '/bridge.js') return send(200, MIME['.js'], fs.readFileSync(path.join(G_SHELL_DIR, 'bridge.js')));
      if (req.method === 'GET' && p === '/probe.js') return send(200, MIME['.js'], fs.readFileSync(path.join(G_SHELL_DIR, 'probe.js')));
      if (req.method === 'GET' && (p === '/workbench.html' || p === '/progress.html')) return send(200, MIME['.html'], fs.readFileSync(path.join(UI_DIR, p.slice(1))));
      if (req.method === 'GET' && p === '/api/session') {
        const caseRel = u.searchParams.get('case') || '';
        const dir = safeJoin(ROOT, caseRel);
        let manifest = null, manifestError = '';
        try { manifest = JSON.parse(fs.readFileSync(path.join(dir, 'manifest.json'), 'utf8')); }
        catch (e) { manifestError = 'manifest.json missing or invalid JSON: ' + String(e.message).slice(0, 200); }
        let pageHtml = '';
        try { pageHtml = fs.readFileSync(path.join(dir, 'page.html'), 'utf8'); }
        catch (e) { manifestError = (manifestError ? manifestError + '; ' : '') + 'page.html missing: ' + String(e.message).slice(0, 120); }
        let validation;
        if (manifestError) validation = { ok: false, issues: [manifestError], warnings: [], manifest: { ok: false, issues: [manifestError], warnings: [] }, page: { ok: false, issues: [], warnings: [], stats: null } };
        else { validation = validateSubmission(manifest, pageHtml); const bridgeAlias = /window\.sparky/.test(pageHtml) && /\.\s*submit\s*\(/.test(pageHtml) && /\.\s*ready\s*\(/.test(pageHtml); if (bridgeAlias) { const issues = validation.issues.filter(x => !/page does not call (?:window\.)?sparky\.(?:ready|submit)/.test(x)); validation = { ...validation, ok: issues.length === 0, issues }; } }
        return sendJson(200, { case: caseRel, manifest, pageHtml, validation, csp: CSP_PAGE, fallbackDoc: buildFallbackDoc(manifest) });
      }
      if (req.method === 'GET' && p === '/api/artifact') {
        const rel = u.searchParams.get('path') || '';
        const file = safeJoin(ROOT, rel);
        if (!fs.existsSync(file)) return sendJson(404, { ok: false, error: 'artifact not found' });
        const ext = path.extname(file).toLowerCase();
        if (ext === '.json') {
          try { return sendJson(200, JSON.parse(fs.readFileSync(file, 'utf8'))); }
          catch (e) { return sendJson(200, { ok: false, error: 'invalid json' }); }
        }
        return send(200, MIME[ext] || 'text/plain; charset=utf-8', fs.readFileSync(file));
      }
      if (req.method === 'POST' && p === '/api/grade') {
        const body = JSON.parse((await readBody(req)) || '{}');
        const caseRel = String(body.case || '');
        const payload = body.payload || {};
        if (!gradeHandler) return sendJson(500, { ok: false, error: 'no grade handler registered' });
        let out;
        try { out = await gradeHandler({ case: caseRel, payload, attempt_index: body.attempt_index, hints_used: body.hints_used }); }
        catch (e) { console.error('[grade handler error]', e && e.stack || e); return sendJson(200, { ok: false, error: String(e && e.message || e).slice(0, 240) }); }
        out = out || {};
        const attempt_id = out.attempt_id || ('g-' + Date.now() + '-' + Math.random().toString(36).slice(2, 6));
        const record = { at: new Date().toISOString(), attempt_id, case: caseRel, payload, ...out };
        try {
          const dir = safeJoin(ROOT, caseRel);
          fs.mkdirSync(dir, { recursive: true });
          fs.appendFileSync(path.join(dir, 'grader-verdicts.jsonl'), scrubText(JSON.stringify(record), key) + '\n');
        } catch (e) {}
        return sendJson(200, { ok: true, attempt_id, ...out });
      }
      if (req.method === 'POST' && p === '/api/record') {
        const body = JSON.parse((await readBody(req)) || '{}');
        const caseRel = String(body.case || '');
        const dir = safeJoin(ROOT, caseRel);
        fs.mkdirSync(dir, { recursive: true });
        const line = scrubText(JSON.stringify(body.attempt || {}), key);
        fs.appendFileSync(path.join(dir, 'attempts.jsonl'), line + '\n');
        return sendJson(200, { ok: true });
      }
      return sendJson(404, { ok: false, error: 'not found' });
    } catch (e) {
      return sendJson(500, { ok: false, error: scrubText(String(e && e.message || e), key).slice(0, 300) });
    }
  });
  return server;
}

function startServer(root, opts, port = 0) {
  return new Promise((resolve, reject) => {
    const server = createServer(root, opts);
    server.on('error', reject);
    server.listen(port, '127.0.0.1', () => {
      const addr = server.address();
      resolve({ server, port: addr.port, url: `http://127.0.0.1:${addr.port}`, close: () => new Promise(r => server.close(() => r())) });
    });
  });
}

module.exports = { createServer, startServer };

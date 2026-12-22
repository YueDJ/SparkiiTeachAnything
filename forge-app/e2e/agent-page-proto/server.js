/* Agent-page prototype local host server.
   Serves the shell prototype, session manifests/pages, attempt recording and optional
   server-side flash rubric grading (keeps the API key out of the browser).
   Run in-process from run-proto.js or standalone:
     node server.js --root ../../qa/agent-page-proto --port 8787 */
'use strict';
const fs = require('fs');
const path = require('path');
const http = require('http');
const { URL } = require('url');
const { validateSubmission } = require('./validate-page');
const { loadOwnerKey, scrubText } = require('./pi-stage');

const SHELL_DIR = path.join(__dirname, 'shell');
const MIME = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8', '.json': 'application/json; charset=utf-8',
  '.png': 'image/png', '.svg': 'image/svg+xml', '.md': 'text/markdown; charset=utf-8',
};
const CSP_PAGE = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; connect-src 'none'; media-src data:; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'";

function safeJoin(root, rel) {
  const p = path.resolve(root, String(rel || '').replace(/^[/\\]+/, ''));
  const r = path.resolve(root);
  if (p !== r && !p.startsWith(r + path.sep)) throw new Error('path escapes root');
  return p;
}

function buildFallbackDoc(manifest) {
  const m = (manifest && typeof manifest === 'object') ? manifest : {};
  const hints = Array.isArray(m.hints) ? m.hints : [];
  return {
    schema_version: 'artboard-1',
    task: typeof m.task === 'string' && m.task ? m.task : '请阅读题目并作答',
    design: { title: (m.title || m.step_id || '简单题降级页'), source: 'agent-page fallback' },
    content: [
      { type: 'markdown', text: (m.teaching_approach ? '学习提示：' + String(m.teaching_approach).slice(0, 160) : '该步骤的交互页面未能通过检查，已降级为简单题页面。') },
      ...(hints.length ? [{ type: 'callout', tone: 'tip', title: '提示', text: hints.join('；').slice(0, 240) }] : []),
    ],
    interaction: { type: 'text', placeholder: '在此作答' },
    answer_key: (m.answer_key && typeof m.answer_key === 'object') ? m.answer_key : { rubric: [] },
    verifier: 'rubric-v1',
    difficulty: 'easy',
    degraded: true,
  };
}

function readBody(req, limit = 2 * 1024 * 1024) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let size = 0;
    req.on('data', c => {
      size += c.length;
      if (size > limit) { reject(new Error('body too large')); req.destroy(); return; }
      chunks.push(c);
    });
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    req.on('error', reject);
  });
}

async function gradeWithFlash(manifest, payload) {
  const { key } = loadOwnerKey();
  const ak = manifest && manifest.answer_key ? manifest.answer_key : {};
  const rubric = (manifest && Array.isArray(manifest.rubric) && manifest.rubric.length) ? manifest.rubric : (ak.rubric || []);
  const prompt = [
    '你是严格但友好的学习产品评分器。根据题目、答案键/评分标准和学生提交的 payload 判定是否正确。',
    '只依据给定信息；如果学生答案意思正确等价即可通过。只输出一个 JSON 对象，不要 markdown：',
    '{"pass":true,"score":1,"error_attribution":"none","feedback":"中文一句话反馈（<=80字）"}',
    'error_attribution 枚举：none, empty, wrong_value, wrong_answer, incomplete, rubric_incorrect, wrong_type。',
    '题目：' + String(manifest.task || ''),
    '答案键/评分标准：' + JSON.stringify({ answer_key: ak, rubric }),
    '学生提交：' + JSON.stringify(payload),
  ].join('\n');
  const r = await fetch('https://api.deepseek.com/chat/completions', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + key },
    body: JSON.stringify({
      model: 'deepseek-flash', temperature: 0, stream: false,
      thinking: { type: 'disabled' },
      messages: [{ role: 'user', content: prompt }],
    }),
  });
  const text = await r.text();
  let j = null;
  try { j = JSON.parse(text); } catch (e) {}
  if (!r.ok) throw new Error('grade HTTP ' + r.status + ' ' + scrubText(text, key).slice(0, 160));
  const content = (j && j.choices && j.choices[0] && j.choices[0].message && j.choices[0].message.content) || '';
  const a = content.indexOf('{'), b = content.lastIndexOf('}');
  let obj = null;
  try { obj = a >= 0 && b > a ? JSON.parse(content.slice(a, b + 1)) : null; } catch (e) {}
  if (!obj) obj = { pass: false, score: 0, error_attribution: 'rubric_incorrect', feedback: '评分器未返回有效结果' };
  return { ok: true, pass: !!obj.pass, score: Number(obj.score) || 0, error_attribution: obj.error_attribution || (obj.pass ? 'none' : 'rubric_incorrect'), feedback: String(obj.feedback || '').slice(0, 160), usage: j && j.usage ? j.usage : null, model: 'deepseek-flash' };
}

function createProtoServer(root) {
  const ROOT = path.resolve(root);
  fs.mkdirSync(ROOT, { recursive: true });
  const server = http.createServer(async (req, res) => {
    const u = new URL(req.url, 'http://127.0.0.1');
    const p = u.pathname;
    const sendJson = (code, obj) => {
      const s = JSON.stringify(obj);
      res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store' });
      res.end(s);
    };
    try {
      if (req.method === 'GET' && p === '/') {
        const html = fs.readFileSync(path.join(SHELL_DIR, 'host.html'), 'utf8');
        res.writeHead(200, { 'Content-Type': MIME['.html'], 'Cache-Control': 'no-store' });
        res.end(html); return;
      }
      if (req.method === 'GET' && p === '/tokens.css') {
        res.writeHead(200, { 'Content-Type': MIME['.css'], 'Cache-Control': 'no-store' });
        res.end(fs.readFileSync(path.join(SHELL_DIR, 'tokens.css'), 'utf8')); return;
      }
      if (req.method === 'GET' && p === '/host.css') {
        res.writeHead(200, { 'Content-Type': MIME['.css'], 'Cache-Control': 'no-store' });
        res.end(fs.readFileSync(path.join(SHELL_DIR, 'host.css'), 'utf8')); return;
      }
      if (req.method === 'GET' && p === '/host.js') {
        res.writeHead(200, { 'Content-Type': MIME['.js'], 'Cache-Control': 'no-store' });
        res.end(fs.readFileSync(path.join(SHELL_DIR, 'host.js'), 'utf8')); return;
      }
      if (req.method === 'GET' && p === '/bridge.js') {
        res.writeHead(200, { 'Content-Type': MIME['.js'], 'Cache-Control': 'no-store' });
        res.end(fs.readFileSync(path.join(SHELL_DIR, 'bridge.js'), 'utf8')); return;
      }
      if (req.method === 'GET' && p === '/probe.js') {
        res.writeHead(200, { 'Content-Type': MIME['.js'], 'Cache-Control': 'no-store' });
        res.end(fs.readFileSync(path.join(SHELL_DIR, 'probe.js'), 'utf8')); return;
      }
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
        else validation = validateSubmission(manifest, pageHtml);
        const extra = { csp: CSP_PAGE, fallbackDoc: buildFallbackDoc(manifest) };
        sendJson(200, { case: caseRel, manifest, pageHtml, validation, ...extra });
        return;
      }
      if (req.method === 'POST' && p === '/api/record') {
        const body = JSON.parse((await readBody(req)) || '{}');
        const { key } = loadOwnerKey();
        const caseRel = String(body.case || '');
        const dir = safeJoin(ROOT, caseRel);
        fs.mkdirSync(dir, { recursive: true });
        const line = scrubText(JSON.stringify(body.attempt || {}), key);
        fs.appendFileSync(path.join(dir, 'attempts.jsonl'), line + '\n');
        sendJson(200, { ok: true });
        return;
      }
      if (req.method === 'POST' && p === '/api/grade') {
        const body = JSON.parse((await readBody(req)) || '{}');
        const manifest = body.manifest || {};
        const payload = body.payload || {};
        const caseRel = String(body.case || '');
        let out;
        try { out = await gradeWithFlash(manifest, payload); }
        catch (e) { out = { ok: false, pass: false, score: 0, error_attribution: 'wrong_type', feedback: '评分服务不可用：' + String(e.message).slice(0, 80), error: String(e.message).slice(0, 200) }; }
        if (caseRel) {
          try {
            const dir = safeJoin(ROOT, caseRel);
            fs.mkdirSync(dir, { recursive: true });
            const { key } = loadOwnerKey();
            fs.appendFileSync(path.join(dir, 'grade_usage.jsonl'), scrubText(JSON.stringify({ at: new Date().toISOString(), model: out.model || 'deepseek-flash', usage: out.usage || null, pass: out.pass }), key) + '\n');
          } catch (e) {}
        }
        sendJson(200, out);
        return;
      }
      if (req.method === 'GET' && p === '/api/file') {
        const rel = u.searchParams.get('path') || '';
        const file = safeJoin(ROOT, rel);
        const ext = path.extname(file).toLowerCase();
        res.writeHead(200, { 'Content-Type': MIME[ext] || 'application/octet-stream', 'Cache-Control': 'no-store' });
        res.end(fs.readFileSync(file)); return;
      }
      sendJson(404, { ok: false, error: 'not found' });
    } catch (e) {
      sendJson(500, { ok: false, error: String(e && e.message || e).slice(0, 300) });
    }
  });
  return server;
}

function startServer(root, port = 0) {
  return new Promise((resolve, reject) => {
    const server = createProtoServer(root);
    server.on('error', reject);
    server.listen(port, '127.0.0.1', () => {
      const addr = server.address();
      resolve({ server, port: addr.port, url: `http://127.0.0.1:${addr.port}`, close: () => new Promise(r => server.close(() => r())) });
    });
  });
}

module.exports = { createProtoServer, startServer, buildFallbackDoc, CSP_PAGE, gradeWithFlash };

if (require.main === module) {
  const arg = (n, d) => { const i = process.argv.indexOf('--' + n); return i >= 0 ? process.argv[i + 1] : d; };
  startServer(arg('root', path.join(__dirname, '..', '..', 'qa', 'agent-page-proto')), Number(arg('port', 8787))).then(s => {
    console.log('agent-page prototype server: ' + s.url + ' (root=' + path.resolve(arg('root', path.join(__dirname, '..', '..', 'qa', 'agent-page-proto'))) + ')');
  }).catch(e => { console.error(e); process.exit(1); });
}

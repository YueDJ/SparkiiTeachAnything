/* FORGE real-model capture proxy.
   App provider base_url points here; proxy forwards /chat/completions to the real
   upstream (default https://api.deepseek.com) and records prompt + raw response.
   NEVER records Authorization headers or API keys; bodies are scrubbed for sk- tokens.
   Usage: node capture-proxy.js --port 8799 --upstream https://api.deepseek.com --log <file.jsonl>
*/
'use strict';
const http = require('http');
const fs = require('fs');
const path = require('path');

function arg(name, dflt) {
  const i = process.argv.indexOf('--' + name);
  return i >= 0 && process.argv[i + 1] ? process.argv[i + 1] : dflt;
}
const PORT = Number(arg('port', process.env.PROXY_PORT || 8799));
const UPSTREAM = String(arg('upstream', process.env.PROXY_UPSTREAM || 'https://api.deepseek.com')).replace(/\/+$/, '');
const LOG = arg('log', path.join(__dirname, 'capture.jsonl'));

function scrub(s) {
  if (typeof s !== 'string') return s;
  return s
    .replace(/sk-[A-Za-z0-9_-]{12,}/g, 'sk-[REDACTED]')
    .replace(/Bearer\s+[A-Za-z0-9._-]{8,}/gi, 'Bearer [REDACTED]');
}
function scrubDeep(v) {
  if (typeof v === 'string') return scrub(v);
  if (Array.isArray(v)) return v.map(scrubDeep);
  if (v && typeof v === 'object') {
    const o = {};
    for (const k of Object.keys(v)) {
      if (/authorization|api[_-]?key|token/i.test(k) && k !== 'total_tokens' && k !== 'prompt_tokens' && k !== 'completion_tokens') continue;
      o[k] = scrubDeep(v[k]);
    }
    return o;
  }
  return v;
}

let seq = 0;
function record(obj) {
  obj.seq = ++seq;
  obj.ts = new Date().toISOString();
  const line = scrub(JSON.stringify(scrubDeep(obj))) + '\n';
  fs.mkdirSync(path.dirname(LOG), { recursive: true });
  fs.appendFileSync(LOG, line);
}

const server = http.createServer((req, res) => {
  if (req.method === 'POST' && req.url === '/__mark') {
    let body = '';
    req.on('data', c => { body += c; if (body.length > 1e6) req.destroy(); });
    req.on('end', () => {
      let label = '';
      try { label = JSON.parse(body || '{}').label || ''; } catch (e) {}
      record({ kind: 'mark', label });
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: true, seq }));
    });
    return;
  }
  if (req.method !== 'POST') {
    res.writeHead(404, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ error: 'not found' }));
    return;
  }
  let body = '';
  req.on('data', c => { body += c; if (body.length > 4e6) req.destroy(); });
  req.on('end', async () => {
    const started = Date.now();
    let parsedReq = null;
    try { parsedReq = JSON.parse(body || '{}'); } catch (e) {}
    // The real app sets thinking:{type:"disabled"} whenever base_url contains
    // "deepseek". Our tap URL is 127.0.0.1, so reproduce that exact real-app
    // request shape for DeepSeek upstream (otherwise thinking is enabled and
    // latency/token usage diverge from the real app).
    let forwardBody = body;
    if (parsedReq && UPSTREAM.toLowerCase().includes('deepseek') && !parsedReq.thinking) {
      parsedReq.thinking = { type: 'disabled' };
      forwardBody = JSON.stringify(parsedReq);
    }
    const headers = { 'Content-Type': 'application/json' };
    if (req.headers.authorization) headers.Authorization = req.headers.authorization;
    try {
      const upstreamUrl = UPSTREAM + req.url;
      const r = await fetch(upstreamUrl, { method: 'POST', headers, body: forwardBody });
      const text = await r.text();
      let parsed = null;
      try { parsed = JSON.parse(text); } catch (e) {}
      const content = parsed && parsed.choices && parsed.choices[0] && parsed.choices[0].message
        ? parsed.choices[0].message.content : '';
      const message = parsedReq && Array.isArray(parsedReq.messages) ? parsedReq.messages.map(m => m.content).join('\n---\n') : '';
      record({
        kind: 'llm',
        url: req.url,
        status: r.status,
        ms: Date.now() - started,
        model: parsedReq ? parsedReq.model : '',
        request_params: parsedReq ? {
          stream: parsedReq.stream, temperature: parsedReq.temperature,
          max_tokens: parsedReq.max_tokens, thinking: parsedReq.thinking
        } : null,
        prompt: message,
        response_content: content,
        response_json: r.ok ? null : scrub(text).slice(0, 2000),
        usage: parsed && parsed.usage ? parsed.usage : null,
        finish_reason: parsed && parsed.choices && parsed.choices[0] ? parsed.choices[0].finish_reason : null
      });
      res.writeHead(r.status, { 'Content-Type': 'application/json' });
      res.end(text);
    } catch (e) {
      record({
        kind: 'llm', url: req.url, status: 0, ms: Date.now() - started,
        model: parsedReq ? parsedReq.model : '',
        prompt: parsedReq && Array.isArray(parsedReq.messages) ? parsedReq.messages.map(m => m.content).join('\n---\n') : '',
        error: scrub(String(e && e.message || e))
      });
      res.writeHead(502, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'proxy upstream failed: ' + String(e && e.message || e) } }));
    }
  });
});

server.listen(PORT, '127.0.0.1', () => {
  record({ kind: 'proxy_start', port: PORT, upstream: UPSTREAM });
  console.log(`[capture-proxy] listening ${PORT} -> ${UPSTREAM} log=${LOG}`);
});

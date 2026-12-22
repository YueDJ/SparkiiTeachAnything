/* Phase H direct DeepSeek Flash client.
   - Strictly model "deepseek-flash" only (no other model is ever sent).
   - Each call is an independent/fresh message context; no shared transcript between roles.
   - API key is read at runtime from env or local Forge settings, sent only in the
     Authorization header, scrubbed from errors/logs, and never written to artifacts.
   - Retries transient HTTP/network failures with bounded backoff and timeout. */
'use strict';
const fs = require('fs');
const path = require('path');

const MODEL = 'deepseek-flash';
const BASE_URL = process.env.DEEPSEEK_BASE_URL || 'https://api.deepseek.com';
const MAX_BUDGET_TOKENS = Number(process.env.PHASE_H_BUDGET || 1500000);

function loadOwnerKey() {
  if (process.env.DEEPSEEK_API_KEY) return process.env.DEEPSEEK_API_KEY;
  const settingsPath = process.env.FORGE_SETTINGS || path.join(process.env.APPDATA || '', 'com.forge.desktop', 'forge', 'settings.json');
  const s = JSON.parse(fs.readFileSync(settingsPath, 'utf8'));
  const p = (s.providers || []).find(x => x && x.base_url && x.base_url.includes('deepseek')) || (s.providers || [])[0];
  if (!p || !p.api_key) throw new Error('no DeepSeek API key in local settings');
  return String(p.api_key);
}

function scrubText(s, key) {
  if (typeof s !== 'string') return s;
  let out = s.replace(/sk-[A-Za-z0-9_-]{12,}/g, 'sk-[REDACTED]').replace(/Bearer\s+[A-Za-z0-9._-]{8,}/gi, 'Bearer [REDACTED]');
  if (key && key.length >= 8) out = out.split(key).join('[REDACTED]');
  return out;
}

function extractJson(text) {
  const s = String(text || '').trim();
  const candidates = [];
  candidates.push(s);
  const fence = s.match(/```(?:json)?\s*([\s\S]*?)```/i);
  if (fence) candidates.push(fence[1].trim());
  const a = s.indexOf('{'), b = s.lastIndexOf('}');
  if (a >= 0 && b > a) candidates.push(s.slice(a, b + 1));
  for (const c of candidates) {
    try { return JSON.parse(c); } catch (e) {}
  }
  return null;
}

function sleep(ms) { return new Promise(r => setTimeout(r, ms)); }

/* opts: {role, stage, domain, system, user, maxTokens, temperature, json, timeoutMs, attempt} */
async function callFlash(opts, sink) {
  const key = loadOwnerKey();
  const role = opts.role || 'unknown';
  const stage = opts.stage || role;
  const domain = opts.domain || '';
  const maxTokens = opts.maxTokens || 4000;
  const temperature = opts.temperature === undefined ? 0 : opts.temperature;
  const timeoutMs = opts.timeoutMs || 180000;
  const attempts = opts.attempts || 2;
  const messages = [
    { role: 'system', content: String(opts.system || '') },
    { role: 'user', content: String(opts.user || '') },
  ];
  if (!messages[1].content.trim()) throw new Error('callFlash requires user content');
  const started = Date.now();
  let lastErr = null;
  for (let i = 1; i <= attempts; i++) {
    const abort = new AbortController();
    const timer = setTimeout(() => abort.abort(), timeoutMs);
    try {
      const body = {
        model: MODEL,
        messages,
        temperature,
        max_tokens: maxTokens,
        stream: false,
        thinking: { type: 'disabled' },
      };
      if (opts.json) body.response_format = { type: 'json_object' };
      const r = await fetch(BASE_URL.replace(/\/$/, '') + '/chat/completions', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + key },
        body: JSON.stringify(body),
        signal: abort.signal,
      });
      const raw = await r.text();
      clearTimeout(timer);
      if (!r.ok) {
        const msg = scrubText(raw, key).slice(0, 500);
        if ((r.status === 429 || r.status >= 500) && i < attempts) { lastErr = new Error('HTTP ' + r.status); await sleep(900 * i); continue; }
        throw new Error('DeepSeek HTTP ' + r.status + ': ' + msg);
      }
      let j;
      try { j = JSON.parse(raw); } catch (e) { throw new Error('DeepSeek response was not JSON'); }
      if (j.model && String(j.model) !== MODEL) throw new Error('model policy violation: ' + j.model);
      const choice = (j.choices && j.choices[0]) || {};
      const content = (choice.message && choice.message.content) || '';
      const u = j.usage || {};
      const entry = {
        role, stage, domain,
        model: MODEL,
        wall_ms: Date.now() - started,
        attempt: i,
        finish_reason: choice.finish_reason || '',
        tokens: {
          input: Number(u.prompt_tokens || 0),
          output: Number(u.completion_tokens || 0),
          total: Number(u.total_tokens || (Number(u.prompt_tokens || 0) + Number(u.completion_tokens || 0))),
          cache_hit: Number(u.prompt_cache_hit_tokens || 0),
        },
        at: new Date().toISOString(),
        ok: true,
      };
      if (typeof sink === 'function') sink(entry);
      return { text: content, json: opts.json ? extractJson(content) : null, usage: entry.tokens, wall_ms: entry.wall_ms, finish_reason: entry.finish_reason, raw_usage: u, model: MODEL };
    } catch (e) {
      clearTimeout(timer);
      lastErr = e;
      const msg = scrubText(String(e && e.message || e), key);
      if (i < attempts && /aborted|timeout|ECONN|fetch failed|HTTP 429|HTTP 5/i.test(msg)) { await sleep(900 * i); continue; }
      const entry = {
        role, stage, domain, model: MODEL, wall_ms: Date.now() - started, attempt: i,
        tokens: { input: 0, output: 0, total: 0, cache_hit: 0 }, at: new Date().toISOString(), ok: false, error: msg.slice(0, 300),
      };
      if (typeof sink === 'function') sink(entry);
      throw new Error('flash ' + role + ' failed: ' + msg.slice(0, 300));
    }
  }
  throw lastErr || new Error('flash call failed');
}

module.exports = { callFlash, extractJson, loadOwnerKey, scrubText, MODEL, MAX_BUDGET_TOKENS };

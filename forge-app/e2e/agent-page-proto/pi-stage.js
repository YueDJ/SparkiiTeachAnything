/* Agent-page prototype: generic headless Pi stage runner.
   - Isolated temp workdir + isolated PI_CODING_AGENT_DIR per stage.
   - Model is strictly deepseek/deepseek-flash (no other model allowed).
   - Network is available only when opts.network=true (research stage uses bash + curl).
   - Enforces wall-clock / turn / accumulated-token caps and kills the process tree.
   - The API key is read at runtime from local Forge settings, passed only via env,
     and scrubbed from every artifact; it is never written to disk by this harness. */
'use strict';
const fs = require('fs');
const path = require('path');
const os = require('os');
const { spawn, spawnSync } = require('child_process');

const PI_DIR = process.env.PI_INSTALL_DIR || 'C:/Users/YDJ/AppData/Local/Programs/Pi';
const PI_CLI = path.join(PI_DIR, 'node_modules', '@earendil-works', 'pi-coding-agent', 'dist', 'bundle', 'cli.js');
const MODEL = 'deepseek/deepseek-flash';

function loadOwnerKey() {
  const settingsPath = process.env.FORGE_SETTINGS || path.join(process.env.APPDATA || '', 'com.forge.desktop', 'forge', 'settings.json');
  const s = JSON.parse(fs.readFileSync(settingsPath, 'utf8'));
  const p = (s.providers || []).find(x => x && x.base_url && x.base_url.includes('deepseek')) || (s.providers || [])[0];
  if (!p || !p.api_key) throw new Error('no DeepSeek API key in local settings');
  return { key: String(p.api_key), provider: p };
}

function scrubText(s, key) {
  if (typeof s !== 'string') return s;
  let out = s.replace(/sk-[A-Za-z0-9_-]{12,}/g, 'sk-[REDACTED]').replace(/Bearer\s+[A-Za-z0-9._-]{8,}/gi, 'Bearer [REDACTED]');
  if (key && key.length >= 8) out = out.split(key).join('[REDACTED]');
  return out;
}

function detectBashPath() {
  const candidates = [
    path.join(process.env.ProgramFiles || 'C:/Program Files', 'Git', 'bin', 'bash.exe'),
    'D:/software/Git/bin/bash.exe',
  ];
  for (const c of candidates) {
    try { if (fs.existsSync(c)) return c.replace(/\\/g, '/'); } catch (e) {}
  }
  try {
    const r = spawnSync('where', ['bash'], { encoding: 'utf8' });
    const first = String(r.stdout || '').split(/\r?\n/).map(x => x.trim()).find(Boolean);
    if (first) return first.replace(/\\/g, '/');
  } catch (e) {}
  return '';
}

function killTree(pid) {
  try {
    if (process.platform === 'win32') spawnSync('taskkill', ['/PID', String(pid), '/T', '/F'], { stdio: 'ignore' });
    else process.kill(-pid, 'SIGKILL');
  } catch (e) {}
  try { process.kill(pid, 'SIGKILL'); } catch (e) {}
}

/* Run one Pi stage. opts:
   stage, systemPrompt, prompt, files {name: string|Buffer}, outputs [names],
   outDir, network(bool), maxTokens, maxTurns, timeoutMs, tools, keepWork */
function runPiStage(opts) {
  const stage = opts.stage || 'stage';
  const maxTokens = opts.maxTokens || 40000;
  const maxTurns = opts.maxTurns || 10;
  const timeoutMs = opts.timeoutMs || 180000;
  const outDir = opts.outDir || '';
  const keepWork = !!opts.keepWork;
  const network = !!opts.network;
  const tools = opts.tools || 'read,write,edit,bash';
  const { key } = loadOwnerKey();
  const tag = `${process.pid}-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
  const workDir = path.join(os.tmpdir(), `agent-page-${stage}-${tag}`);
  const agentDir = path.join(os.tmpdir(), `agent-page-agent-${tag}`);
  fs.mkdirSync(workDir, { recursive: true });
  fs.mkdirSync(agentDir, { recursive: true });
  for (const [name, content] of Object.entries(opts.files || {})) {
    const dest = path.join(workDir, name);
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    fs.writeFileSync(dest, content);
  }
  const systemPath = path.join(workDir, 'SYSTEM.md');
  fs.writeFileSync(systemPath, opts.systemPrompt || '');
  fs.writeFileSync(path.join(agentDir, 'settings.json'), JSON.stringify({
    defaultProvider: 'deepseek',
    defaultModel: 'deepseek-flash',
    defaultThinkingLevel: 'off',
    cacheWarming: 'off',
    shellPath: detectBashPath() || undefined,
  }, null, 2));

  const args = [
    PI_CLI,
    '--no-session',
    '--mode', 'json',
    '--model', MODEL,
    '--thinking', 'off',
    '--system-prompt', systemPath,
    '--tools', tools,
    '--no-extensions', '--no-skills', '--no-prompt-templates', '--no-themes',
    '--no-context-files', '--no-mcp',
  ];
  if (!network) args.push('--offline');
  args.push(opts.prompt || '');

  const env = {
    ...process.env,
    DEEPSEEK_API_KEY: key,
    PI_CODING_AGENT_DIR: agentDir,
    NO_COLOR: '1',
  };
  if (!network) env.PI_OFFLINE = '1'; else delete env.PI_OFFLINE;
  delete env.PI_SESSION_ID; delete env.PI_SESSION_FILE; delete env.PI_PROVIDER; delete env.PI_MODEL;

  const started = Date.now();
  const events = [];
  const toolCounts = {};
  const toolCalls = [];
  const compact = [];
  let tokensIn = 0, tokensOut = 0, tokensTotal = 0, turns = 0;
  let stopReason = 'exit', exitCode = null, errorText = '';
  let buf = '';
  const child = spawn(process.execPath, args, { cwd: workDir, env, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
  let finished = false;
  const finish = (reason) => {
    if (finished) return;
    finished = true;
    stopReason = reason;
    if (reason === 'timeout' || reason === 'token_budget' || reason === 'turn_cap') killTree(child.pid);
  };
  const timer = setTimeout(() => finish('timeout'), timeoutMs);
  const onRecord = (line) => {
    if (!line.trim()) return;
    let e;
    try { e = JSON.parse(line); } catch (err) { return; }
    events.push(e);
    if (e.type === 'message_end' && e.message && e.message.role === 'assistant') {
      turns++;
      const u = e.message.usage || {};
      const tin = Number(u.input || 0) + Number(u.cacheRead || 0) + Number(u.cacheWrite || 0);
      const tout = Number(u.output || 0) + Number(u.reasoning || 0);
      tokensIn += tin;
      tokensOut += tout;
      tokensTotal = tokensIn + tokensOut;
      const text = Array.isArray(e.message.content) ? e.message.content.filter(c => c && c.type === 'text').map(c => c.text).join('\n') : '';
      compact.push({ type: 'assistant_message', stop_reason: e.message.stopReason || '', usage: e.message.usage || null, text: scrubText(text, key).slice(0, 500) });
      if (tokensTotal > maxTokens) finish('token_budget');
      else if (turns >= maxTurns) finish('turn_cap');
    }
    if (e.type === 'tool_execution_start' && e.toolName) {
      toolCounts[e.toolName] = (toolCounts[e.toolName] || 0) + 1;
      let argBrief = '';
      try {
        const a = e.args || {};
        if (e.toolName === 'bash') argBrief = String(a.command || '').slice(0, 400);
        else if (['write', 'read', 'edit'].includes(e.toolName)) argBrief = String(a.path || a.filePath || a.file || '').slice(0, 240);
      } catch (err) {}
      const safeArg = scrubText(argBrief, key).slice(0, 500);
      toolCalls.push({ tool: e.toolName, arg: safeArg });
      compact.push({ type: 'tool_start', tool: e.toolName, arg: safeArg });
    }
    if (e.type === 'tool_execution_end') {
      let brief = '';
      try { brief = (e.result && e.result.content && e.result.content[0] && e.result.content[0].text) || ''; } catch (err) {}
      compact.push({ type: 'tool_end', tool: e.toolName, is_error: !!e.isError, duration_ms: e.durationMs || 0, output: scrubText(String(brief), key).slice(0, 600) });
    }
  };
  child.stdout.on('data', d => {
    buf += d.toString('utf8');
    let i;
    while ((i = buf.indexOf('\n')) >= 0) {
      const line = buf.slice(0, i).replace(/\r$/, '');
      buf = buf.slice(i + 1);
      onRecord(line);
    }
  });
  child.stderr.on('data', d => {
    errorText += scrubText(d.toString('utf8'), key);
    if (errorText.length > 8000) errorText = errorText.slice(-8000);
  });

  return new Promise(resolve => {
    child.on('close', (code) => {
      clearTimeout(timer);
      if (buf.trim()) onRecord(buf.trim());
      exitCode = code;
      if (!['timeout', 'token_budget', 'turn_cap'].includes(stopReason)) stopReason = code === 0 ? 'exit' : 'error';
      const wallMs = Date.now() - started;
      let finalText = '';
      for (const e of events) {
        if (e.type === 'message_end' && e.message && e.message.role === 'assistant' && Array.isArray(e.message.content)) {
          const t = e.message.content.filter(c => c && c.type === 'text').map(c => c.text).join('\n');
          if (t) finalText = t;
        }
      }
      const collected = {};
      if (outDir) {
        fs.mkdirSync(outDir, { recursive: true });
        for (const name of (opts.outputs || [])) {
          const src = path.join(workDir, name);
          if (fs.existsSync(src)) {
            const dst = path.join(outDir, name);
            fs.mkdirSync(path.dirname(dst), { recursive: true });
            try { fs.copyFileSync(src, dst); collected[name] = fs.readFileSync(src, 'utf8'); } catch (e) { collected[name] = null; }
          }
        }
        fs.writeFileSync(path.join(outDir, 'events.jsonl'), compact.map(x => JSON.stringify(x)).join('\n') + '\n');
      }
      const result = {
        stage,
        ok: exitCode === 0 && !['timeout', 'error'].includes(stopReason),
        model: MODEL,
        network,
        stop_reason: stopReason,
        exit_code: exitCode,
        wall_ms: wallMs,
        turns,
        tool_counts: toolCounts,
        tool_calls: toolCalls,
        tokens: { input: tokensIn, output: tokensOut, total: tokensTotal },
        states: { input: tokensIn, output: tokensOut, total: tokensTotal, cache_hit: tokensIn > 0 ? 'included_in_input' : 'none' },
        outputs_present: (opts.outputs || []).filter(n => fs.existsSync(path.join(workDir, n))),
        outputs_expected: opts.outputs || [],
        final_text: scrubText(finalText, key).slice(0, 800),
        stderr_tail: scrubText(errorText, key).slice(-1200),
        events_count: events.length,
      };
      if (outDir) fs.writeFileSync(path.join(outDir, 'meta.json'), JSON.stringify(result, null, 2));
      if (!keepWork) {
        try { fs.rmSync(workDir, { recursive: true, force: true }); } catch (e) {}
        try { fs.rmSync(agentDir, { recursive: true, force: true }); } catch (e) {}
      }
      resolve({ ...result, collected, workDir, agentDir });
    });
  });
}

module.exports = { runPiStage, loadOwnerKey, scrubText, PI_CLI, MODEL };

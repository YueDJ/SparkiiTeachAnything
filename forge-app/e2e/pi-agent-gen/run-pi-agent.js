/* Phase F: run the installed Pi coding-agent runtime headlessly for one round.
   Isolated temp agent dir + temp workdir; only deepseek/deepseek-flash is allowed.
   Captures JSONL events, enforces wall-clock / turn / token caps, kills the
   process tree on timeout/budget, and never writes the API key to artifacts. */
'use strict';
const fs = require('fs');
const path = require('path');
const os = require('os');
const { spawn, spawnSync } = require('child_process');

const ROOT = __dirname;
const REPO = path.resolve(ROOT, '..', '..');
const PI_DIR = process.env.PI_INSTALL_DIR || 'C:/Users/YDJ/AppData/Local/Programs/Pi';
const PI_CLI = path.join(PI_DIR, 'node_modules', '@earendil-works', 'pi-coding-agent', 'dist', 'bundle', 'cli.js');
const VALIDATE_BIN = process.env.FORGE_PI_VALIDATE_BIN || path.join(REPO, 'src-tauri', 'target', 'debug', 'pi_validate.exe');
const CONTRACT_DIR = path.join(ROOT, 'contract');
const MODEL = 'deepseek/deepseek-flash';
const SYSTEM_INSTRUCTIONS = [
  'You are the round-generation agent for Sparky Learn Anything.',
  'Work ONLY inside the current working directory; do not explore parent directories or the filesystem. The contract below is complete: do NOT read CONTRACT.md, validate.js or compute.js; the inputs are already in the user message.',
  'Start by writing the ArtboardDoc JSON to draft.json immediately (use write, then edit for fixes). Run `node validate.js draft.json --save draft.json`; fix every reported issue until ok:true, then write/copy it to artboard.json and run `node validate.js artboard.json --save artboard.json` to confirm ok:true.',
  'You may run `node compute.js "<javascript>"` for arithmetic, coordinates, geometry or domain-rule checks. Do not call any LLM/API or network. Do not print the full JSON in chat. Do not keep polishing after ok:true; finish with a short DONE.'
].join('\n');

function loadOwnerKey() {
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

function buildPrompt(input) {
  return [
    `Direction: ${input.direction}`,
    `Goal: ${input.goal}`,
    `Current map item: ${input.item}`,
    '',
    'Generate ONE ArtboardDoc JSON for this round (the current map item, not the whole goal).',
    'The schema and rules are in your system prompt. Begin writing draft.json now; do not read helper files.',
    'Run `node validate.js draft.json --save draft.json`, fix every reported issue, then save the final validated document as artboard.json and run `node validate.js artboard.json --save artboard.json` once to confirm ok:true.',
    'You may run `node compute.js "<javascript>"` to check math/coordinates/geometry/board rules.',
    'Use only these local helper scripts and files; do not print the full JSON in chat. Keep iterations concise. When artboard.json validates ok:true, finish with a brief DONE.',
  ].join('\n');
}

function runPiRound(input, opts = {}) {
  const maxTokens = opts.maxTokens || 32000;
  const maxTurns = opts.maxTurns || 8;
  const timeoutMs = opts.timeoutMs || 150000;
  const outDir = opts.outDir || '';
  const keepWork = !!opts.keepWork;
  const key = opts.apiKey || loadOwnerKey();
  const tag = `${process.pid}-${Date.now()}`;
  const workDir = path.join(os.tmpdir(), `pi-agent-gen-${tag}`);
  const agentDir = path.join(os.tmpdir(), `pi-agent-gen-agent-${tag}`);
  fs.mkdirSync(workDir, { recursive: true });
  fs.mkdirSync(agentDir, { recursive: true });
  for (const f of ['CONTRACT.md', 'validate.js', 'compute.js']) {
    fs.copyFileSync(path.join(CONTRACT_DIR, f), path.join(workDir, f));
  }
  fs.writeFileSync(path.join(workDir, 'input.json'), JSON.stringify(input, null, 2));
  const contractText = fs.readFileSync(path.join(CONTRACT_DIR, 'CONTRACT.md'), 'utf8');
  const systemPath = path.join(workDir, 'SYSTEM.md');
  fs.writeFileSync(systemPath, SYSTEM_INSTRUCTIONS + '\n\n' + contractText);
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
    '--offline',
    '--mode', 'json',
    '--model', MODEL,
    '--thinking', 'off',
    '--system-prompt', systemPath,
    '--tools', 'read,write,edit,bash',
    '--no-extensions', '--no-skills', '--no-prompt-templates', '--no-themes',
    '--no-context-files', '--no-mcp',
    buildPrompt(input),
  ];
  const env = {
    ...process.env,
    DEEPSEEK_API_KEY: key,
    PI_CODING_AGENT_DIR: agentDir,
    PI_OFFLINE: '1',
    FORGE_PI_VALIDATE_BIN: VALIDATE_BIN,
    NO_COLOR: '1',
  };
  delete env.PI_SESSION_ID; delete env.PI_SESSION_FILE; delete env.PI_PROVIDER; delete env.PI_MODEL;
  const started = Date.now();
  const events = [];
  const toolCounts = {};
  const toolCalls = [];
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
  let timer = setTimeout(() => { stopReason = 'timeout'; killTree(child.pid); }, timeoutMs);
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
      if (tokensTotal > maxTokens) finish('token_budget');
      else if (turns >= maxTurns) finish('turn_cap');
    }
    if (e.type === 'tool_execution_start' && e.toolName) {
      toolCounts[e.toolName] = (toolCounts[e.toolName] || 0) + 1;
      let argBrief = '';
      try {
        const a = e.args || {};
        if (e.toolName === 'bash') argBrief = String(a.command || '').slice(0, 300);
        else if (e.toolName === 'write' || e.toolName === 'read' || e.toolName === 'edit') argBrief = String(a.path || a.filePath || a.file || '').slice(0, 200);
      } catch (err) {}
      toolCalls.push({ tool: e.toolName, arg: scrubText(argBrief, key) });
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
    const s = scrubText(d.toString('utf8'), key);
    errorText += s;
    if (errorText.length > 8000) errorText = errorText.slice(-8000);
  });
  const validateFile = (file) => {
    const r = spawnSync(VALIDATE_BIN, [file, '--input', path.join(workDir, 'input.json')], { encoding: 'utf8', timeout: 20000 });
    let obj = null;
    try { obj = JSON.parse((r.stdout || '').trim()); } catch (e) {}
    return { ok: !!(obj && obj.ok), result: obj, raw: scrubText((r.stdout || r.stderr || '').trim(), key).slice(0, 2000) };
  };
  const done = new Promise(resolve => {
    child.on('close', (code) => {
      clearTimeout(timer);
      if (buf.trim()) onRecord(buf.trim());
      exitCode = code;
      if (!['timeout', 'token_budget', 'turn_cap'].includes(stopReason)) stopReason = code === 0 ? 'exit' : 'error';
      const wallMs = Date.now() - started;
      const artPath = path.join(workDir, 'artboard.json');
      const draftPath = path.join(workDir, 'draft.json');
      let hasArtboard = fs.existsSync(artPath);
      const hasDraft = fs.existsSync(draftPath);
      let artboard = null, artboardText = '', draftText = '', artboardSource = '';
      let validation = null;
      if (hasArtboard) {
        const v = validateFile(artPath);
        validation = v.result || { ok: false, raw: v.raw };
      }
      if (hasDraft) draftText = fs.readFileSync(draftPath, 'utf8');
      if ((!hasArtboard || !validation || !validation.ok) && hasDraft) {
        const dv = validateFile(draftPath);
        if (dv.ok) {
          artboardText = draftText;
          try { artboard = JSON.parse(artboardText); } catch (e) {}
          hasArtboard = !!artboard;
          if (hasArtboard) {
            fs.writeFileSync(artPath, artboardText);
            artboardSource = 'draft_fallback';
            validation = dv.result;
          }
        } else if (!validation) {
          validation = dv.result || { ok: false, raw: dv.raw };
        }
      }
      if (hasArtboard && !artboardText) { artboardText = fs.readFileSync(artPath, 'utf8'); try { artboard = JSON.parse(artboardText); } catch (e) {} }
      if (!artboardSource && hasArtboard) artboardSource = 'artboard';
      // Final text of the run (for diagnostics only, redacted).
      let finalText = '';
      for (const e of events) {
        if (e.type === 'message_end' && e.message && e.message.role === 'assistant' && Array.isArray(e.message.content)) {
          const t = e.message.content.filter(c => c && c.type === 'text').map(c => c.text).join('\n');
          if (t) finalText = t;
        }
      }
      const result = {
        ok: hasArtboard && !!artboard,
        model: MODEL,
        stop_reason: stopReason,
        exit_code: exitCode,
        wall_ms: wallMs,
        turns,
        tool_counts: toolCounts,
        tool_calls: toolCalls,
        tokens: { input: tokensIn, output: tokensOut, total: tokensTotal },
        artboard_source: artboardSource,
        validation: validation ? { ok: validation.ok, issue_count: validation.issue_count, issues: validation.issues || [] } : null,
        has_artboard: hasArtboard,
        has_draft: hasDraft,
        artboard_parse_ok: !!artboard,
        final_text: scrubText(finalText, key).slice(0, 600),
        stderr_tail: scrubText(errorText, key).slice(-1200),
        events_count: events.length,
      };
      if (outDir) {
        const runDir = path.join(outDir, 'pi_runs', input.id || 'run');
        fs.mkdirSync(runDir, { recursive: true });
        fs.writeFileSync(path.join(runDir, 'input.json'), JSON.stringify(input, null, 2));
        fs.writeFileSync(path.join(runDir, 'result.json'), JSON.stringify(result, null, 2));
        // Store a compact trace (usage, tool start/end, brief outputs) instead of huge raw transcript.
        const compact = [];
        for (const e of events) {
          if (e.type === 'message_end' && e.message && e.message.role === 'assistant') {
            const text = Array.isArray(e.message.content) ? e.message.content.filter(c => c && c.type === 'text').map(c => c.text).join('\n') : '';
            compact.push({ type: 'assistant_message', stop_reason: e.message.stopReason || '', usage: e.message.usage || null, text: scrubText(text, key).slice(0, 300) });
          } else if (e.type === 'tool_execution_start') {
            let brief = '';
            try {
              const a = e.args || {};
              brief = e.toolName === 'bash' ? String(a.command || '') : String(a.path || a.filePath || a.file || '');
            } catch (err) {}
            compact.push({ type: 'tool_start', tool: e.toolName, arg: scrubText(brief, key).slice(0, 500) });
          } else if (e.type === 'tool_execution_end') {
            let brief = '';
            try { brief = (e.result && e.result.content && e.result.content[0] && e.result.content[0].text) || ''; } catch (err) {}
            compact.push({ type: 'tool_end', tool: e.toolName, is_error: !!e.isError, duration_ms: e.durationMs || 0, output: scrubText(String(brief), key).slice(0, 800) });
          }
        }
        fs.writeFileSync(path.join(runDir, 'events.jsonl'), compact.map(e => JSON.stringify(e)).join('\n') + '\n');
        if (hasArtboard) fs.writeFileSync(path.join(runDir, 'artboard.json'), artboardText);
        if (hasDraft) fs.writeFileSync(path.join(runDir, 'draft.json'), draftText);
      }
      if (!keepWork) {
        try { fs.rmSync(workDir, { recursive: true, force: true }); } catch (e) {}
        try { fs.rmSync(agentDir, { recursive: true, force: true }); } catch (e) {}
      }
      resolve({ ...result, artboard, artboardText, workDir, agentDir });
    });
  });
  return done;
}

module.exports = { runPiRound, loadOwnerKey, scrubText, PI_CLI, VALIDATE_BIN };

if (require.main === module) {
  const inputFile = process.argv[2];
  if (!inputFile) { console.error('usage: node run-pi-agent.js <input.json> [outDir]'); process.exit(2); }
  const input = JSON.parse(fs.readFileSync(inputFile, 'utf8'));
  runPiRound(input, { outDir: process.argv[3] || '' }).then(r => {
    const { artboard, artboardText, ...summary } = r;
    console.log(JSON.stringify(summary, null, 2));
  }).catch(e => { console.error(e); process.exit(1); });
}

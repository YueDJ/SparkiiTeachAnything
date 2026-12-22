# Phase H prototype harness — four-agent mechanism (Conductor / Generator / Expert Reviewer / Grader)

Opt-in validation harness for the owner-approved **four independent agent roles** mechanism on 围棋 and 电子电路. It keeps the Phase G thin contract, style shell (tokens), sandboxed iframe, postMessage bridge, static validator, render probe and safe ArtboardDoc fallback. **No rule engines and no domain-specific checkers**: semantic correctness is gated by an independent Flash Reviewer agent.

All model calls are direct **deepseek-flash** chat-completions with fresh independent contexts (no shared transcript between roles). API key is read at runtime from env/local Forge settings, passed only in the Authorization header, scrubbed from errors/artifacts and never written to files. Product default legacy flow is unchanged; nothing is merged.

## Layout

- `flash.js` — direct DeepSeek flash client: fresh messages per call, token/wall tracking, timeout/transient retry, key scrubbing, strict model check (`deepseek-flash` only).
- `prompts.js` — role-specific system prompts: Conductor (plan / negotiate / next-step / feedback), Generator (page contract + feedback channel + no-lock/qa_driver coherence), Reviewer (independent expert checklist, structured verdict), Grader (coach verdict + feedback/attribution/next-step).
- `host/` — Phase H host shell: `host.html`, `host.css`, `host.js`. Reuses Phase G `shell/tokens.css`, `shell/bridge.js`, `shell/probe.js`.
  - Grader verdicts are sent into the **same page** via `postMessage('feedback')`; the page renders `#page-feedback` and acknowledges with `feedback_rendered`. If the page ignores the message, a fallback card is shown inside the same artboard frame area (no side panel / top feedback banner).
  - Unified in-page learner feedback: `#learner-feedback-input` + `#learner-feedback-send` → `event('learner_feedback')`.
- `ui/workbench.html` — Conductor plan + incremental negotiation diff screens (screenshots).
- `ui/progress.html` — staged progress UI + skeleton + retry/timeout friendly states (never blank).
- `server.js` — local host server + `/api/session` + `/api/grade` (calls the Grader role in-process, keeps key off browser) + `/api/record` + `/api/artifact`; bridge alias tolerant validation.
- `render.js` — Playwright helpers: workbench/progress screenshots, Chromium rendered snapshots for Reviewer, qa_driver preflight (with intercepted `/api/grade`, no Grader tokens/semantic judgment), full learning flow (wrong → in-page Grader feedback → correct → in-page learner feedback), sandbox checks.
- `run-h.js` — end-to-end orchestrator: research/plan → negotiation → step1 (Generator→Reviewer bounded revise)→ learning flow → in-page feedback → local revision→re-review → step2 adaptation → learning flow; also independent Reviewer gate on Phase G known-bad/good pages. Supports `--stage step2` resume using existing step1/revision artifacts.
- `aggregate.js` — reconstructs `metrics.json` + `grader-quality.json` from persisted artifacts + `experiment-ledger.json` (honest all-runs token accounting including failures/iterations), runs key scan.
- Evidence: `../../qa/agent-page-proto-h/` (`go/`, `circuits/`, `reviewer-gate/`, `metrics.json`, `grader-quality.json`, `REPORT.md`, `experiment-ledger.json`, `key-scan.json`).

## Run

```bash
cd forge-app
# full flow for both domains + Reviewer gate (all deepseek-flash; ~475k final artifacts; see ledger)
node e2e/agent-page-proto-h/run-h.js --domain all
# single domain / resume step 2 only
node e2e/agent-page-proto-h/run-h.js --domain go
node e2e/agent-page-proto-h/run-h.js --domain go --stage step2 --skip-gate
# independent Reviewer gate only
node e2e/agent-page-proto-h/run-h.js --gate-only --gate-iteration 3
# rebuild metrics + grader quality + key scan from artifacts
node e2e/agent-page-proto-h/aggregate.js
# inspect a generated case in the Phase H host
node e2e/agent-page-proto-h/server.js  # (if run directly, gradeHandler is absent; use run-h or add one)
```

## Notes / limits

- **Reviewer gate**: in-flow and gate validation use `deepseek-flash` to recompute domain rules from rendered DOM/HTML + visible text + SVG/controls + manifest + step goal. It is prompt-based, not deterministic; see `REPORT.md` for detection results and remaining false-negative risk.
- **Harness preflight is interaction-only**: it verifies qa_driver selectors exist, wrong/correct submissions produce distinct payloads, the page stays editable, and feedback renders in-page. It does NOT judge domain semantics; `/api/grade` is intercepted with a dummy retry verdict during preflight.
- **Progress timeout state**: HTTP timeout/transient retries are real in `flash.js`; the `progress-timeout-retry-ui` screenshot is a UI state verification (no actual timeout occurred in the final run).
- **Budget**: final persisted artifacts total ~475k tokens; all runs including failed attempts/iterations/debug total **1,470,262 tokens (~98% of the ~1.5M cap)** in `experiment-ledger.json` / `metrics.json`. 59-domain matrix was not run.
- **No keys**: `key-scan.json` scans harness/docs/QA files for the actual runtime key and sk- patterns (none found). Runtime key never written.

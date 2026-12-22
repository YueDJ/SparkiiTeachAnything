# Agent Page Thin Contract (agent-page-1)

Phase G prototype contract for **free-form agent-generated interactive teaching pages** in Sparky Learn Anything. The product keeps only four things in the contract; everything about teaching approach, layout and interaction design is left to the generating agent:

1. **Style shell & area rules** (outer container + design tokens + layout/typography floors)
2. **Thin manifest + submission protocol** (metadata, verifier/answer key, `postMessage` bridge) for grading and records
3. **Security sandbox** (opaque-origin iframe, CSP, no network / Tauri / files)
4. **Post-render checks + repair + safe fallback** (heuristics, bounded repair loop, ArtboardDoc simple-page fallback)

The existing **ArtboardDoc** component library remains the fallback / simple-question format; this contract is an opt-in module and does not change the product's default legacy flow.

Implementation: `forge-app/e2e/agent-page-proto/` (shell prototype + Pi stage runner + validator + Playwright probes). Evidence: `forge-app/qa/agent-page-proto/`.

---

## 1. Style shell & design tokens

The host renders the outer app shell (dark glass, coherent with the product's `frontend/common.js` palette) and injects the tokens + base reset into the page document **before** the page's own CSS.

- **Outer container**: `.app` padding **24px** minimum at ≤1000px width, **24px 32px** above; shell centered with `border-radius: 20px`, glass surface/blur, max-width by `size_mode`:
  - `compact`: 720px; `standard`: 1120px; `fullscreen`: 100vw minus outer padding. Use the minimum size that fits the page.
- **Header**: brand row, domain/unit/step/size badges, `title`, `task` (visible question text). Toolbar: hint / theme / reset; hint and feedback overlays live in the host, not in the page.
- **Iframe viewport**: about 1080×450 at 1280×800 and 840×390 at 900×700 (standard mode); the page should keep its main content/controls visible without scrolling at 1280×800, vertical scroll is allowed but horizontal overflow is forbidden.
- **Design tokens** (`:root`, injected; light overrides under `[data-sp-theme="light"]`):

| Category | Tokens |
|---|---|
| Surfaces / lines | `--sp-bg #0B1015`, `--sp-bg-2 #111820`, `--sp-surface`, `--sp-surface-2`, `--sp-glass`, `--sp-line`, `--sp-line-strong`, `--sp-shadow` |
| Text | `--sp-text #E2E9EF`, `--sp-muted #8A98A6` |
| Accents / semantic | `--sp-accent #9CC6D2`, `--sp-accent-soft`, `--sp-warm #E8A15D`, `--sp-pass #8FC7A8`, `--sp-retry #E8A15D`, `--sp-danger #E07A7A` |
| Board semantic | `--sp-board-bg #D8B98C`, `--sp-board-bg-2 #C7A377`, `--sp-board-line #5A4836`, `--sp-board-coord #6B5742`, `--sp-ink #1B2026` |
| Type / shape / space | `--sp-font`, `--sp-mono`, `--sp-radius 20px`, `--sp-radius-sm 11px`, `--sp-space-1..6` (4/8/12/16/24/32), `--sp-page-pad 18px` |

- **Injected page base**: `*{box-sizing:border-box}`, body margin 0, padding `var(--sp-page-pad)`, font-family `var(--sp-font)`, 15px, color `var(--sp-text)`, transparent background, `overflow-x:hidden`.
- **Page floors / checks**: all visible text including SVG `<text>` **≥ 12px** (body ≥ 14px ideal), outer padding ≥ 12px (no edge hugging), contrast ≥ 4.5:1 for normal text, hit targets ≥ 30px (probe warns <26px), responsive `@media (max-width:760px)`, consumes `--sp-*` tokens (≥1 required, ≥3 recommended), no external URLs, no horizontal overflow.

The host injects `tokens.css` (`shell/tokens.css`), `bridge.js`, and the QA `probe.js` at the top of the page document; the page is written against the tokens and does not need to know the host layout beyond the iframe size.

## 2. Sandbox & message API

- **Iframe**: `<iframe sandbox="allow-scripts" referrerpolicy="no-referrer">` — deliberately **no** `allow-same-origin`, `allow-popups`, `allow-top-navigation`, or forms. Result: opaque origin, no DOM access to host, no storage/cookies, no Tauri/IPC, no local files.
- **CSP** injected as the first meta tag (applies to page document):
  `default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; connect-src 'none'; media-src data:; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'`
- **Self-contained**: inline CSS/JS/SVG only; no fetch/XHR/WebSocket; no external fonts/images/scripts; no storage APIs; no `parent`/`top` DOM or navigation.
- **Bridge**: host injects `window.sparky` before page scripts (`shell/bridge.js`):
  - page → host: `window.sparky.ready(payload?)`, `window.sparky.submit({type, value})`, `window.sparky.resize({height})`, `window.sparky.event(name, payload)`
  - postMessage envelope: `{source:'sparky-page', type:'ready'|'submit'|'resize'|'event', payload}` sent to `parent` with `'*'`
  - host → page: `{source:'sparky-host', type:'init'|'hint'|'feedback'|'theme'|'reset'|'probe', payload}`
  - page subscribes via `window.sparky.onHostMessage(fn)`; theme is auto-applied to `document.documentElement[data-sp-theme]`. Host log/debug: `window.__sparkyBridge` (QA only).
- **Submission payload**: always `{type: <verifier type>, value: <verifier-specific>}`; host rejects a type mismatch (`wrong_type`). The page must call `submit` on **every** submission (not only the first), and after a **wrong** submission it must stay editable so the learner/QA can change the answer and submit again. Do not lock after wrong.

Verified in Chrome via headless Playwright (`qa/agent-page-proto/sandbox-probe/`): `parent.document`/`top.location`/`localStorage`/`document.cookie` all throw `SecurityError`, `fetch('https://example.com')` is blocked by CSP (`connect-src 'none'`), `window.__TAURI__`/`__TAURI_INTERNALS__` are `undefined`, host cannot read iframe `contentDocument`, while `ready`/`submit`/host→page `hint` work through `postMessage`.

## 3. Thin manifest (agent-page-1)

Written by the agent alongside `page.html` (JSON object):

```json
{
  "schema_version": "agent-page-1",
  "domain": "go",
  "unit_id": "u1",
  "step_id": "u1-s1",
  "title": "气与提子 · 实战第一手",
  "task": "学生可见的一句具体任务（不泄露答案）",
  "size_mode": "compact | standard | fullscreen",
  "verifier": {"type": "board", "spec": {"points": [{"x": 1, "y": 1, "side": "white"}], "default_side": "white"}},
  "answer_key": {"points": [{"x": 1, "y": 1, "side": "white"}]},
  "hints": ["提示 1", "提示 2"],
  "sources": [{"title": "...", "url": "https://..."}],
  "teaching_approach": "1–3 句教学方法说明",
  "adaptation": {"from_step": "u1-s1", "signals_used": ["..."], "focus_rationale": "..."},
  "qa_driver": {
    "wrong": [{"action": "click", "selector": "#wrong"}],
    "submit": [{"action": "click", "selector": "#submit-btn"}],
    "correct": [{"action": "click", "selector": "#correct"}]
  }
}
```

- `answer_key` and `verifier.spec` must agree exactly (validator checks); host grading prefers `answer_key`. `sources` must reuse real researched URLs. `adaptation` is optional metadata for adaptation steps. `qa_driver` is **QA-only** automation metadata (never shown to students); product can ignore it. Actions: `click`, `fill`, `select`, `press`, `wait`; selectors must exist and match visible elements.
- **Verifier types** (host grades locally for deterministic ones; `rubric`/`code` go to server-side LLM **deepseek-flash** with task + answer_key/rubric; key never reaches the browser):

| type | verifier.spec | answer_key | submit payload value |
|---|---|---|---|
| `board` | `{points:[{x,y,side}], default_side?}` | `{points:[...]}` | `{points:[{x,y,side}]}` |
| `numeric` | `{expected, tolerance?, unit?}` | `{value}` | `{value: number}` |
| `choice` | `{expected: [..]}` | `{choice}` or `{choices}` | `{choice}` / `{choices}` |
| `regions` | `{regions: [..]}` | `{regions: [..]}` | `{regions: [..]}` |
| `match` | `{pairs: [{left,right}]}` | `{pairs}` | `{pairs}` |
| `order` | `{order: [..]}` | `{order}` | `{order}` |
| `text` | `{accept_any?, keywords?}` | same | `{text}` |
| `code` / `rubric` | `{}` | `{rubric, reference_answer}` | `{code}` / `{text}` |

- **Attempt record / error attribution**: each submission stores `{ts, step_id, unit_id, verifier, payload, correct, error_attribution, detail, message, source, hints_used, attempt_index}`. Local attribution strings: `none`, `empty`, `wrong_point`, `extra_point`, `wrong_side`, `wrong_value`, `off_by_tolerance`, `wrong_choice`, `wrong_region`, `missing_pair`, `wrong_order`, `wrong_keywords`, `wrong_answer`, `wrong_type`. Attempts are shown in the host toolbar and appended to the case's `attempts.jsonl`; a learner-state JSON (`weak_points`, attempts, hints used, feedback, revision) feeds step 2.

## 4. Host responsibilities

Implemented in `e2e/agent-page-proto/shell/host.js` + `server.js`:

1. **Load & static validation** (`validate-page.js`): manifest schema/answer-key/spec consistency, page self-containment (no external refs/imports, no parent/Tauri access, calls `sparky.ready`/`submit`, consumes `--sp-*` tokens, qa_driver action shape). Invalid → **fallback**.
2. **Mount** shell/tokens/bridge/probe + sandboxed iframe; wait `ready` with 6s timeout; timeout/JS failure → **fallback**.
3. **Post-render checks** (`probe.js`, injected in iframe; reports `probe` via postMessage):
   - **Hard (fallback trigger)**: horizontal overflow > 2px; text-bearing element within 4px of iframe edge (edge-hugging); min font < 12px; external resource refs; empty visible text; render probe missing; JS page errors / failed `ready`.
   - **Warnings**: fonts 12–13px; heuristic contrast < 3.6 normal / < 3.0 large (gradient/art backgrounds skipped); tap targets < 26px; few design token uses; big default-black SVG shapes; inner horizontal scroll containers.
   - **Host shell check**: outer document no horizontal overflow; shell left/right/top margins ≥ 24px at both 1280×800 and 900×700.
4. **Interaction & grading**: accept `submit`, grade locally or via `/api/grade` (flash rubric), show pass/retry banner with attribution, send `feedback` to page, record attempt. Hint button shows manifest hints progressively in a host overlay and sends `hint` to the page; theme toggles tokens + sends `theme`; reset sends `reset`.
5. **Safe fallback**: on validation failure, ready timeout, or render-check failure, hide the iframe and render a non-scripted ArtboardDoc simple page built from the manifest (`fallbackDoc`, `schema_version: artboard-1`), with title/task/notes/hints and a visible "已降级" status + reason. Tested with a broken external-script case and forced fallback (`qa/agent-page-proto/sandbox-probe/`).
6. **QA probes** (`render-probe.js`): loads the host in real Chromium, screenshots at 1280×800 and 900×700, drives `qa_driver` (hint → wrong → correct), checks feedback/theme/reset/iframe postMessage flow, sandbox isolation, geometry; writes `*-probe.json`. (In the product this host lives in Rust/WebView2; the prototype Node server only exists to serve assets and keep the API key off the browser.)

## 5. Generation pipeline (Phase G harness)

`e2e/agent-page-proto/run-proto.js` (all Pi calls use `deepseek/deepseek-flash` only, isolated temp workdir/agent dir, key only via env, JSONL event+usage capture):

1. **Research + plan**: Pi with bash+curl (network enabled) fetches real sources, writes `research.md` + `plan.json` (stages → units with what/why/prerequisites/acceptance_criteria/teaching_approach/materials/minutes/sources; 4–7 units, first unit immediately practical). Network-failure fallback to model knowledge is explicit (`fallback_to_model_knowledge`).
2. **Interactive plan negotiation**: owner feedback injected; Pi must revise **incrementally** (keep unchanged units object-for-object), output revised plan + `negotiation.md` + `changes.json`; harness computes `plan.diff.json/md`, records confirmation.
3. **Step page generation**: Pi writes self-contained `page.html` + `manifest.json` + `notes.md` for the first unit, runs the local validator, then real-browser render/interaction probes run; failures go through a bounded repair loop.
4. **Revision ("我没听懂/换个例子")**: Pi receives current page + manifest + feedback; makes minimal targeted change (example/visual) → `revision.md`; re-render + probes; latency/tokens/diff recorded.
5. **Step 2 adaptation**: Pi receives confirmed plan + learner state from step 1 (attempts, error attribution, hints used, feedback, revision) and generates the next unit/step, adding `manifest.adaptation` and notes; render/interaction probes + adaptation checks (`step_id/task changed`, unit progressed, learner signal referenced).
6. Each stage saves `meta.json` (tokens in/out/total, turns, wall ms, tool calls, stop reason), `events.jsonl`, artifacts and `stage-summary.json`. `metrics.json` aggregates tokens; caps (`maxTokens/maxTurns/wall`) kill runaway runs. The prototype QA cap was ~1M raw tokens including smoke/debug failures.

Run commands:

```bash
cd forge-app
node e2e/agent-page-proto/run-proto.js --domain go --stage all
node e2e/agent-page-proto/run-proto.js --domain circuits --stage all --reuse
node e2e/agent-page-proto/run-proto.js --stage sandbox
# single stage / reuse
node e2e/agent-page-proto/run-proto.js --domain circuits --stage plan
```

## 5A. Phase H four-agent flow (opt-in validation: Conductor / Generator / Expert Reviewer / Grader)

Phase H validates the owner-approved mechanism that replaces rule engines / domain-specific checkers with an **independent expert review agent**. Implementation: `e2e/agent-page-proto-h/`; evidence: `qa/agent-page-proto-h/` (see `REPORT.md`). Product default is unchanged and the Phase G legacy/simple ArtboardDoc path remains fallback.

### Roles & independence

| Role | Fresh context inputs | Output / responsibility |
|---|---|---|
| **Conductor / Orchestrator** | learner profile, real fetched source excerpts (orchestrator retrieves), confirmed plan, learner state (attempts/verdicts/feedback), in-page learner feedback | research notes + learning plan; incremental plan revision + diff; next-step decision + adaptation signals; local-revision guidance for in-page feedback. The harness holds plan/state/attempts and dispatches roles. |
| **Generator (Teacher)** | current step goal + unit/acceptance criteria + plan outline + learner context/adaptation guidance + (on revision) current page/manifest + structured issues/feedback. Never sees Reviewer reasoning beyond structured issues. | self-contained interactive `page.html` + thin `manifest.json` + `notes.md` (tagged sections `===MANIFEST===` / `===PAGE_HTML===` / `===NOTES===`). |
| **Expert Reviewer** | ONLY step goal, manifest, and real Chromium rendered content (visible text, controls, SVG summary, rendered DOM/HTML after removing host-injected bridge/probe/tokens) + probe/metadata; **never** Generator reasoning or notes assertions. | structured `{pass: bool, confidence, summary, issues:[{severity,category,location,description,evidence,suggestion}], checked}`. Recomputes rules/figures/calculations/answer keys itself (Go liberties/capture/suicide/ko, circuit SVG endpoint continuity/topology/values, etc.). Critical/major issue ⇒ fail. |
| **Grader (Coach)** | step goal, task/page visible content, manifest answer_key/rubric, and the learner's actual submission payload; never Generator/Reviewer reasoning. | structured `{verdict: pass|retry|partial, correct, score, feedback, error_attribution, next_step, reasoning_summary}`; specific Chinese feedback (not generic). |

All roles run as fresh direct **deepseek-flash** API calls (no shared transcript; no other model). The API key is read at runtime and never written to artifacts.

### Flow validated end-to-end (both 围棋 and 电子电路)

1. **A) Research + plan**: orchestrator fetches real source excerpts (Wikipedia REST), Conductor produces `research.md` + `plan.v1.json`; workbench renders plan screen (screenshots at 1280×800 + full page).
2. **B) Natural-language feedback → incremental revision**: Conductor receives feedback (Go: “太基础，跳过棋盘介绍，直接气/提子/死活，想快点下棋”; circuits: “别铺理论，直接看懂电路图、会算串并联”), outputs revised plan + reply + changes; harness computes kept/modified/removed/added/reordered diff; workbench renders negotiation/diff screen; simulated owner confirmation.
3. **C) Step 1 with progress UI**: progress screen shows staged messages/skeletons — “正在调研…” → “正在生成第1步教案…” → “专家正在审校…” (and “专家提出 N 条修改意见，正在修订第 N 轮…” on rejection; timeout/retry friendly state supported). Generator produces page+manifest; harness runs static validation + Chromium render check + interaction preflight (selectors exist, wrong/correct submissions differ, no lock, in-page feedback renders) — these are contract/interaction checks, **not domain semantics**. Reviewer independently gates the rendered page; on fail its structured issues go back to Generator (bounded: initial review + max 2 revision rounds, plus bounded validation/preflight repairs); only Reviewer-pass pages are shown to the learner. If still failing after cap, harness marks degraded/safe fallback instead of showing the page.
4. **D) Interaction + Grader in-page feedback**: learner wrong answer and correct answer are submitted through the page's own inputs → postMessage payload → host `/api/grade` → Grader verdict → host sends `{type:'feedback', payload}` back into the **same page**; page implements `window.sparky.onHostMessage` and renders `#page-feedback` in its own layout, then emits `feedback_rendered` (host fallback card renders inside the same artboard frame if no ack). No separate side input/output panels; attempts recorded.
5. **E) Unified in-page learner feedback**: page includes one compact `#learner-feedback-input` + `#learner-feedback-send` (no side panel); sends `event('learner_feedback', {text})` → Conductor interprets intent (“没听懂/换个例子” vs “太简单”) and guides a local Generator revision → Reviewer re-reviews → updated page shown (same unit/step; manifest/anchor IDs/qa_driver/feedback channel preserved).
6. **F) Step 2 adaptation**: Conductor uses learner state from step 1 (wrong payload, Grader error attribution/feedback, hints used, in-page feedback, revision summary) to choose the next plan unit and produce `adaptation` signals + generator brief. Generator creates a different exercise/scaffold; manifest includes `adaptation {from_step, signals_used, focus_rationale}`; Reviewer gates it; page shown and interacted with. Adaptation check verifies unit progression, task change, adaptation metadata and references to learner signals.

### Thin contract additions for Phase H

On top of the Phase G contract (`agent-page-1`, tokens, sandbox/CSP, bridge, answer_key/spec consistency, qa_driver, safe fallback):

- Page must provide **in-page feedback**: visible `#page-feedback`; handle host `feedback` message; render feedback/next-step/attribution in its own layout; emit `window.sparky.event('feedback_rendered', {attempt_id, rendered:true})`.
- Page must provide **one unified in-page learner feedback channel**: `#learner-feedback-input` + `#learner-feedback-send`; on send emit `event('learner_feedback', {text})` and show a small in-page confirmation.
- Page must **never lock** after submit: no `submitted/answered` guard that ignores later clicks; wrong then correct actions must produce different payloads and the form stays editable.
- Manifest `qa_driver` selectors must exist and be clickable in the initial DOM; Reviewer gate is semantic, while static/render/preflight harness checks enforce these H contract items. (Legacy Phase G pages lacking only these H channel items are treated as minor contract gaps by the Reviewer so known-good semantic pages can still pass the gate.)

### Reviewer gate validation

Known-bad Phase G pages are snapshotted in Chromium and fed to fresh Reviewer sessions (rendered DOM/visible text/SVG + manifest + step goal): (a) circuits step1 wrong wiring, (b) Go step2 contradictory answer key (legal move marked suicide). Known-good pages: Phase G circuits step2 and a corrected Go step1 copy (the original leaked the target liberty with a purple marker; iteration 1 rejected it for that real leak; the corrected copy removes the marker). Official gate run (iteration 2): **2/2 bad rejected with specific issues, 2/2 good passed**. Prompt iteration 1/2 and later leak-check strengthening are documented honestly in `qa/agent-page-proto-h/REPORT.md`; the gate checks are prompt-based and not a guarantee.

### Phase H limits (see REPORT for measurements)

- Still a prototype harness (Node + direct API + Playwright), not wired into the Tauri product or default legacy flow.
- Reviewer is an LLM expert gate, not deterministic; false negatives are possible (it can miss subtle layout/leakage/UX issues; it also sometimes raises minor contract notes). Harness interaction checks catch broken selectors/locks/feedback channel, not semantics.
- Generator/Reviewer loops can be expensive (tokens/latency); some generated pages put the main exercise below the fold; multi-part tasks may only submit one verifier payload; raw error_attribution enum may show in Chinese UI; step_id metadata may not change across units.
- No rule engines were added by design; if productization needs stronger guarantees, combine Reviewer gate with deterministic checkers or human spot checks.

## 6. Limits & productization notes

- **QA driver is prototype-only**: `qa_driver` selectors/actions let the harness drive arbitrary pages; a product host should not require test selectors from the agent (or could keep them optional/training-time only). Real user interaction replaces the driver.
- **Semantic gate**: Phase G host checks schema/security/layout/interaction but cannot tell whether a circuit diagram is wired correctly or a Go answer key is legal; the Phase H four-agent flow (§5A) adds an independent Expert Reviewer agent as the correctness gate (no rule engines) and validates detection on the known-bad Phase G pages. It remains prompt-based (not deterministic) and is not the product default; see `qa/agent-page-proto-h/REPORT.md` for detection results and residual false-negative risk.
- **Host location**: move shell + iframe + local grading into the existing Tauri/WebView2 frontend (Rust command layer) with the same manifest/sandbox/CSP; rubric grading stays host-side (flash) and never exposes the key to the page.
- **Plan negotiation UI**: the prototype simulates owner feedback with fixed text; product needs a real chat/editable-plan UI showing diffs/confirmed units and incremental replays (the agent already emits diff-friendly plans).
- **Pi integration options**: keep Pi as a build-time/QA harness (current, simplest, proven), or run an external local agent service / native agent loop inside the app. Do not embed the Node Pi runtime into the shipped desktop binary without sandboxing/size/latency review (see Phase F report). The token/latency cost is the main product constraint (Phase G: tuned per-page generation ~15–40k tokens, 30–50s wall; revision/correction adds more).
- **Rubric verifier** is implemented (`server.js /api/grade` with flash) but both Phase G domains used deterministic verifiers, so the rubric path was not exercised in this run.

---

## 5B. Phase I productization notes (real Tauri app, all deepseek-flash)

Phase I wires the four-agent mechanism into the real Tauri app as the default flow for **new online directions/sessions**. Legacy/old-md directions, offline/no-key sessions and ArtboardDoc stay on the existing legacy flow (mode badge keeps 离线模式; existing `get_round`/`submit_round`/hints/review/report/export/import unchanged).

### Backend (`src-tauri/src/agent_flow.rs` + `commands.rs`)

- **Roles & independence**: `Conductor` (research/plan, incremental negotiate, next-step decision/adaptation brief, page-feedback intent/guidance, post-submit review), `Generator` (page + manifest + notes; also validation/layout/Reviewer-guided repairs), `Reviewer` (independent gate; sees ONLY step goal + unit acceptance + manifest + rendered DOM audit/probe + page HTML; never Generator notes/reasoning), `Grader` (step goal/task + manifest answer_key/tasks/rubric + page rendered context + raw learner payload; never Reviewer/Generator reasoning). Every call is a fresh single-user-message request; no shared transcript. All agent calls force model `deepseek-flash` (`AGENT_MODEL`), never pro/v4-pro, with per-role `max_tokens` caps and `thinking.type=disabled` on DeepSeek endpoints.
- **Trace/metrics**: each agent call writes a `trace.jsonl` `TraceEvent` with `stage = agent:<Role>:<stage>`, `prompt_version`, `model=deepseek-flash`, tokens, `duration_ms`, result/error and `note=role=... stage=...`; per-direction `logs/agent/<dir>/metrics.jsonl` + `session.json.role_usage` also record role/stage/tokens/duration. `add_usage` still counts tokens.
- **Hard bounds**: stage token cap 180k / wall clock 240s, role request timeouts 35–75s with retry, Reviewer gate max 3 review calls (initial + up to 2 Generator revisions after rejection), validation repairs max 2, layout repairs max 2 per candidate (separate budget from Reviewer revisions), local page revisions max 2 per step, max 8 plan units. `CancelToken` cancels in-flight HTTP, between stages and on direction switch/window close/cancel button; cancelled never degrades silently. Timeout/parse errors degrade safely with labelled cards.
- **Contract/security checks (no rule engines)**: static validator checks manifest/schema/step_id/verifier-answer_key agreement (single or `tasks` multi-task), self-contained page (no external URL/network/storage/Tauri/parent DOM), required IDs (`#page-feedback`, learner feedback input/send, `feedback_rendered`), design tokens, size limits. No domain-specific checker; semantic correctness is solely the independent Reviewer.
- **Product runtime DOM audit**: the host renders each candidate in a hidden sandboxed iframe matching the visible frame size and sends probe + DOM audit (visible text, controls, element boxes/scroll/overflow/font sizes, SVG summary with shapes/text/rects, content excerpts, first-screen geometry, JS errors) to `agent_review_step` / `agent_repair_step`; Reviewer and repair prompts receive this real rendered evidence plus page HTML; hard layout/load issues go to bounded Generator repair; if repair fails a safe fallback page is finalized instead of showing the bad page.
- **First-screen hard rule**: probe/audit computes `first_screen.ok` (`#exercise`/submit visible in first viewport; no horizontal overflow; min font >=12px). Frontend also post-checks the displayed page and auto-repairs hard render issues (then falls back to a readable in-frame card if repair fails).
- **Persistence & compatibility** (`logs/agent/<safe_direction>/`): `plans/vN.json` + `vN.meta.json` (plan versions, diff, feedback, research/negotiation replies), `session.json` (`agent-session-1`: phase, versions, current unit/step, learner state attempts/wrong payloads/feedback events/revision history/role_usage), `candidate.json` (staged page under audit/review), `pending.json` (`agent-pending-1`: page HTML, manifest, rendered context, warnings, attempts count, last feedback/review, revision counts), `attempts.jsonl`, `metrics.jsonl`. `logs/agent/**` is included in export zip and restored/cleared on import (no API keys; key scan clean); rename/delete direction moves/clears agent dir. Old pending/md/export without agent dirs keep working; old export import clears stale agent dirs.
- **Records/md**: every graded attempt appends to `attempts.jsonl` and to the readable `logs/<direction>.md` via existing `append_round_with_meta` (verifier `agent-grader`, Chinese verdict, localized attribution tag/error point/next focus, hint lines, optional `- 单元：`/`- 步骤：` lines parsed into `RoundRecord.step_id/unit_id`; old logs without lines parse with empty fields). Map items/progress/错因本/report read existing md state. Plan confirm maps plan units onto existing map items (`replace_map`); pass marks `[x]`, wrong marks `[·]`.
- **Fixes of Phase H leftovers**: canonical `step_id = v<plan_version>-<unit_id>-s<seq>` enforced on every manifest and changes across units/steps; multi-question protocol (`manifest.tasks` + `{type:"multi",value:{answers:[{id,type,value}]}}`) with Grader grading all sub-answers and raw payload passed through/stored unchanged; localized attribution `error_attribution_zh` returned by Grader and shown by page/fallback (`选错位置/选项错误/数值错误…`); first-screen rule + repair; local revision keeps same unit/step_id and re-runs Reviewer; Reviewer parse-error one-shot concise-JSON retry; safe fallback page is a fair readable teaching card + lenient rubric exercise; `step` marks degradation visibly; adaptation object injected into manifest even for fallback step2.
- **Fallback**: generation/validation exhaustion or Reviewer cap/timeout/parse failure finalizes a labelled safe teaching page (`安全降级教学卡`, self-contained, tokens/feedback/learner-feedback channels, lenient rubric) rather than blank or unreviewed page; host hard fallback card inside the same artboard iframe area offers a readable card + basic textarea exercise + retry/legacy buttons.
- **Feature adaptations**: in agent mode hints come from manifest progressive reveal (labelled 教案提示/安全降级通用提示, no model call at hint time); post-submit 复盘 uses fresh Conductor call on page records (offline/degraded fallback labelled); 错因本/reports/export/import/settings/work off existing md + zip; legacy variant/consolidation/scaffold-policy features stay in legacy/ArtboardDoc flow, while agent mode uses plan negotiation + Conductor step adaptation instead (not silently removed).
- **Security note (WebView2)**: iframe uses `sandbox="allow-scripts"` only (no allow-same-origin), CSP blocks all network/connect (`connect-src 'none'`), and injected guard shadows `__TAURI__`/`__TAURI_IIFE__`/`ipc` to `undefined`. WebView2 still injects a non-configurable `__TAURI_INTERNALS__` global into subframes; invoking it from the opaque-origin sandbox is rejected by the host (`Origin header is not a valid URL` / never returns success) and parent DOM/storage/cookie are blocked. Verified in real WebView2 smoke and Chromium E2E; this is documented as a platform limitation rather than a claim that the global object is absent.

### Frontend (`frontend/agent.js`, `frontend/agent_assets.js`, `board.html`)

- Online + key new directions call `agent_start` after `create_direction`; startup/`switch_direction` call `agent_state` first and resume persisted plan/step/candidate, else fall back to legacy `get_round`. Offline/no-key skips agent_state/start entirely and keeps legacy flow.
- **Plan negotiation UI**: plan view with research/sources, stages/units, version chips (revisit older versions via `agent_plan_view`), natural-language input + quick chips (太基础/太深入/跳过/重点学X/换顺序), Conductor reply, incremental diff highlighting (kept/modified/removed/added), confirm button near the top (visible without scrolling even for long plans). Confirm maps units to map and starts step 1.
- **Progress UI**: staged timeline (调研/计划/生成/审校/呈现), skeleton, live history from `forge-phase`, retry/revise states, cancel button; cancel uses a flow generation guard so late responses cannot overwrite cancelled view. No blank/fake freeze; timeout/error have friendly retry/legacy actions.
- **Step shell**: design tokens shell with min 24px outer margins, compact header, size modes compact/standard/fullscreen, sandboxed iframe (`sandbox="allow-scripts"`, `referrerpolicy=no-referrer`, CSP+tokens+bridge+probe+guard in srcdoc). Toolbar: progressive hints (manifest, labelled, sends `hint`), theme, reset, review (复盘), next step (enabled only after pass), records. Unified learner feedback comes from the page's in-page area (`#learner-feedback-input`/`#learner-feedback-send` + quick chips) → `learner_feedback` event → Conductor + Generator local revision → audit → Reviewer re-review → updated page (same step_id, bounded); no separate side input panel.
- **In-page grading**: submit → `agent_grade` → structured verdict; host sends `feedback` host message with localized attribution/next-step; page renders `#page-feedback` and emits `feedback_rendered`; if no ack in 900ms host shows a fallback card inside the same artboard frame area. Submission never locks the page.

### Tests & evidence

- Rust unit tests: `cargo test --bin forge` → **138 passed / 0 failed / 2 ignored** (adds 14 `agent_flow` tests: role context independence/notes non-leakage, bounded Reviewer loop → safe fallback, degraded fast-path, cancel/timeout/budget caps, validation/security/multi-task consistency, plan diff/negotiation parse, Reviewer gate pass/critical+pass rejection, render check hard/warnings/first-screen, generator validation fallback, multi-task payload pass-through, md step/unit parse old+new, localized attribution/notebook, local revision same step_id + bounds, step_id uniqueness, agent artifacts export/import roundtrip + no keys + old export compatibility, trace fields).
- Frontend E2E (`node e2e/run.js --no-window`): **307/307 passed** (266 legacy + 41 agent-mode checks: plan v1→feedback diff/version revisit→confirm→progress→step1 sandbox/security/first-screen 1280×800 & 900×700→wrong/correct multi-task in-page feedback→local revision→step2 adaptation→review→log/records→restart resume→Reviewer rejection progress→hard layout repair→no-ack host fallback→offline legacy fallback→cancel→error/legacy path).
- Real Flash smoke (real built Tauri/WebView2 + real Rust IPC, isolated `FORGE_DATA_DIR`, key read at runtime, never printed/committed): `e2e/agent-mode-real/run-real-smoke.js`; evidence/metrics/screenshots under `qa/phaseI-agent-mode/real/`; report `qa/phaseI-agent-mode/REPORT.md`. All roles deepseek-flash only; persisted final flows 362,921 agent tokens + 2,397 gate-probe tokens; all QA iterations ~1.98M tokens (within ~2M cap, 59-domain matrix not run); key scan clean (29 files).

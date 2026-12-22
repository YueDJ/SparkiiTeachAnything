# Agent Page Generation Contract (agent-page-1)

Generate ONE self-contained interactive teaching page + thin manifest for ONE learning step in Sparky Learn Anything (Chinese UI).

## Deliverables
- `page.html` — one self-contained HTML doc (inline CSS/JS/SVG only).
- `manifest.json` — thin metadata/grading manifest.
- `notes.md` — short Chinese notes: what it teaches, how interaction works, sources used, correctness checks.
Run `node validate_submission.js manifest.json page.html` until `"ok": true`; finish with `DONE` (never print full HTML in chat).

**EFFICIENCY**: no `ls`/exploring; in your FIRST reply write page.html + manifest.json + notes.md completely in parallel (one `write` each); then validate once; at most one targeted fix; finish in 3–4 turns.
**HARD COMPLIANCE (host rejects/falls back on failure)**: ALL visible text including SVG `<text>` must be >= 12px (body >= 14px); no horizontal overflow at 1280×800 or 900×700; content padding >= 12px; consume `--sp-*` tokens; after a WRONG submit the page must stay editable and allow changing the answer + resubmitting (call `window.sparky.submit` on every submission).

## Presentation freedom
You choose the best teaching approach/layout/interaction (no fixed template). Make it a polished, professional product page for Sparky v3: the host artboard is a warm-paper workbench (bridge defaults html[data-sp-surface="paper"]; use --sp-paper* / --sp-text / --sp-surface / --sp-pass-ink / --sp-warn-ink, calm cards, thin borders, clear primary exercise).

## Style shell & tokens (injected by host before your CSS)
Host provides outer app container (>=24px margin), centered glass panel, header (title/task), toolbar, hint/feedback overlays. Page renders in a sandboxed iframe: viewport ~1080×450 at 1280×800 and ~840×390 at 900×700. Fit main content/controls in ~430–500px height at 1280; vertical scroll allowed but avoid it at 1280. No horizontal overflow at 900.
Injected `:root` tokens (use `var(--sp-...)`, do not hardcode a separate palette): `--sp-bg #0B1015`, `--sp-bg-2 #111820`, `--sp-surface rgba(17,22,28,.78)`, `--sp-surface-2 rgba(24,31,39,.88)`, `--sp-glass`, `--sp-line`, `--sp-line-strong`, `--sp-text #E2E9EF`, `--sp-muted #8A98A6`, `--sp-accent #9CC6D2`, `--sp-accent-soft`, `--sp-warm #E8A15D`, `--sp-pass #8FC7A8`, `--sp-retry #E8A15D`, `--sp-danger #E07A7A`, `--sp-board-bg #D8B98C`, `--sp-board-bg-2 #C7A377`, `--sp-board-line #5A4836`, `--sp-board-coord #6B5742`, `--sp-ink #1B2026`, `--sp-radius 20px`, `--sp-radius-sm 11px`, `--sp-shadow`, `--sp-font`, `--sp-mono`, `--sp-space-1..6`, `--sp-page-pad 18px`. Light theme exists via `[data-sp-theme="light"]`.
Base injected CSS: border-box, body margin 0, padding `var(--sp-page-pad)`, font-family `var(--sp-font)`, font-size 15px, color `var(--sp-text)`, transparent background, overflow-x hidden. Keep readable contrast (>=4.5:1), hit targets >=30px, responsive `@media (max-width:760px)`.

## Sandbox / security (hard)
- Runs in `<iframe sandbox="allow-scripts">` (opaque origin) with CSP `default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'`.
- Fully self-contained: NO external URLs/scripts/styles/fonts/images; NO fetch/XHR/WebSocket; NO localStorage/cookies/indexedDB; NO Tauri/IPC; NO parent/top DOM access or navigation. All artwork inline SVG/HTML.
- Only communication is the host-injected bridge `window.sparky` (available before your scripts):
  - `window.sparky.ready({step:"..."})` once when interactive (REQUIRED).
  - `window.sparky.submit({type:"<verifier type>", value:<payload>})` on every submit (REQUIRED).
  - `window.sparky.onHostMessage(fn)` optional; receives `{source:'sparky-host', type:'init'|'hint'|'feedback'|'theme'|'reset'|'probe', payload}`.
  - `window.sparky.renderFeedback(payload)` renders the standard warm-paper Grader feedback card into `#page-feedback` (icon + text + color + 归因 + 下一步); pages may use it or render their own card with the same semantics.
  - `window.sparky.resize({height})` / `window.sparky.event(name,payload)` optional.
- Host hint overlay shows manifest hints; don't duplicate full hint text by default.

## Content & quality
- Align with the assigned unit and plan sources; domain facts must be exact (recompute board liberties/capture or circuit values/symbols yourself).
- Student performs the target action (place/mark stones, select/read circuit, enter computed values, etc.) then clicks a clear submit button.
- Show task text, hover/focus/selected states, aria-labels, and visible state changes. Hidden metadata (answer_key/verifier/qa_driver/hints) must not leak answers in visible UI. No overlapping/clipped text, no giant empty space, no default black SVG blobs.
- Use stable selectors (`id`/`data-*`) for `qa_driver`.

## Manifest JSON (agent-page-1)
```json
{"schema_version":"agent-page-1","domain":"go","unit_id":"u1","step_id":"u1-s1",
 "title":"标题","task":"一句具体任务（可见，不泄露答案）","size_mode":"standard",
 "verifier":{"type":"board","spec":{"points":[{"x":4,"y":4,"side":"black"}],"default_side":"black"}},
 "answer_key":{"points":[{"x":4,"y":4,"side":"black"}]},
 "hints":["提示1","提示2"],
 "sources":[{"title":"来源","url":"https://..."}],
 "teaching_approach":"1–3句教学方法",
 "qa_driver":{"wrong":[{"action":"click","selector":"#wrong-btn"}],"submit":[{"action":"click","selector":"#submit-btn"}],"correct":[{"action":"click","selector":"#correct-btn"}]}}
```
`size_mode`: `compact` (720px) / `standard` (1120px) / `fullscreen`. `verifier.spec` and `answer_key` must agree exactly. `sources` reuse real researched URLs. `hints`: 1–3 progressive hints. Optional `adaptation`: `{"from_step":"...","signals_used":["..."],"focus_rationale":"..."}`.

## Verifiers & submit payloads
| type | verifier.spec | answer_key | submit payload |
|---|---|---|---|
| `board` | `{"points":[{"x":4,"y":4,"side":"black"}],"default_side":"black"}` | `{"points":[...]}` | `{"type":"board","value":{"points":[{"x":4,"y":4,"side":"black"}]}}` |
| `numeric` | `{"expected":12,"tolerance":0.01,"unit":"Ω"}` | `{"value":12}` | `{"type":"numeric","value":{"value":12}}` |
| `choice` | `{"expected":["B"]}` | `{"choice":"B"}` / `{"choices":["B"]}` | `{"type":"choice","value":{"choice":"B"}}` |
| `regions` | `{"regions":["r1","r3"]}` | `{"regions":[...]}` | `{"type":"regions","value":{"regions":[...]}}` |
| `match` | `{"pairs":[{"left":"A","right":"甲"}]}` | `{"pairs":[...]}` | `{"type":"match","value":{"pairs":[...]}}` |
| `order` | `{"order":["a","b","c"]}` | `{"order":[...]}` | `{"type":"order","value":{"order":[...]}}` |
| `text` | `{"accept_any":["..."],"keywords":["..."]}` | same | `{"type":"text","value":{"text":"..."}}` |
| `code` | `{}` | `{"rubric":[...],"reference_answer":"..."}` | `{"type":"code","value":{"code":"..."}}` |
| `rubric` | `{}` | `{"rubric":[...],"reference_answer":"..."}` | `{"type":"rubric","value":{"text":"..."}}` |

Board coords 0-based intersections; include `side` on every point. Prefer deterministic verifiers.

## qa_driver (required here; QA hides it from students)
Playwright runs actions inside the sandboxed frame: `wrong` from initial state produces a wrong answer; `submit` triggers page submission; `correct` from the post-wrong state changes the answer to correct (harness then runs `submit` again). Make selection replaceable (single-select: clicking another point/option replaces; filling input replaces); after wrong submit the form must not lock. Actions: `{"action":"click","selector":"#id"}`, `{"action":"fill","selector":"#id","value":"12"}`, `{"action":"select","selector":"#id","value":"..."}`, `{"action":"press","selector":"#id","key":"Enter"}`, `{"action":"wait","ms":200}`. Every selector must exist in page.html and match a visible element.

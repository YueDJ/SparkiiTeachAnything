# Agent-page prototype harness (Phase G)

Opt-in validation harness for the **thin contract + style shell + agent-generated interactive pages** pipeline. Does not touch the product default legacy flow (ArtboardDoc stays fallback/simple-question compatibility). All model calls are **deepseek/deepseek-flash only**; the API key is read at runtime from local Forge settings and passed only via env (never written to artifacts).

See [`../../docs/agent-page-contract.md`](../../docs/agent-page-contract.md) for the contract and [`../../qa/agent-page-proto/REPORT.md`](../../qa/agent-page-proto/REPORT.md) for results.

## Layout

- `pi-stage.js` — generic headless Pi runner (isolated temp workdir + `PI_CODING_AGENT_DIR`, JSONL events, usage/token/turn/wall caps, process-tree kill, key scrubbing; network enabled only for research).
- `contract/page-contract.md` — system prompt for page generation/revision/repair (thin manifest, tokens, sandbox, bridge, qa_driver).
- `contract/plan-contract.md` — system prompt for research+plan and incremental negotiation.
- `contract/validate_submission.js` + `validate-page.js` — manifest/page static validator (also used by the host server).
- `shell/` — prototype host: `host.html`, `host.css`, `tokens.css`, `bridge.js`, `probe.js`, `host.js`.
- `server.js` — local asset/session server + `/api/record` + optional `/api/grade` (flash rubric, key server-side).
- `render-probe.js` — Playwright (system Chrome/Edge) render + interaction + sandbox probes, screenshots at 1280×800 and 900×700.
- `run-proto.js` — full per-domain pipeline: research/plan → incremental negotiation → step1 page → "没听懂/换个例子" revision → step2 adaptation → sandbox/fallback tests → metrics.
- `../../qa/agent-page-proto/` — plans before/after, generated pages+manifests, probe JSON, screenshots, attempts, metrics, `REPORT.md`.

## Run

```bash
cd forge-app
# full pipeline for both domains (resumable with --reuse)
node e2e/agent-page-proto/run-proto.js --domain go --stage all
node e2e/agent-page-proto/run-proto.js --domain circuits --stage all --reuse
# single stages: plan | negotiate | step1 | revise | step2 | sandbox
node e2e/agent-page-proto/run-proto.js --domain circuits --stage step1 --reuse
node e2e/agent-page-proto/run-proto.js --stage sandbox
# inspect a generated case in the prototype host
node e2e/agent-page-proto/server.js --root ../../qa/agent-page-proto --port 8787
# then open http://127.0.0.1:8787/?case=go/03-step1
```

`run-proto.js` writes artifacts under `qa/agent-page-proto/` (override with `--out <dir>`). Existing product tests are unaffected:
`cd src-tauri && cargo test --bin forge` and `cd .. && node e2e/run.js --no-window`.

## Notes / limits

- The prototype host is a Node local server + Chromium for evidence; the real product host should live in the Tauri frontend/Rust layer with the same CSP/sandbox/manifest rules.
- `qa_driver` is QA-only metadata used by Playwright to drive wrong/correct attempts; not part of student UI.
- The post-render probe checks layout/typography/security/sandbox, **not** domain semantics; Phase G found real semantic errors in generated pages (see REPORT).
- Token accounting counts provider usage (`input + cacheRead + cacheWrite + output + reasoning`) per assistant turn; caps are enforced after each assistant message, so a single large final turn can slightly overshoot a cap.

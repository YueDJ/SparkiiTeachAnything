# Real-model domain matrix harness (Phase A)

Reusable E2E harness for Sparky Learn Anything (Phase B: universal ArtboardDoc contract + validate/render_check/critic/repair loop). It drives the **real current app**
(Tauri/WebView2 + Rust command layer + real DeepSeek provider) over ≥50 diverse
learning domains on an isolated `FORGE_DATA_DIR`, captures the real LLM prompts and
raw responses through a local capture proxy, reloads the real board window to render
each round, takes screenshots, runs deterministic DOM/interaction checks, and scores
each domain with a rubric LLM judge.

**Never** touches the owner's real `%APPDATA%\com.forge.desktop\forge` data dir.
The API key is read at runtime from local settings and never written to artifacts.
The capture proxy strips/replaces any `sk-…`/Bearer tokens and never logs headers.

## Files

- `domains.json` — 59 diverse domains across board/language/stem/business/humanities/arts/life.
- `fixtures/go-owner.json` — owner's Go direction/goal/map + first item fixture.
- `capture-proxy.js` — HTTP proxy in front of `https://api.deepseek.com`; records prompts/raw responses in JSONL. Adds `thinking:{type:"disabled"}` when absent to match the real app's DeepSeek branch (the tap URL is `127.0.0.1`).
- `run-matrix.js` — launches the built debug app with isolated `FORGE_DATA_DIR` + unique `WEBVIEW2_USER_DATA_FOLDER`, connects CDP via Playwright, invokes `clarify → create_direction → get_round` through the real Tauri IPC, reloads/renders, probes DOM, clicks controls, screenshots, saves records.
- `judge.js` — rubric LLM judge (`temperature: 0`) producing `judgments.jsonl`.
- `analyze.js` — deterministic metrics + `summary.json` / `summary.md` / `failures_gallery.md`.

## Run

```sh
# 1) build the real app (debug is enough)
cd forge-app/src-tauri && cargo build --bin forge

# 2) full 59-domain matrix + owner Go fixture (isolated temp data dir, real key)
cd forge-app/e2e/real-domain-matrix
node run-matrix.js --owner-go --out ../../qa/domain-matrix-phaseB

# 3) rubric judge (reads key from %APPDATA%/com.forge.desktop/forge/settings.json at runtime)
node judge.js --records ../../qa/domain-matrix-phaseB/records.jsonl --out ../../qa/domain-matrix-phaseB/judgments.jsonl --concurrency 6

# 4) aggregate summary + failure gallery
node analyze.js --out ../../qa/domain-matrix-phaseB
```

Options: `--only id1,id2`, `--limit N`, `--with-second-round` (also submits a synthetic
answer and requests a fresh variant round), `--settings <path>`, `--cdp-port`, `--proxy-port`.
Full 60-record run with critic/repair takes ~8-12 minutes on deepseek-flash generation + quality-tier critic; --quality-model sets the critic tier in the isolated QA settings copy only (default deepseek-flash for main/quality/critic/repair/judge). Phase B artifacts live in ../../qa/domain-matrix-phaseB/ (REPORT.md, summary.md, failures_gallery.md).

## Notes

- `run-matrix.js` cleans its temp run dir unless `--keep-temp` is passed. It never
  copies the owner's logs/pending into the isolated data dir.
- Chromium/WebView2 must allow remote debugging on the chosen CDP port; the harness
  sets `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=...` and uses a
  fresh `WEBVIEW2_USER_DATA_FOLDER` to avoid clashing with any running app instance.
- Playwright is resolved from local `node_modules` or `%LOCALAPPDATA%/npm-cache/_npx`.
- Phase A output lives in `../../qa/domain-matrix-phaseA/` (`SYSTEMIC_DIAGNOSIS.md`,
  `summary.md`, `records.jsonl`, `judgments.jsonl`, `screenshots/`, `go-repro/`).

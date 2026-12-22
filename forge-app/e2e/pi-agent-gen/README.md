# Pi agent round-generation experiment (Phase F)

Headless Pi 1.8.0 runtime generating ArtboardDoc JSON for the fixed Phase E 9-record small set.

- `contract/` — compact CONTRACT.md + `validate.js` (calls product `artboard` via `src-tauri/target/debug/pi_validate.exe`) + bounded `compute.js`.
- `run-pi-agent.js` — isolated temp workdir/agent-dir, `deepseek/deepseek-flash` only, JSONL event capture, wall/token/turn caps with process-tree kill, key from local Forge settings via env only (never written to artifacts).
- `run-pi-matrix.js` — fixed inputs from `qa/domain-matrix-phaseE/after1/records.jsonl`, feeds each Pi ArtboardDoc through the real app via `FORGE_PI_EVAL_DOC` (deterministic normalize/validate/render_check acceptance, 0 LLM calls), renders/screenshots/DOM-probes, then use the existing `judge.js` + `analyze.js`.

See `qa/domain-matrix-phaseF/REPORT.md` for numbers, caveats and reproduction commands.

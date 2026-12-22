# Phase D small-set protocol (fixed targeted subset)

Owner rule: no full 59-domain runs until a small targeted subset shows a consistent improvement.
All models = `deepseek-flash` (generation, critic, repair, judge). Judge = `judge.js` default (`deepseek-flash`, temperature 0).

## Fixed subset (8 Phase C run2 failing domains + owner Go fixture = 9 records)

| id | Phase C run2 primary issue | Phase D priority represented |
|---|---|---|
| go-owner-fixture | PASS in C run2 (regression sentinel) | owner fixture / board answer key & occupiedPolicy |
| negotiation | content_mismatch (missing 4 bargaining texts; callout leaks categories) | a) material completeness + b) leakage |
| philosophy | content_mismatch (only definitions, missing A-D passages) | a) material completeness |
| algorithms | content_mismatch + visual_needed_but_text + fallback | a) material completeness + d) control/visual |
| film-language | answer_leakage (visible table lists full order) | b) answer leakage |
| piano-theory | answer_leakage (callout states exact note position) | b) answer leakage |
| color-theory | answer_leakage + content_wrong (callout states primaries; ring lacks real colors) | b) leakage + c) domain facts/visual |
| junior-math | control_mismatch + content_mismatch + visual (number line as board) | c) answer key/facts + d) visual/control |
| mechanics | content_mismatch + control_mismatch (missing table row/expression input; answer key wrong) | a) material + c) answer key + d) control |

Notes:
- Phase C run2 `records.jsonl` was not preserved in git (only `judgments.jsonl`, summaries and screenshots), so the flash-judge baseline is produced by running this exact 9-record subset once on the clean Phase C code (commit e864932, uncommitted Phase D solver changes reverted) with all-Flash defaults. The baseline and after runs use the same records list, same harness and same flash judge.
- Full matrix run count this session: 0 so far (cap: <= 2, ideally 1 after a clear small-set win).

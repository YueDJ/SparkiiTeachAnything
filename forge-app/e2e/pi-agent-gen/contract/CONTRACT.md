# Round-generation contract (Sparky ArtboardDoc v1)

You are generating ONE short practice round for a learning app. The inputs (learning direction, long-term goal, current map item) are in `input.json` and repeated in the prompt. The current map item is the task to teach and check; it is a small practice under the longer goal, not the whole goal.

## Deliverable
Write a single JSON object (an ArtboardDoc) to `artboard.json`. It must pass:
`node validate.js artboard.json --save artboard.json`
until the output has `"ok": true`. Keep `draft.json` while iterating. Use `node compute.js "<js>"` to verify math, coordinates, board liberties, note positions, colors, sequences, etc. Do not print the full JSON in chat; finish with a short `DONE`.

Validation summary is authoritative. It runs the product's normalize + auto-redact + schema/lint/render check + leak report. `validate.js <file> --save <out>` writes the normalized/redacted doc to `<out>`.

## Top-level schema
```json
{"schema_version":"artboard-1","task":"one concrete action, <=70 Chinese chars","design":{"title":"...","source":"..."},
 "scene":{...only for board/regions/canvas...},"content":[{...1-4 components, <=12...}],
 "interaction":{...},"answer_key":{...},"verifier":"...","difficulty":"easy|medium|hard"}
```
`scene` is the shared visual state; content and interactive task use the SAME scene. Coordinates are 0-based.

## Choose interaction from the map item (one graded action per round)
- Mark/point/circle/select on a diagram or chart, or select regions of a figure -> `regions` (needs real background diagram + >=2 non-overlapping clickable regions).
- Place/mark on a board/grid/intersection/cell/dot-matrix -> `board` (standard board size/seats/pieces of the actual game; never use a board for non-grid diagrams).
- Write/explain/calculate/list/translate/fill text -> `text` (or `code` for programming). Still include a reference diagram/table for visual domains.
- Fill a table -> `table`; sort/steps -> `order`; pair/label/classify -> `match`; multiple choice -> `choice`; draw/annotate arrows/sketch -> `canvas`; read aloud -> `speak`.
Do not downgrade a visual marking item to plain text; do not squeeze writing tasks into click-only controls. Cover the full object range asked by the map item (same action, same objects, same count).

## Scene + interaction + answer_key shapes
**board** (`verifier` board-v1 for mark/place, board-v2 for move/select):
`scene={"kind":"board","w":W,"h":H,"shape":"grid|hex|free","theme":"wood|checker|plain|paper","placement":"intersection|cell","pieceTypes":[{"id":"black","label":"黑","side":"black","shape":"circle","color":"#1B2026"}],"pieces":[{"x":0,"y":0,"type":"black","side":"black"}],"sides":["black","white"],"marks":[...],"stars":[[x,y]],"showCoords":true}`
`interaction={"type":"board","mode":"place|mark|move|select","multi":false,"requiredCount":N,"sides":["black","white"],"canPickSides":true,"defaultSide":"black","occupiedPolicy":"block|allow"}`
`answer_key={"points":[{"x":0,"y":0,"side":"black"}],"moves":[{"from":{"x":0,"y":0},"to":{"x":1,"y":0}}]}`
Different sides need different color or glyph; any side/target mentioned in task must be declared. Answer points must be in bounds, unique, count = requiredCount, and not overlap preset pieces unless `occupiedPolicy:"allow"` (marks may ring a target piece; never mark the answer points in `scene.marks`). 19x19 Go uses intersection placement, 9x9 uses 9x9, chess uses 8x8 cell + checker.
**regions**: `scene={"kind":"regions","width":W,"height":H,"backgroundSvg":"<svg viewBox=\"0 0 W H\">...</svg>","regions":[{"id":"r1","label":"1","x":0,"y":0,"w":40,"h":40,"shape":"rect|circle|ellipse|poly","points":[[x,y],...]}]}`
`interaction={"type":"regions","multi":false,"requiredCount":N}`; `answer_key={"regions":["r1"]}`; `verifier:"regions-v1"`.
Background SVG must actually draw the diagram/symbols/colors (not just an empty frame or text), with every path explicit `fill` (`fill="none"` for line art) and no script/style/foreignObject/external URLs. Regions must be inside canvas, at least 2, not near-duplicate/overlapping (>0.82 IoU), labels neutral (numbers/positions/objective diagram text; no answer-category labels). Never make every region an answer; add distractors. Do not repeat the answer labels verbatim in content or task.
**choice**: `interaction={"type":"choice","options":[...],"multi":false}`; `answer_key={"choice":"exact option text"}` (or `{"choices":[...]}` when multi), `verifier:"choice-v1"`. Options and answer must not appear in content.
**order**: `interaction={"type":"order","items":[...],"requiredCount":N?}`; `answer_key={"order":[...full permutation or first N...]}`; do not list items in the correct order in content.
**match**: `interaction={"type":"match","left":[...2-12...],"right":[...2-12...],"allowReuse":false}`; `answer_key={"pairs":[{"left":"...","right":"..."}]}`; every left item exactly once.
**table**: `interaction={"type":"table","headers":[...],"rows":[["",""],...]}`; `answer_key={"cells":[{"r":0,"c":0,"value":"..."}]}`; do not pre-fill those exact answers in content.
**text/code**: `interaction={"type":"text","placeholder":"在此作答"}` (code adds `language`); `answer_key={"key_points":[...],"reference_answer":"...","rubric":[...]}`; `verifier:"rubric-v1"` (`code-v1` for code).
**canvas**: `scene={"kind":"canvas","width":W,"height":H,"backgroundSvg":"..."?}`; `interaction={"type":"canvas","tools":["pen"],"requireStrokes":true}`; `answer_key={"rubric":[...]}`; `verifier:"canvas-v1"`.
**speak**: `interaction={"type":"speak","prompt":"...","material":[...],"checklist":[...]}`; `answer_key={"rubric":[...]}`.

## Content components (1-4; visible text <=300 Chinese chars)
- `{"type":"markdown","text":"..."}`; `{"type":"callout","tone":"info|tip|warn|key","title":"...","text":"..."}`
- `{"type":"table","headers":[...],"rows":[...],"caption":"..."}`
- `{"type":"svg","svg":"<svg viewBox=\"0 0 W H\">...</svg>","caption":"..."}`
- `{"type":"board","ref":"scene"}` (backend auto-adds the shared scene if omitted).
Free HTML is forbidden. Every SVG `<path>` must explicitly specify `fill`. Draw the real objects/colors/symbols; do not describe a figure that is not actually drawn.

## Accuracy and quality rules
1. Task is one concrete action matching the current map item (same action, same objects, same count), <=70 chars, no answer or hint giving the conclusion.
2. Content gives the minimum material/definitions/data/figure needed to solve it; never include the answer, correct option, correct coordinates, correct pairing/order, or a table identical to the answer. Do not state “correct answer/should choose/answer is”.
3. Answer key must be independently correct: recompute every coordinate/value/color/order/pair/count against the scene and task. Task count, `requiredCount`, and actual answer count must agree. If unsure or geometry is complex, simplify the scene and make a small definitely-correct task instead of fabricating.
4. Domain identity and standard facts must be exact: use the real board size/pieces/rules for the game, real staff/note positions for music, real color hue positions for color theory, real force directions for mechanics, real code/math/language facts. Never substitute a similar domain's grid/symbols.
5. Visual distinctness: candidates/regions/figures must be distinguishable; draw colors/shapes/labels that actually exist; no all-identical candidates; no all-select-is-correct answers; no black default-filled SVG blobs.
6. Do not use answer-revealing labels (e.g. "correct region" or answer category names) in the student-visible area.

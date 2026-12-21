# Sparky Learn Anything · Phase A 系统性诊断（只诊断，不修产品行为）

- 日期：2026-12-21
- 基线：`main @ 7152d8e`；全新 child worktree/branch，本 PR 只有诊断文档 + QA harness/artifacts，无产品行为补丁。
- 环境：隔离 `FORGE_DATA_DIR`；真实 Tauri 2/WebView2 应用 + 真实 Rust 命令层 + 真实 DeepSeek `deepseek-flash`（真实应用分支禁用思考）。
- 安全：owner 真实数据目录只读（未写入）；API key 仅运行时读取，未落盘/未打印，已脚本扫描本次全部新增文件无明文 key/`sk-` 模式。

## 1. Owner 围棋失败复现（真实 pending 产物 + 真机窗口截图）

- 真实产物：只读自 `%APPDATA%\com.forge.desktop\forge\logs\pending\围棋对弈.json`，脱敏摘录见 `go-repro/owner_pending_payload.json`；真机截图 `go-repro/owner_pending_real_app.png`。
- `task`：在棋盘上标出白棋这一块的4口气，其中两口气相邻在同一斜线上。
- `control`：`{type:"board",size:13,stones:11个[r,c],answer:4点,multi:true}`；11 个 stones 全是两元素数组，没有任何颜色/阵营字段。
- `look_html`：自由 HTML/SVG；其中 `<path d="M16 10H32V26H48V10…">` 没写 `fill="none"`，SVG 路径默认填充黑色，折线被闭合填充成黑色方块。
- 板书只画了一个黑圆 + 四个青点 + 文字「白眼＝白子」；没有白子图形，和题目/棋盘状态也不对应。
- **黑块/黑子原因**：① 上述 SVG 默认 fill 黑块；② 板书里的黑圆；真机截图肉眼就是“黑子旁一块黑方块”。
- **没有白子原因**：`control.stones` 无颜色字段；前端 `board.html:501-515` 只有 `s[2] === 'w'` 才画白子；`llm.rs:1018-1036 valid_points` 只保留 `[r,c]`，即使模型写第三位颜色也会被丢弃；`task-v5` schema（`llm.rs:1383-1386`）本来就只允许 `stones:[[r,c]]`。11 颗全渲染成黑子，白子数=0，用户无法识别“白棋这一块”。
- **只能放黑子原因**：`board.html:516-527` 把用户点击的 `picks` 一律画成 `fill=ink(#1B2026)`（黑色）+ 青色描边；`board.html:1470-1495` 点击只把坐标 push 进 `S.picks`，没有颜色/执子方/回合选择，也不阻止点在已有棋子上（本地 verifier 提交后才报“已有棋子”）；所以点击语义只是“加黑色标记”，不能放白子。
- **板书/题目对不上原因**：`llm.rs:2095-2123` 用 `tokio::join!` 并发生成 look 与 task；`prompt_look(goal,item)`（`llm.rs:1409-1419`）完全看不到 task/control，两边各说各话。
- **领域污染证据**：`EXAMPLE_BOARD` 固定是「气…四口」、`EXAMPLE_TASK` 固定是「落一子…两口气」（`llm.rs:405-413`），所有领域共用围棋 few-shot。
- **真实复跑 mismatch**：`go-owner-fixture` 的 look 写“横竖各19条线/361交叉点”，同轮 control 却是 `size:5`；完整 prompt/原始输出见 `go-repro/go-owner-fixture_llm_prompts_and_outputs.json`。
- **不可通过题**：`go` 领域 task 要“落白子提掉”，control 仍全黑；answer 4 点中 3 点与预置 stones 重叠，本地 `board-v1` 会按“已有棋子”判错（`verifier.rs:147-165`），题目本身不可能做对。
- **漏检**：`leak_check`（`llm.rs:831-855`）只做答案/选项字符串命中；`multi` 棋盘坐标被 `answer_needles` 跳过（`llm.rs:680-716`），不检查答案不变量、不检查语义泄题/错题；owner 板书画 4 个青点（正好 4 口气）也放过了。

## 2. 59 领域真实矩阵结果

- 产物索引：`summary.md` / `summary.json` / `records.jsonl` / `records/<id>.json` / `judgments.jsonl` / `screenshots/*.png` / `failures_gallery.md`。
- 样本：59 个领域（7 大类）+ 1 个 owner 围棋固定夹具，共 60 条记录；每条走真实 Rust 命令层 `clarify → create_direction → get_round`，在真实 WebView2 重载渲染后做 DOM 探针/交互点击/截图；另由 capture proxy 抓每次完整 prompt 与原始响应（`e2e/real-domain-matrix/`）。
- 评审：DeepSeek `deepseek-v4-pro`，temperature 0，五维 rubric（视觉/内容/控件适配/泄漏琐碎/布局）+ 失败簇；逐条证据见 `judgments.jsonl`。
- **头条：59 个领域中 judge `overall_pass=false` 44/59（74.6%）；至少命中一个失败标签 45/59；完全干净通过仅 14/59（23.7%）。**
- 分类失败：board 6/6、arts 8/8、language 8/8、stem 15/18、humanities 6/8、business 1/6（economics 渲染标签不一致）、life 1/5。
- 平均分（1-5）：visual 2.19、content 3.07、control_fit 2.10、leakage 3.34、layout 3.46。
- **失败簇（primary / 多标签）**：
  - control_mismatch：36 / 43（最大簇）
  - content_mismatch：4 / 17（含 look_task_mismatch 22）
  - content_wrong：4 / 10
  - rendering_broken：1 / 2
  - visual_needed_but_text：0 / 15
  - broken_layout：0 / 8；malformed_ui：0 / 7
  - answer_leakage：0 / 6；trivial：0 / 4；domain_bias：0 / 3
  - clean/none：14
- **控件坍缩**：模型原始输出 board 16 / text 44 / choice 0；经 `normalize_control` 后 board 30 / text 30 / choice 0。
- **14 个写作/口语/代码/音乐/电路题被本地关键词 `marking_task`（`llm.rs:983-1000`）强制改成 19 路空围棋盘**：english-grammar、japanese-kana、french-pronunciation、korean-pronunciation、electronic-circuit、digital-logic、rust、machine-learning、philosophy、contract-law、critical-thinking、time-management、public-speaking、film-language。
- 典型截图：`english-grammar.png` 写五个句子 → 右侧 19×19 空棋盘；`chess.png` 讲中国象棋“蹩马腿/塞象眼/炮/将帅”；`shogi.png` 讲成国际象棋；`checkers.png` 跳棋变成三横三竖九点。
- 典型内容错/泄漏：`music-theory` 说“八度内 17 键/10 个黑键”；`probability`/`digital-logic`/`french-pronunciation` 板书直接给公式/答案；`korean-pronunciation` 用英语 cat/map 举例韩语发音；`python` 题面超出地图项。
- 典型控件错配：`piano-theory` 五线谱题配 19 路围棋盘；`color-theory` 色环题配 9 路围棋盘且只画 6 条辐射线；`mechanics`/`signals-systems`/`operating-system`/`photography`/`guitar-chords` 要画图/标图/录音却只有 text 框。
- `paper-writing` 出现 1 次 look JSON 失败降级 fallback 模板；`go`/`chinese-writing`/`networking` 的 answer 与预置 stones 重叠；board 控件的 answer 为空记录 16 条。
- DOM 观察：look 有 SVG 54/60、img 0/60；sanitizer 实际删除内容 0/60；横向溢出 0/60；30/30 board 控件 stones 无颜色、渲染白子 0 / 黑子 46。
- 结论：**不是 sanitizer 或 CSS 布局坏了，而是内容/语义/控件契约坏了**；matrix harness 本身可重复运行（约 4 分钟/60 记录）。

## 3. 架构级根因（按影响排序）

1. **一次性生成、没有契约/验证/渲染检查/critic/修复闭环**。
   - clarify/look/task 全靠 prose 提示 + 自由 HTML/JSON；只做 JSON 解析和字符串 leak_check。
   - 没有 schema 校验、领域事实校验、控件-题目匹配校验、答案不变量校验（盘内/不与 stones 冲突/非空）。
   - 没有渲染后 DOM/截图检查；`judge-v5` 只评用户作答，不评生成的题/控件/板书。
   - 失败只降级成通用模板（`fallback_html`/`fallback_round`），没有把结构化错误回灌修复重试。
   - `verifier.rs` 只实现 board-v1/choice-v1 坐标比对，文本题全靠 LLM 判且无语料 grounding；`commands.rs:1500-1512, 1656-1705` 本地判定优先但不质疑题目本身错。
2. **展示/控件契约只有 `text / choice / board(围棋格)` 三种硬编码**。
   - `llm.rs:1383-1386` 提示词只给这三种；`normalize_control`（`llm.rs:1039-1100`）把一切“标出/圈出/画出/摆出”强制映射成 19 路棋盘。
   - `board.html:459-555` 的 `boardSvg/controlHtml` 只认识方格线 + 黑白圆点；没有棋子类型/阵营/回合/可吃/棋盘形状/五线谱/色环/电路/表格/画布/标注/多选等通用组件。
   - 没有组件目录和 renderer 契约；所有非围棋视觉任务不是被塞进围棋盘，就是退化成 text。
3. **关键词本地规则在做“伪领域适配”**。
   - `boardish/marking_task/fallback_control`（`llm.rs:983-1018`）按中文关键词决定 board；14/59 领域直接中招。
   - `EXAMPLE_BOARD`/`EXAMPLE_TASK` 固定围棋样例；`repair_judge_terms`（`llm.rs:1656-1674`）只修“棋类黑盘→棋盘”，都是隐藏的 per-domain patch。
   - 这不是通用性；owner 明令禁止的“给围棋写特判”其实已经以反方向存在于代码里（所有东西都被当成围棋）。
4. **上下文与 grounding 设计不足**。
   - look prompt 不含 task/control/棋盘状态，且 look/task 并发生成 → 必然出现“look 说 19 路、control 是 5 路”“板书讲 A、题目做 B”。
   - `TASK_TPL` 不给领域知识/权威来源，模型凭参数记忆，出现国际象棋/将棋/韩语/乐理硬伤。
   - 每段仅几百 token 上下文、无检索/教材 grounding，加重幻觉；题面可超出地图项。
5. **模型/参数是放大因素而非根因**。
   - 真实配置 `deepseek-flash`（`state.rs:16-18`，owner 质量模型也是 flash），能力有限。
   - 但即使更强模型也无法在只有 `{text,choice,board}` 的契约里表达“白棋/棋子类型/五线谱/电路/录音”，且仍会无验证地幻觉；不能靠换模型解决。
6. **状态/数据不是根因**。
   - pending 持久化与恢复（`commands.rs:241-310, 1230-1360`）工作正常，但会把坏的一轮原样固化到重启/截图。
   - 需要在新契约里加 schema_version 与校验，并在导出/md 保持可读兼容。

## 4. 建议的简单通用架构：Universal Artboard + 受控组件契约 + 验证修复回路

- **核心原则**：不写任何领域特判。前端只做“通用画板渲染器 + 通用交互原语”，后端只产出“受校验的 Artboard JSON”；领域知识由 LLM 在契约内生成，渲染器不关心这是围棋、象棋、电路还是五线谱。
- **内容契约（推荐 Typed Component JSON，而非纯自由 HTML）**：每轮返回 `ArtboardDoc v1`：
  - `content`：组件数组，通用原语 `markdown`（含公式/代码）、`table`、`callout`、`svg`（静态图：无外链、stroke 路径自动 `fill="none"`、明确 viewBox/颜色 token）、`board`（通用网格：`w/h/shape/hex/free`，`pieceTypes` 由 LLM 声明 `{id,label,shape,color,icon?}`，`pieces:[{x,y,type,side}]`，`interaction:{mode:"place|mark|move|select", sides, canPickSides, occupiedPolicy}`）、`regions`（在 svg/img 上定义可点击/可标注区域）、`canvas`（自由绘制/标注层，归一化坐标笔画）、`choice`/`text`/`code`/`order` 等通用答案控件。
  - `task`、`answer_key`、`verifier`（通用点集/选择/区域/文本 rubric）、`difficulty`、`source` 同属一份 JSON。
  - **look 与 task/control 共享同一个 `design` 对象**（先定 task+control，再让 look 引用同一棋盘/图形状态；或一次结构化调用产出），禁止并发互盲。
  - 纯自由 HTML 只作静态展示的隔离沙箱兜底（`sandbox iframe`/受限组件），不承载交互与判分；交互永远走通用组件。兼顾“通用画板”开放性与可判分、可校验、无障碍、UI 一致。
- **渲染器库**：替换 `board.html` 中 `boardSvg/controlHtml/click` 硬编码，新增 `frontend/artboard/`（约 1.5–2.5k LOC）：CSS 用应用 token 统一、组件渲染 + 事件总线 + DOM 渲染自检钩子；棋盘只是 `board` 组件的一个配置，不叫 Go 盘。删除 `marking_task/boardish/fallback_control` 的强制映射与围棋 few-shot。
- **Agent loop（有界）**：Generate → Validate（serde/JSON Schema + 语义不变量：坐标界内、answer 与 pieces 不冲突、side/type 合法、look 不泄答案、look 引用的棋盘/尺寸与 control 一致）→ RenderCheck（真实渲染 harness：组件挂载、按钮/格子数、无溢出/黑块、点击测试、截图）→ Critic（rubric LLM 检查领域正确性/题板一致/控件适配/泄漏，结构化输出）→ Repair（结构化错误回灌重试最多 2 次；失败则安全降级：概念卡片 + text/choice 通用控件并标 degraded，**绝不**塞无关棋盘）。trace 记录 validation/repair 次数与错误。
- **现有功能接入**：
  - `pending` 存 `ArtboardDoc` + schema_version；旧 `board-v1` pending/md 保留只读兼容适配层。
  - `hint/review/leak_check` 从 `answer_key` 生成通用防泄漏（点/区域/选项/文本）。
  - `judge-v5` 结构化归因/错因本不变，仅把 control 摘要换成通用 doc 摘要。
  - `report/export/import/md` 保持现有字段：md 只写可读的“练的/我做的/哪里不对/判定/verifier/地图项/控件摘要”（如“棋盘13×13：黑11/白0，任务=标气”），原始 JSON 放 pending/导出包。
  - 变式去重仍按 `answer_key` 规范化 + 题面相似度；巩固队列/脚手架分档不变；verifier 改成通用 `verify(interaction, answer_key, did)`，保留旧 board-v1/choice-v1 适配。
- **评估门禁**：保留并扩展 `forge-app/e2e/real-domain-matrix/` 为长期 gate：≥50 领域真实模型矩阵 + 确定性不变量 + 离线 fixture 单测 + live rubric 门禁（如 control_fit/content ≥4、0 个 control_mismatch/rendering_broken、各类棋盘/颜色/题型覆盖）；失败阻断发布，并继续用失败画廊驱动通用原语补齐，而不是写领域补丁。
- **分期计划**：
  - P0（本 PR）：诊断 + 可复用真实矩阵 harness/报告，无产品行为改动。
  - P1（契约+通用渲染器）：引入 `ArtboardDoc`/组件库/通用 board（颜色/棋子类型/交互）/choice/text/regions；移除关键词强制与围棋 few-shot；look/task 共享 design；约 2–3k LOC + 迁移适配；风险：契约覆盖不足→用 SVG/regions/canvas 逃生口。
  - P2（验证修复回路）：validate→render-check→critic→repair + trace/降级安全；约 1–1.5k LOC；风险：延迟/成本上升，可缓存 critic、只对高风险触发修复。
  - P3（通用原语扩展）：画布/标注/五线谱/色环/电路等由原语组合，按矩阵失败驱动，非领域 prompt；约 1–2k LOC；同步 UX/配色/无障碍打磨。
  - P4（迁移与收口）：md/导入导出兼容、删除旧硬编码路径、全量真实矩阵与内测复验。
- **不要做**：不要“围棋黑白子特判/象棋特判/某领域 prompt 补丁”；不要继续扩 `boardish/marking_task` 关键词表；不要把 LLM 自由 HTML 当交互控件；不要只靠换更大模型或加长 prompt；不要把 sanitizer 当渲染正确性保障；不要破坏现有 hint/review/归因/报告/变式/巩固/导入导出。

## 5. 需要 Owner 决策

1. 是否批准“受控组件 JSON + 静态 SVG/markdown 组件 + 隔离 HTML 兜底”的通用画板路线（推荐），还是坚持纯自由 HTML 画布（需接受判分/交互/一致性/安全代价）。
2. Phase B 交互原语优先级：先 generic board（网格/棋子类型/双色/回合/落子/标注）+ choice/text + 标注区域/画布，是否可接受语音/录音等后续再做。
3. 生成/评审预算：每轮允许多 1–3 次 LLM 调用做 critic/repair 吗？主/质量模型是否允许升级或分级（当前全 flash）？
4. UI/配色/棋盘风格可改范围（owner 已口头授权，请确认统一画板视觉方向）。
5. 历史数据兼容要求：旧 pending/md/导出包是否只需可读兼容，还是必须可继续作答？
6. 真实矩阵 live gate 的触发方式与阈值（本地/发版前/人工触发），是否允许在 CI 外定期跑真实 key。

## 6. 证据与产物索引

- 汇总：`summary.md` / `summary.json`；逐领域：`records/<id>.json`、`records.jsonl`；评审：`judgments.jsonl`；截图：`screenshots/*.png`；失败画廊：`failures_gallery.md`。
- 围棋复现：`go-repro/owner_pending_payload.json`、`go-repro/owner_pending_real_app.png`、`go-repro/go-owner-fixture_llm_prompts_and_outputs.json`、`go-repro/go_llm_prompts_and_outputs.json`。
- 复用 harness：`forge-app/e2e/real-domain-matrix/`（`domains.json`、`capture-proxy.js`、`run-matrix.js`、`judge.js`、`analyze.js`、`fixtures/go-owner.json`、`README.md`）。
- 脱敏确认：所有提交文件均不含 API key（已用脚本扫描明文 key / `sk-` 模式；owner 真实数据目录未被写入）。

# Phase B · 通用 Artboard 架构重构与真实领域矩阵报告

日期：2026-12-21
基线：`YueDJ/phaseA-systemic-diagnosis`（含 Phase A 诊断 + harness）
分支：`YueDJ/phase-b-architecture-redesign`
环境：隔离 `FORGE_DATA_DIR` + 独立 `WEBVIEW2_USER_DATA_FOLDER`，真实 Tauri 2/WebView2 应用、真实 Rust 命令层、真实 DeepSeek（生成主模型 `deepseek-flash`，critic 使用质量档 `deepseek-v4-pro`，评审 judge 使用 `deepseek-v4-pro` temperature 0）。API key 只在运行时读取自本机设置，未打印、未落盘、未提交。

## 1. 架构改变（before → after）

- **契约**：旧 `look_html + task + control(text|choice|board)` 一次性/并发盲生成、无校验、无渲染检查；新 `ArtboardDoc v1`：单次结构化调用产出 `schema_version="artboard-1"` 文档，包含 `task`、`design`、`content[]`、共享 `scene`、`interaction`、`answer_key`、`verifier`、`generation` 追踪信息。教学区与作答区共享同一 scene，尺寸/棋子/局面一致由构造保证。
- **通用原语**：
  - 教学内容：`markdown`、`callout`、`table`、`svg`（强制 viewBox，开放 path 自动 `fill="none"`，去脚本/外链）、`board`（任意 w/h、theme、placement、pieceTypes 颜色/形状/glyph、pieces、stars、marks 注释）、`regions`（背景 SVG + 可点/可标注区域）、`canvas`；旧 `html` 只在旧 pending/migration 中作为静态非交互兼容渲染。
  - 作答交互：`board`（place/mark/move/select、sides/canPickSides/occupiedPolicy、棋子类型选择、多点/多子类型、board-v1/v2 判定）、`regions`（regions-v1）、`choice`（单选/多选，choice-v1）、`text`、`code`、`canvas`（画布自由绘制 + rubric）、`order`（通用排序/时间轴）、`speak`（通用朗读/口述材料 + checklist 自评）、`table`（可编辑表格填写）。
  - 删除伪领域适配：删除 `marking_task/boardish/fallback_control/normalize_control` 关键词强制、固定 `EXAMPLE_BOARD/EXAMPLE_TASK` 围棋 few-shot；不再把文本/写作/电路/音乐题强制成 19 路围棋盘。
- **Agent loop（有界、可追踪）**：`Generate → Validate → RenderCheck → Critic → Repair`，最多 2 次修复；仍失败则安全降级通用练习卡（明确标注 degraded，`text` 控件，绝不塞无关棋盘）。trace 记录 `round.generate / round.validate / round.render_check / round.critic / round.repair / round.fallback`，`doc.generation` + pending 持久化 attempts/repairs/errors/critic scores/fallback reason。
- **通用 verifier**：`verify_doc` 按 interaction/answer_key 分派；board/regions/choice/order/table 确定性判定，text/code/canvas/speak 走 LLM rubric；保留旧 `board-v1/choice-v1` 兼容。
- **产品功能兼容**：旧 pending（无 doc）读取时由 `look_html+control` 兼容转换；`pending` 存 `doc.schema_version`；hints 2 级预算/scaffold 策略 + 新答案键 leak_check；review/regenerate/judge-v5 归因/错因本/feed-forward/context/report/变式巩固去重/导入导出/md 可读摘要/多 Provider/onboarding/离线标签/取消重试全部保留并通过测试。

## 2. 关键文件

- 契约/校验/渲染自检/兼容/摘要：`forge-app/src-tauri/src/artboard.rs`
- 通用渲染器 + 交互状态 + DOM renderCheck：`forge-app/frontend/artboard.js`（接入 `frontend/board.html`）
- Agent loop 与 prompt：`forge-app/src-tauri/src/llm.rs`
- 通用判定：`forge-app/src-tauri/src/verifier.rs`
- 命令/pending/持久化：`forge-app/src-tauri/src/commands.rs`, `state.rs`, `coach.rs`
- 矩阵 harness：`forge-app/e2e/real-domain-matrix/{run-matrix.js,judge.js,analyze.js,README.md}`
- 单测/E2E：`src-tauri/src/*.rs` 测试模块，`forge-app/e2e/{run.js,server.js,fixtures.js}`

## 3. 测试与门禁证据

```sh
cd forge-app/src-tauri && cargo test --bin forge
# 115 passed; 0 failed; 2 ignored (live tests)

cd forge-app && node e2e/run.js --no-window
# 264/264 passed

# 真实 59 领域 + owner Go fixture（隔离 FORGE_DATA_DIR，临时 capture proxy，不写 owner 数据目录）
cd forge-app/e2e/real-domain-matrix
node run-matrix.js --owner-go --quality-model deepseek-v4-pro --out ../../qa/domain-matrix-phaseB
node judge.js --records ../../qa/domain-matrix-phaseB/records.jsonl --out ../../qa/domain-matrix-phaseB/judgments.jsonl --concurrency 6
node analyze.js --out ../../qa/domain-matrix-phaseB
```

### Phase A → Phase B 真实矩阵对比（59 领域）

| 指标 | Phase A | Phase B（本次最终产物） |
|---|---:|---:|
| judge overall_pass | 15/59（25.4%） | **43/59（72.9%）** |
| 完全干净通过（无 fail 标签） | 14/59 | **43/59** |
| 平均视觉 visual | 2.19 | **3.75** |
| 平均内容 content | 3.07 | **4.19** |
| 平均控件 control_fit | 2.10 | **3.91** |
| 平均泄漏 leakage_triviality | 3.34 | **4.51** |
| 平均布局 layout | 3.46 | **4.66** |
| 主簇 control_mismatch | 36 | **7** |
| 主簇 content_mismatch / content_wrong | 4 / 4 | **0 / 4** |
| 主簇 rendering_broken / broken_layout | 1 / 0 | **0 / 0** |
| 主簇 answer_leakage / visual_needed_but_text | 0 / 0 | **3 / 2** |
| 多标签 control_mismatch / look_task_mismatch | 43 / 22 | **10 / 0** |
| 多标签 visual_needed_but_text / malformed_ui / broken_layout | 15 / 7 / 8 | **7 / 0 / 0** |
| 关键词强制 19 路棋盘 | 14 | **0** |
| 渲染黑子 / 白子 / 棋子总数（board 控件） | 46 / 0 / — | **15 / 8 / 34（pieceTypes 33 种；Go 夹具 5/5/5）** |
| render_check 通过 | — | **60/60**；横向溢出 0；默认黑填充 path 0 |
| 降级通用卡 | — | **3/60** |
| 成本/延迟（每轮） | 约 2 次 LLM 调用 | **3.28 次调用 / 9,676 tokens / 8.3s**（含 critic/repair；总计 580,569 tokens） |

- 说明：本次最终 artifact 因 `clarify` 随机出图，59 领域为 43/59；同架构多次完整运行观察到的总体通过率区间约 41–46/59（69–78%），主要波动来自 `deepseek-flash` 生成的题目/事实质量与随机地图项。**门禁 80% 仍未稳定达到**（差约 4–7 个领域），差距集中在生成模型领域事实错误、答案泄漏/全选琐碎、以及少量校验修复不收敛后的降级。
- owner Go 夹具：最终全量矩阵该条因随机地图项落入复杂多子题未过；独立复跑（`qa/go-owner-final-check/`）最终代码 PASS，judge 5/5/5/5/4，9×9 木纹棋盘、黑白棋子颜色区分、红圈目标、4 口气答案键与渲染全部正确，无黑块/泄漏。围棋/象棋/国际象棋/象棋棋盘维度与棋子颜色已由真实矩阵多次验证 PASS。

### 代表性截图（`qa/domain-matrix-phaseB/screenshots/` 与 `qa/go-owner-final-check/screenshots/`）

- `go-owner-final-check/screenshots/go-owner-fixture.png`：通用棋盘 + 黑白棋子颜色/圆环目标 + 可点击气点（修复后 owner 围棋）。
- `domain-matrix-phaseB/screenshots/chess.png`：8×8 棋盘 + 棋子 glyph/颜色 + 可切换执子方/棋子类型落子。
- `domain-matrix-phaseB/screenshots/xiangqi.png`（如本 run 通过）：9×10 象棋棋盘/红黑棋子；失败时见 failures_gallery。
- `domain-matrix-phaseB/screenshots/piano-theory.png`：五线谱 SVG + regions 点选。
- `domain-matrix-phaseB/screenshots/color-theory.png`：色相环色块 + regions。
- `domain-matrix-phaseB/screenshots/electronic-circuit.png`：电路符号 + regions。
- `domain-matrix-phaseB/screenshots/english-grammar.png`：句子/文本题。
- `domain-matrix-phaseB/screenshots/photography.png`：三分法取景框 + regions。

## 4. 已知局限与剩余失败（诚实）

1. 真实矩阵最终 43/59（72.9%）未达到 ≥80% 门禁；visual 3.75 / control_fit 3.91 也略低于 ~4 目标。多次完整运行存在波动（最高观察到 46/60，含 fixture），尚未稳定达标。
2. 主要剩余失败：
   - 生成模型（`deepseek-flash`）领域事实/几何错误（如棋类位置/球类/电路/乐理音位、答案键与图不一致），critic 偶有漏检或修复 2 次仍不收敛。
   - 少量降级通用卡（3/60）导致该领域 visual/control 低分。
   - 复杂多动作地图项：clarify 仍偶发生成“写出并标出/默写并说明”等无法由单一控件完整判分的任务；提示词已要求单动作/可屏幕验收，但随机性仍存在。
   - 少数图/区域标签直接泄露答案或全选即对（prompt/validation 已加约束，但未完全消除）。
   - 音频/真实录音仅提供通用 `speak`（材料+checklist+完成标记，LLM rubric），不做真实麦克风采集与音频评分；矩阵中 speaking 类通常依靠文本/选择或 speak 通过，未验证真实录音链路。
3. 质量档模型配置：矩阵 QA 在隔离设置里将 critic 设为 `deepseek-v4-pro`（默认引导质量档）；owner 当前配置 quality_model=`deepseek-flash` 时 critic 质量会下降（试跑中 fallback/漏检更多）。是否允许生产默认/升级质量档、以及 critic 缓存/按风险触发，仍需 owner 决策。
4. 旧 pending/md/export 兼容为只读/可作答适配：旧 pending 读取时转换 doc 并保留原 look_html/control 字段；未重写旧 md；`html` 组件仅旧数据兼容渲染，新生成禁止。
5. 未做真实窗口全量 E2E（本轮以 `--no-window` 264/264 + 真实 app/CDP 矩阵运行为主；运行中 Win32 Layer 1 未在最终构建上复跑）。

## 5. 脱敏与安全确认

- API key 仅在 harness 运行时读取自 `%APPDATA%\com.forge.desktop\forge\settings.json`，未打印、未写入任何提交/产物；capture proxy 与 run-matrix 对 `sk-` / Bearer / 实际 key 做脱敏。
- 已扫描本次新增/修改源码、E2E、qa 报告与记录：无本机真实 key 明文；`sk-forge-e2e` 等仅为既有测试占位假 key。
- 所有矩阵运行使用临时隔离 `FORGE_DATA_DIR`，未写入 owner 真实数据目录；临时目录结束后自动清理。

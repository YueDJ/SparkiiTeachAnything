# Phase C 报告：通用架构收敛、验证器/审查回环强化与 59 领域矩阵复核

日期：2026-02（Phase C follow-up，PR #11 同一分支 `YueDJ/phase-b-architecture-redesign`）
基线：Phase B（`qa/domain-matrix-phaseB/`）整体通过率 43/59 (72.9%)；本轮未改任何领域专属分支/提示/关键词映射，仅改通用契约、原语、提示自检/评审/修复回环、通用确定性 lints 与 QA 评审口径。

> **Phase D 更新（2026-02 后续）**：owner 已明确所有模型（生成/critic/修复/评审/QA）统一使用 `deepseek-flash`，默认质量模型已改为 `deepseek-flash`；Phase D 回退记录、小集合实验结果与全 Flash 确认见 `qa/domain-matrix-phaseD/REPORT.md`。本报告保留 Phase C 历史结果（当时 critic/repair/judge 使用旧质量档模型），不再作为当前默认配置。

## 1. 结论（诚实汇报）

- **目标门槛未稳定达成**：要求 59 领域连续两次完整运行 `overall_pass ≥ 48/59 (80%)`；本轮最终代码连续两次完整运行（同一 `--owner-go --quality-model 旧质量档模型` 配置）为 **43/59 (72.9%)** 与 **42/59 (71.2%)**，未达到 80%。
- 结构性失败簇已明显收敛：fallback 1–2/60、render_check 60/60、overflow 0–1、默认黑块 SVG 0–1；`look_task_mismatch` 0–2；`answer_leakage` 7–12（仍偏高）；主要失败变为**内容材料不完整 / 领域事实与答案键错误 / 提示直接泄露答案**。
- 亮点：owner Go fixture 在第二次运行通过；`fix` 类（requiredCount 自动对齐、lints 放宽、last_valid 兜底）消除了大部分 generic fallback。
- 实验记录：启用“事实核验二次调用（fact_critic）”会显著增加调用/时延且修复成功率低（trial3 9/22，RunA 33/59），最终**关闭**；把生成也切换到 quality model（旧质量档模型）实验 RunD 为 37/59、时延/Token 翻倍且更差，**已回退**为 flash 生成 + 旧质量档模型 评审/修复。所有实验目录已清理，仅保留本报告两次最终完整运行产物。

## 2. 两次连续完整运行结果（最终代码）

配置：`cd forge-app/e2e/real-domain-matrix && node run-matrix.js --owner-go --quality-model 旧质量档模型 --out ../...`；隔离 `FORGE_DATA_DIR`；API key 仅运行时从本机 settings 读取，不写入/打印。判分用 `judge.js --model 旧质量档模型`（temperature 0，只给用户可见/渲染观测，不把隐藏 `answer_key` 本身算泄漏）。

| 指标 | Phase B 基线 | Run 1 (`run1/`, runC) | Run 2 (`run2/`, runE) |
|---|---|---|---|
| 领域通过 | 43/59 (72.9%) | **43/59 (72.9%)** | **42/59 (71.2%)** |
| owner Go fixture | PASS | FAIL（随机生成局面气数矛盾） | **PASS** |
| visual 平均 | 3.75 | 3.73 | 3.81 |
| content 平均 | 4.19 | 3.95 | 4.15 |
| control_fit 平均 | 3.91 | 4.24 | 4.25 |
| leakage 平均 | 4.51 | 4.07 | 4.22 |
| layout 平均 | 4.66 | 4.64 | 4.69 |
| fallback | 3/60 | 2/60 | 1/60 |
| render_check 通过 | 60/60 | 60/60 | 60/60 |
| 布局溢出 | 0 | 1 | 0 |
| 默认黑块 SVG | 0 | 1 | 0 |
| LLM calls/round | 3.28 | 4.08 | 4.17 |
| tokens/round | 9,676 | 14,370 | 15,383 |
| 时延/round | 8.3s | 10.6s | 11.8s |
| 总 tokens | 580,569 | 862k | 923k |

- 单标签主簇：Run1 `content_mismatch 8 / control_mismatch 3 / answer_leakage 4 / content_wrong 1`；Run2 `content_mismatch 10 / control_mismatch 4 / answer_leakage 3`。
- 多标签问题：Run1 `content_mismatch 12, answer_leakage 12, control_mismatch 7, visual_needed_but_text 4, content_wrong 3, trivial 2, look_task_mismatch 2, other 1`；Run2 `content_mismatch 13, control_mismatch 10, answer_leakage 7, visual_needed_but_text 3, trivial 2, content_wrong 2`。
- 交互类型：Run2 覆盖 board/regions/text/table/order/match/speak/code/canvas，说明通用原语族可用（具体分布见 `run2/metrics.json`）。
- 两次运行都未达到 48/59，且结果存在随机波动（生成内容/地图项随机 + 模型判断随机）；不是“稳定 80%”。

## 3. Phase C 通用架构改动（无领域特判）

### 3.1 通用原语与契约（`src-tauri/src/artboard.rs`、`frontend/artboard.js`、`frontend/board.html`、`verifier.rs`）
- 新增通用 `match` 交互原语（左右配对）：normalize/validate/answer_key/verifier `match-v1`/render_check/frontend UI（每个左项下拉选择右项）/E2E 覆盖；用于“配对/连线/归类”类任务，避免硬塞进 choice/regions。
- SVG 解析/几何 lints：支持结构化对象 SVG（viewBox+shapes/elements、snake_case 属性、label/square 等别名）转合法 SVG；检查 NaN/Infinity、rect 宽高、越界、文本越界；校验 viewBox 与形状数量。
- 通用校验/自动修正：
  - board 重复棋子去重；`requiredCount` 与实际答案数量自动对齐（修复常见 off-by-one 导致 fallback）；
  - regions：区域数量≥2、背景几何/填充检查、答案全选即对（trivial）拒绝、答案 ID 去重、答案标签顺序泄露检测、可疑标签中性化（干扰/正确/错误/答案等→A/B/C）、区域越界 clamp、非答案近重复区域丢弃；
  - order：`requiredCount`/子集排序支持、编号/单字母不透明条目检测、通过 content table 自动映射条目与答案；
  - 任务—控件对齐 lints：`marking_requires_visual`、`task_requires_text_input`（带视觉动作/写作豁免，避免误杀）、`speak_task_mismatch`、`interaction_mismatch_item`（带视觉动作豁免）、`task_extra_output`（只拦明确“并/再写出”等复合输出）、`color_visual_missing`、`visual_missing`（写作题豁免）；
  - 泄漏检测与自动脱敏 `auto_redact_leak`：覆盖 content/占位/示例提示/表格（match 配对表、recall 多行表、regions 答案标签序列/rows 命中答案表、order 答案序列分隔形式）、中性占位符（含数字/=/→/长示例/多括号/“例如”等时清空）。
- 通用 verifier 补全：`verify_doc` 支持 board/regions/choice/order/speak/table/match/canvas/text/code 及 legacy；确定性判定 `match-v1` 在前后端一致。

### 3.2 生成/验证/评审/修复回环（`src-tauri/src/llm.rs`）
- 强化单一生成提示：加入输出前自检清单（答案键重算/数量一致、内容材料完整、控件适配、图形与答案一致、禁止学生可见泄漏）；clarify 提示加入单动作地图项约束、屏幕可完成动作、避免不确定数字/变体歧义；clarify 增加 `map_item_issue`/`clarify_map_issues` 与一次重试（外部物理操作/复合动词/过长项拦截），并记录 trace。
- 强化 Critic 提示（单次 quality model 调用）：增加“独立重算 answer_key（不得只复述文档）”“内容材料完整性（题面要求根据/阅读/观察的材料必须在 content/图中提供）”“地图项—task—控件逐动作对齐”“答案键隐藏不算泄漏、只有学生可见内容泄露才算”“图形/SVG/棋盘/区域几何必须与题面一致”等规则；同时把确定性 render 摘要传入 Critic；`parse_critic` 不再因单一 serious label 自动失败，避免无实质问题的过度失败。
- 修复回环：max 2 次修复、修复调用使用 quality model；修复失败达到上限时优先接受 main-critic-approved doc → 任意 deterministic-valid doc → 最后才 generic concept-card fallback；新增 trace `round.critic degraded / accept_best_candidate`；取消/空响应按 retryable 处理；修复/评审错误信息分类清晰。
- 关闭无效的 fact_critic 二次调用（降低 2–3 次调用与 5–8s/round，且修复成功率低）；保留相关代码仅为可复用模板，不影响路径。
- 兼容性保持不变：legacy pending 迁移 `from_legacy`、旧的 `control` 兼容、导出/导入/报告/错因本/变体/多 provider/onboarding/离线标签/取消重试/日志轮转等 D1–D5 功能均保留。

### 3.3 测试与 QA harness
- Rust 单元测试新增：match 原语/校验、结构化 SVG 转换、auto_redact、order-table 映射、speak/trivial lints、clarify 地图项 lint 等 → **`cargo test --bin forge`：118 passed; 0 failed; 2 ignored**（Phase B 115 → +3）。
- 前端 E2E 新增 match 交互完整链路（2 个下拉、match-v1 本地判定、无 JS 错误）→ **`node e2e/run.js --no-window`：266/266 passed**（Phase B 264 → +2）。
- `judge.js`：从 judge prompt 移除 generation/validation_errors/llm_call_summary 等非学生可见调试信息，避免审阅被生成日志干扰；明确 answer_key 为隐藏判分键，不把其本身算泄露；明确内容材料完整性/地图项动作对齐口径。
- 说明：headless Chromium 真实窗口 E2E 在本环境仍存在环境性 page crash（Phase B 已出现），本轮未将其计入通过；无窗口 E2E 266/266 全过。

## 4. 剩余失败类别与根因（Run2 样例，详见 `run2/failures_gallery.md` 与 `judgments.jsonl`）

1. **内容材料不完整 / 题面依赖的材料缺失（content_mismatch 主因，10/59）**
   - 例：algorithms 要求写查找返回规则但降级/缺数组材料；negotiation 只给四类定义没有四句还价文本；philosophy 只给定义没有 A-D 四段文字；junior-math/mechanics 表格列/已知量缺行；psychology/english-speaking 题面数量与材料不一致。
   - 根因：flash 生成常把“题面/评分 rubric”写全，但漏掉具体阅读/数据/图/代码材料；critic 现已能检出，但修复模型在 2 次内常改不完整或直接触发 lints/回退。属于通用生成完整性问题，不是某领域特判能解决。
2. **领域事实/答案键错误（content_wrong/content_mismatch，约 2–4/59）**
   - 例：junior-math 最大数算错；electronics/circuit 图形符号/区域不符；color-theory 色相环扇形绘制错位；piano/psychology answer regions 与图/规则矛盾。
   - 根因：flash 对几何/符号/计算/棋盘规则的知识与自检能力有限；v4 critic 可发现部分但修复常无法一次改对；把生成切到 旧质量档模型 实验反而整体通过率降到 37/59 且时延/Token 翻倍，说明不是简单换模型能解决。
3. **答案泄漏/提示过明（answer_leakage 3–4 单标签，多标签 7–12）**
   - 例：piano-theory/color-theory callout 写出“中央C在第一条加线/三原色红黄蓝”；film-language/order 表格按答案顺序列全；psychology/gardening 图注直接标出目标；philosophy/contract-law 选项说明直接暴露正确项。
   - 根因：模型倾向在 content/callout/图注中“先讲规则/给提示”，而题目正是考该规则；auto_redact 能删除含答案 needle 的组件/表格，但图内文字、区域标签与规则性提示仍易漏；需要更强的通用“题干—提示分离”生成策略/渲染层去标签化，而不是领域特判。
4. **视觉/控件适配残余**
   - 例：junior-math 数轴用 board 网格；english-speaking 地图项点音素但用 speak；electromagnetism 多问只做单选；calligraphy 米字格空白；film-language 分镜用抽象几何。
   - 根因：flash 对“通用原语到题型”的映射仍会选错原语或图过于抽象；新增 lints 已拦截明显不匹配并触发修复，但修复 2 次内不一定收敛。
5. **Fallback 仅 1/60**：generic fallback 已不是主要问题；但随机 owner Go fixture 在 Run1 失败（棋盘气数/答案矛盾），Run2 通过，说明 go 局面自洽性仍受随机生成影响。

## 5. 建议（供 owner 决策）

- **默认 quality model 建议设为 `旧质量档模型`（用于 critic/repair）**：本轮矩阵即 `--quality-model 旧质量档模型`；如果保持 `quality_model=deepseek-flash`，critic/repair 能力会明显下降（当前架构下 critic 是防止错误/泄漏的核心闸门）。可考虑新安装默认 quality 用 旧质量档模型，或至少首次/高风险题（视觉/棋类/公式/多步）自动升级质量模型；不建议把初始生成也默认切到 旧质量档模型（RunD 实测 37/59 更差且成本翻倍）。
- 若严格追求 80% 门槛，下一步需要的是**更强的通用内容生成/自检协议**（例如两阶段：先产出“材料+可验证答案草稿”，再渲染成 ArtboardDoc 并强制由确定性/领域无关校验交叉检查；或对答案键做结构化重算字段），而不是继续增加领域提示或放松 judge。当前架构已经把“渲染/控件/fallback/泄漏-lints”做到较稳，瓶颈转移到模型内容事实与材料完整性。

## 6. 复现命令与产物

```bash
cd forge-app/src-tauri && cargo test --bin forge          # 118 passed, 0 failed, 2 ignored
cd forge-app && node e2e/run.js --no-window               # 266/266 passed
cd forge-app/e2e/real-domain-matrix
node run-matrix.js --owner-go --quality-model 旧质量档模型 --out ../../qa/domain-matrix-phaseC/runX
node judge.js --records ../../qa/domain-matrix-phaseC/runX/records.jsonl --out .../judgments.jsonl --concurrency 6
node analyze.js --out ../../qa/domain-matrix-phaseC/runX
```

产物：`run1/`、`run2/`（summary.json/md、metrics.json、judgments.jsonl、failures_gallery.md、raw_index.json、6 张代表性截图）。API key 未写入任何产物；矩阵使用隔离 `FORGE_DATA_DIR`，未触碰 owner 真实数据目录。

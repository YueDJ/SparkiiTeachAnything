# Phase F 报告：Pi Agent Runtime 对比实验与 Phase E 根因分析（全 Flash）

日期：2026-02（Phase F，PR #11 同一分支 `YueDJ/phase-b-architecture-redesign`，基线 `b316c51`；不合并、不改产品默认）
模型策略：**所有模型仅 `deepseek-flash`**（Pi runtime 模型 `deepseek/deepseek-flash`、Rust legacy 默认、judge 全部 Flash；全实验无 v4-pro）。
预算：本 session 总计 **409,840 tokens**（≤ ~500,000）；全量 59 领域矩阵 **0 次**。所有捕获模型调用均为 deepseek-flash；新增文件已做 key/token 扫描，无密钥落盘。

## 1. 结论摘要

- **Agent Loop 概念本身没有错**：换用真正的 Pi agent runtime（原生多轮工具调用 + 本地 validate/compute 工具 + 硬边界）后，9 条固定小集合从 Phase E 的 **2/9** 回到 **5/9**（与 legacy 保存基线 **5/9 持平**，高于 embedded 3 条），go-owner fixture 也从 FAIL 恢复为 **PASS**；9/9 都产出了通过确定性校验的 ArtboardDoc，0 条 fallback、0 次协议解析失败。
- **Phase E 的失败主要是不完整实现 + 预算几何，而不是 concept 错误**：Phase E 有 9/40 步（22.5%）被严格 JSON 协议 parser 吃掉；每步重发 ~5.1k 模板前缀；28k/轮预算下 5/9 条在 final critic 前耗尽，丢掉了 legacy 最稳定的 critic+repair 质量门；工具使用浅（validate 17 / run_js 2 / check_leak 0 / critic 0）且整篇重写震荡。
- **但 Agent Loop 不是免费提升，也不足以成为默认路径**：Pi 5/9 只是与 legacy 持平且通过集合不同（Pi 修好 mechanics，但丢掉 color-theory；philosophy/piano/film 仍失败）；平均分互有高低、延迟更高（end-to-end ~19.5s vs 13.1s）、token 比 legacy 生成侧 +14%（总 token +3.8%）。**模型能力 + 工具/检查器深度**（deterministic lint 检查不到领域事实/几何对齐/材料完整性）仍是硬瓶颈。
- **建议**：保持 legacy 为默认，Agent Loop 继续 opt-in；不要把 Pi/Node runtime 嵌入产品；优先修内嵌 Rust loop 的预算/协议/上下文经济学 + 结构化最小修复 + 独立 critic/checker 工具，并用固定输入重复采样（2 次/领域）先证明稳定胜出，再申请全量 59 领域预算。

## 2. Phase E 失败机制根因分析（concept vs implementation vs model/tools）

基于 `qa/domain-matrix-phaseE/` 保存的 after1/smoke 证据重新核对：

| 维度 | 事实/证据 | 判定 |
|---|---|---|
| 自定义动作协议 vs flash shorthand | 40 个 agent step 中 **9 个 parse_error（22.5%）**，6/9 条至少 1 次；模型输出 `{"type":"run_js",...}` 被当非法格式，每次白烧 ~5.5–6k tokens、不执行工具也不推进文档。after1 后补了容错但按预算未重跑 | **实现缺陷（protocol/parser）** |
| 上下文/提示经济学 | 每步重发完整 ~5.1k-token `ARTBOARD_TPL`；单 call 平均 4,850 tokens；agent 平均 4.44 步 + critic ~5.5k。28k/轮 cap 下 **5/9 停在 token_budget**，`last_critic=null`，round.critic 仅 4 次（baseline 每轮都有 critic/repair） | **实现缺陷（预算几何/无持久系统前缀缓存）** |
| 工具使用浅 | after1 工具计数：validate 17、run_js 2、check_leak 0、critic_feedback 0；多数在“validate→整篇重写→validate”循环，rewrite 在 token 压力下修一处坏一处（go-owner 气答案、negotiation 对齐、junior-math 目标错位、mechanics/color/film 图形或事实错） | **实现 + 工具设计不足** |
| 模型能力 | flash 能基本遵循 JSON 动作协议，但多步规划/整篇改写时领域事实与图形自检不可靠；写完 JS 自检深度不足；Phase E 9 条里仍有 4 条最终是领域语义/图形错误而非 lint 可捕获 | **模型能力 + 检查器不足** |
| 工具设计 | 确定性 validate/render_check 能抓 schema、越界、泄漏、少数组件/区域结构问题，但抓不到“答案键物理/棋理/乐理/色相几何错”“材料缺失”“图形实际画错”；没有独立重算器/critic 工具在预算内运行 | **工具设计/深度不足** |
| 样本噪声 | 9 个领域各 1 次生成，方差很大：不同 run 即使同为 5/9，通过集合也变（Phase D baseline vs Pi 仅 3 个共同通过，Pi 修好 mechanics 丢掉 color-theory；embedded 还单独通过 philosophy/piano） | **单样本噪声不可忽视** |

拆开说：
1. **概念错了吗？** 没有。Pi 原生 multi-turn + 工具循环把“生成→校验→修正”跑通，9/9 产出合法 ArtboardDoc，5/9 通过、fixture PASS，证明 agent loop 能承载“带工具的自检生成”。
2. **Phase E 实现不完整吗？** 是，主要是：严格自定义 JSON 协议容错差、每步无缓存重发 5.1k 规则、28k 预算没给 critic/repair 留空间、工具调用与文档状态没有结构化最小补丁机制。它更像“把 legacy 单轮 prompt 包成多轮 JSON”而不是真正的有状态工具循环。
3. **模型/工具限制吗？** 也是。Pi 9 条里 4 条失败都是 deterministic lint 抓不到的实质错误：
   - **philosophy**：`choice` 题面说“五句推论”，content 只给三条前提，options 只有“推论1-5”空标签，答案无依据（材料完整性/空选项语义；validator 不查“选项是否只是占位标签”）。
   - **film-language**：`match` + SVG 六格示例镜头，特写/大特写/俯拍画法与标签/答案不一致（视觉语义错误，render_check 只查结构；token_budget 34.2k，draft 有效被接受）。
   - **piano-theory**：高音谱表缺 G 谱号/下加一线，中央 C 符头画在第五线且答案键 r1 错误（领域事实/几何错误）。
   - **color-theory**：12 个色相扇区但只有 10 个矩形热区，热区与扇区错位（几何对齐/控件区域错误；token_budget 34.5k）。
   - 另有 **4/9 条触达 32k token cap**（实际 32.5k–36.9k，响应结束后才 kill），靠“draft 仍有效则作为最新合法候选”接受；说明 flash 在视觉/图形复杂的 arts 领域仍倾向整篇重写而非定向修补，迭代效率不够。

## 3. Pi 实验设置（可复现、硬边界、无密钥落盘）

Harness：`e2e/pi-agent-gen/`
- `run-pi-agent.js`：每轮在独立 temp workdir + 独立 `PI_CODING_AGENT_DIR` 下以 headless JSON 事件模式启动已安装 Pi 1.8.0：
  `node <Pi>/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js --mode json --no-session --offline --model deepseek/deepseek-flash --thinking off --system-prompt <SYSTEM.md> --tools read,write,edit,bash --no-extensions --no-skills --no-prompt-templates --no-themes --no-context-files --no-mcp`
  - 模型固定 `deepseek/deepseek-flash`，密钥仅在运行时从 owner 本地 settings 读出并通过子进程 `DEEPSEEK_API_KEY` 环境变量传入，不写文件、不进日志/产物。
  - 工作目录提供紧凑 `CONTRACT.md`（ArtboardDoc schema/规则，内嵌 system prompt 避免额外 read 回合）+ `input.json` + `validate.js` + `compute.js`；Pi 写 `draft.json` → validate → 修 → 写 `artboard.json`。
  - `validate.js` 调用独立 Rust 工具 `src-tauri/src/bin/pi_validate.rs`（复用产品 `artboard` 模块：normalize + design 字段 + auto_redact_leak + validate_doc + render_check + leak_report，输出 ok/issues/render_check/leak）；`compute.js` 是有界 Node VM（2s timeout，用于数学/坐标/棋气/几何重算）；`render_check` 已包含在 validate 中。
  - **硬边界**：单轮 `max_tokens=32000`（解析 JSONL usage 累计，超限 `taskkill /T /F` 杀进程树）、`max_turns=8`、墙钟 `150s`；超时/超预算若已有通过确定性校验的 draft，则作为最新合法候选接受并标记 `draft_fallback`（与 Phase E 预算耗尽采用最近合法候选语义一致）。
- `run-pi-matrix.js`：固定输入来自 `qa/domain-matrix-phaseE/after1/records.jsonl` 的 direction/goal/map/item（go-owner 用 `fixtures/go-owner.json` 的 direction/goal/map/item；不重跑 clarify，saved clarify 仅供 judge prompt 使用；embedded vs Pi 输入完全一致，Phase D baseline 的 clarify 历史随机性不同已在 §6 注记）。
- 接受路径（最小 opt-in glue）：设置 `FORGE_PI_EVAL_DOC=<temp pending doc>` 时，`get_round` 走 `llm::accept_eval_doc`（同样 normalize/auto_redact/validate/render_check，失败则安全 fallback），不调用任何 LLM；默认未设置环境变量时产品行为完全不变。实测每条 `llm_calls=0`。
- 渲染/评审：与 baseline 相同的真实 Tauri/WebView2 渲染、DOM/交互探针、截图、确定性 checks；同一 `judge.js`（deepseek-flash，temperature 0，同 rubric）。
- **重要口径说明**：(a) Pi 文档只经过确定性 acceptance，**没有**再把 Pi 文档送进 legacy critic+repair（为隔离生成环节并控制预算；baseline/embedded 数值包含各自 critic/repair 质量门）；(b) Pi harness 不消耗 clarify tokens（固定输入），baseline 204,536 生成侧含 clarify，embedded 290,994 含 clarify 20,655。
- smoke/协议调试：先跑了 3 次 philosophy 单条 smoke（前两次暴露“读过多 helper/回合太多导致 token cap”，修正为 compact system contract 后第 3 次 16,058 tokens/4 turns/5.7s 成功），再跑 philosophy 全链路（Pi 17,275 + judge 3,675，PASS）。smoke 总计 111,313 tokens（含失败尝试，诚实计入预算）。

## 4. 小集合结果（同一 9 条：8 领域 + owner Go fixture，全 Flash judge）

| 指标 | Legacy baseline（Phase D 保存） | Embedded Rust agent（Phase E after1） | **Pi agent（Phase F agent1）** |
|---|---:|---:|---:|
| judge overall_pass | **5/9** | **2/9** | **5/9** |
| 通过集合 | go-owner, junior-math, algorithms, negotiation, color-theory | philosophy, piano-theory | go-owner, negotiation, algorithms, junior-math, mechanics |
| go-owner fixture | PASS | FAIL | **PASS** |
| 平均 visual / content | 3.67 / 3.11 | 3.33 / 2.78 | 3.44 / 3.22 |
| 平均 control_fit / leakage / layout | 3.67 / 3.67 / 4.11 | 3.00 / 3.44 / 4.11 | 3.67 / 4.00 / 4.00 |
| 生成侧 tokens（round，含 clarify 如适用） | 204,536（含 clarify；49 calls） | 270,339 round + 20,655 clarify = 290,994 | **233,083**（Pi 子进程；无 clarify） |
| 平均 tokens / 轮 | 20,117（summary cost 口径） | 30,038 | **25,898** |
| judge tokens | 83,197 | 82,981 | **65,444** |
| 该次运行总 tokens | 287,733 | 373,975 | **298,527** |
| 平均轮耗时 / 端到端 record 时长 | 13,053 ms | 14,634 ms | **Pi wall 9,269 ms；record 19,526 ms**（含 Node 启动 + app 渲染/probe） |
| 模型调用/步数 | 5.44 calls/轮（总） | 4.44 agent steps/轮；9 parse_error；4 critic | 4.78 turns/轮；43 turns；validate 13 次，compute 4 次，bash 23，write 10，edit 7，read 2 |
| stop/fallback | 0 fallback | token_budget 5 / final 4；0 fallback | exit 5 / token_budget 4；draft_fallback 4；**0 fallback** |
| 控件分布 | — | regions 6, order 1, match 1, board 1 | regions 5, board 1, choice 1, table 1, match 1 |

逐领域通过情况（PASS/FAIL）与 Pi 失败原因：

| id | Legacy | Embedded | Pi | Pi 主簇 / 说明 |
|---|---|---|---|---|
| go-owner-fixture | PASS | FAIL | **PASS** | other（9 路棋盘、气点答案正确；goal 写 19 路与 9 路盘面不一致，judge 仍 pass） |
| negotiation | PASS | FAIL | **PASS** | none（6 区域/多选 3 项匹配，图清晰） |
| philosophy | FAIL | PASS | FAIL | content_mismatch（缺五句推论材料，选项仅空标签“推论1-5”） |
| algorithms | PASS | FAIL | **PASS** | none（bubble sort 第一趟表格答案正确） |
| film-language | FAIL | FAIL | FAIL | content_wrong（示例镜头图形与景别标签/答案不符） |
| piano-theory | FAIL | PASS | FAIL | content_wrong（缺谱号/下加一线，C4 位置与答案错） |
| color-theory | PASS | FAIL | FAIL | control_mismatch（12 扇区但 10 热区，热区与扇区错位） |
| junior-math | PASS | FAIL | **PASS** | content_mismatch（数轴/负数正确；goal 与题目范围不匹配/偏简单） |
| mechanics | FAIL | FAIL | **PASS** | none（斜面/物块/力箭头绘制正确，区域多选匹配） |

**是否提升？** 相对 embedded：+3 条（2/9→5/9），go fixture 恢复，tokens -20%（290,994→233,083），延迟可控但更高。相对 legacy：**通过数持平（5/9 vs 5/9）**，但通过集合不同（互有修复/回归），平均 content/leakage 略高、visual/layout 略低，生成 tokens +14%、总 tokens +3.8%、端到端延迟 +50%。**按 owner 规则不构成“清晰提升”（未达 ≥7/9 或 +2–3 vs legacy），因此停止、不跑全量 59 领域、不重复烧预算。**

## 5. 为什么 Pi 没有明显赢过 legacy / 下一步诊断

1. **Flash 多步整篇重写的成本/收敛仍差**：4/9 条触达 32k token cap，靠有效 draft 收尾；arts 类（film/piano/color）需要画精确几何/符号并同时维持答案键一致，flash 改写会引入新错，没有 critic/专门 checker 时确定性 lint 抓不到。
2. **工具深度不够，不是“有 validate 就够”**：Pi 用了 validate 13 次、compute 4 次，但失败集中在“材料完整性、图形真实几何、领域事实/答案键独立重算”——需要更强的独立验证器（例如谱表/色相/图形几何的结构化 checker 或严格材料完整性规则），而不是只靠模型自检。
3. **Pi 的收益部分来自契约/流程改进**：compact system contract + 原生 tool-calling 消除了 Phase E 的 parse_error 与 5.1k 每步重复模板；这说明 **embedded loop 的实现方式可改**（原生工具/容错解析、紧凑规则前缀、缓存、合理预算给 critic+repair、最小补丁而非整篇重写）。
4. **测量噪声**：单样本 9 领域方差大；本次 Pi 和 legacy 同为 5/9 但只共享 3 个通过项，色彩/乐理/哲学在三次 run 中来回翻。若继续，建议下一 session 用**固定同一批输入，每领域 2 次采样**（9×2×~26k generation + judge ≈ 600k+ tokens，需 owner 批预算）或先做 3–4 个不稳定领域的定向重复实验；本轮预算剩余不足以做有统计意义的重复，故不 spin。
5. **未测的可选变体**：`must call validate+critic before final` 的 constrained Pi loop（或 Pi 生成 + legacy critic/repair 混合）因全 9 条会超剩余 ~90k 预算，本轮未跑；可作为下一轮低成本假设（先 2–3 个失败领域）。

## 6. 限制与诚实偏差

- **critic 口径差异**：Pi 路径只走确定性 acceptance + judge，没有把 Pi doc 再送 legacy critic/repair；legacy/embedded 记录包含其 critic/repair 结果。因此 Pi 的 5/9 是“Pi loop + validate/compute + deterministic acceptance”的成绩，不是“Pi + legacy critic/repair”的成绩。
- **输入来源**：Pi 输入固定自 Phase E after1 保存记录；embedded 与之完全相同，Phase D legacy baseline 的 clarify 文本由当时独立调用生成（领域/目标/物品语义一致但字面可能不同），属轻微输入差异，已在 §4 指标并列时注明。
- **smoke 开销**：协议调试跑了 3 次 philosophy 单条（前 2 次为 harness/prompt 问题），已全部计入 409,840 tokens；不隐藏失败尝试。
- **单样本**：每条领域 1 次生成；不声称统计显著性；所有结论按“本轮固定小集合观察”口径。

## 7. 产品方向建议（Pi-like runtime 是否嵌入）

- **不要把 Pi/Node runtime 作为产品内嵌 Agent Loop**：
  - 体积/运行时：Pi 依赖 Node.js + @earendil-works/pi-coding-agent 依赖树与 npm 包生态，明显重于单二进制 Tauri + 22MB debug forge.exe；增加安装包、更新、跨平台/杀软与崩溃面。
  - 安全：Pi 为 coding agent，默认带 bash/read/write 对本地文件系统与 shell 的权限；桌面产品自动出题时运行不可信模型生成的命令风险高，需要容器/沙箱/工具白名单与审计，成本高。
  - 延迟：Pi wall 平均 9.3s + Node 进程/多轮 + app 渲染，端到端 19.5s vs legacy 13.1s；交互体验更差。
  - 成本：总 tokens +3.8% vs legacy（生成 +14%，Judge 因输出更短反而少），并无成本优势（Pi 前缀缓存减少部分账单但不改变延迟/复杂度）。
- **保留 legacy 默认 + 借用 Pi 实验验证出的工程经验改 Rust embedded loop**：
  1) 用紧凑 system/contract + 多轮消息/前缀缓存替代每步 5.1k 重发；2) 原生工具/容错解析（保留 shorthand 容错回归测试）；3) 预算几何预留 critic + 至少 1 次定向 repair；4) critique→结构化最小补丁（字段/区域/答案键/图形）而非整篇重写；5) 增加独立材料完整性与领域/几何 checker（或把 critic 作为工具并强制 final 前调用）。
- **验证门槛**：先用固定输入 2 次/领域重复小集合（需申请 ~600k token 预算），若稳定 ≥7/9 或比 legacy 稳定 +2–3 且延迟/成本可接受，再申请全量 59 领域；否则维持 legacy 默认。Pi harness 可留在 `e2e/pi-agent-gen/` 作为 QA 参考 oracle，不进入产品依赖。

## 8. 复现命令与测试

```bash
# standalone validator bin
cd forge-app/src-tauri && cargo build --bin pi_validate --bin forge
# Pi 小集合（固定 9 条，输出到 qa/domain-matrix-phaseF/pi-agent1）
cd forge-app
node e2e/pi-agent-gen/run-pi-matrix.js --out qa/domain-matrix-phaseF/pi-agent1 \
  --pi-max-tokens 32000 --pi-max-turns 8 --pi-timeout 150000
cd e2e/real-domain-matrix
node judge.js --records ../../qa/domain-matrix-phaseF/pi-agent1/records.jsonl \
  --out ../../qa/domain-matrix-phaseF/pi-agent1/judgments.jsonl --concurrency 6
node analyze.js --out ../../qa/domain-matrix-phaseF/pi-agent1
# 单条 smoke / 复用已有 Pi 产物重渲染
node e2e/pi-agent-gen/run-pi-matrix.js --only philosophy --out qa/domain-matrix-phaseF/smoke-pipeline
node e2e/pi-agent-gen/run-pi-matrix.js --only philosophy --out qa/domain-matrix-phaseF/smoke-pipeline --reuse-pi
```

测试（最终代码，默认行为未改，legacy 仍默认）：
- `cd forge-app/src-tauri && cargo test --bin forge` → **124 passed; 0 failed; 2 ignored**
- `cargo build --bin forge` / `cargo build --bin pi_validate` → ok
- `cd forge-app && node e2e/run.js --no-window` → **266/266 passed**

## 9. Token 花费明细（本 session，全 deepseek-flash）

| 项 | tokens |
|---|---:|
| 初始 Pi 联网/模型 sanity（1 条 OK） | 2,068 |
| smoke 尝试 1（philosophy，token_budget） | 33,377 |
| smoke 尝试 2（philosophy，token_budget） | 38,860 |
| smoke 尝试 3（philosophy，成功） | 16,058 |
| smoke 全链路 Pi + judge（philosophy，PASS） | 17,275 + 3,675 |
| 主实验 Pi 生成 9 条（agent1） | 233,083 |
| 主实验 judge 9 条（deepseek-flash） | 65,444 |
| **合计** | **409,840 / ~500,000** |
| 全量 59 领域矩阵 | **0 次** |

产物：`qa/domain-matrix-phaseF/metrics.json`、`pi-agent1/`（records/judgments/summary/screenshots/每条 Pi input·result·compact events·artboard）、`smoke-pipeline/`（smoke 证据）、harness `e2e/pi-agent-gen/`、validator bin `src-tauri/src/bin/pi_validate.rs`、opt-in acceptance hook（`commands.rs`/`llm.rs`，仅 `FORGE_PI_EVAL_DOC` 设置时触发）。PR #11 保持 open，不合并。

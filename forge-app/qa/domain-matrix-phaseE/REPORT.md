# Phase E 报告：Rust 内嵌有界 Agent Tool-Loop 小集合实验（全 Flash）

日期：2026-02（Phase E，PR #11 同一分支 `YueDJ/phase-b-architecture-redesign`，基线 `ca7b511` = Phase C + 全 Flash 默认 + Phase D 报告）
产品边界：ArtboardDoc v1 契约、通用 renderer、Validate/RenderCheck/Critic/Repair 的 legacy 产品路径、clarify/map 生成、legacy features/md/pending/export 兼容**均未改变**；Agent Loop 以 `FORGE_AGENT_LOOP=1` 显式 opt-in，默认仍走 legacy 流水线（避免未验证的实验路径成为默认产品回归）。

## 1. 设计与实现（`src-tauri/src/agent.rs` + `llm.rs` opt-in wrapper）

- **协议**：模型每步只输出一个严格 JSON：`{"type":"tool","tool":"<name>","args":{...}}` 或 `{"type":"final","doc":{...}}`（当前候选已通过校验时可 `{"type":"final"}` 省略整份文档）。Rust 严格解析；解析失败/未知工具返回紧凑错误观测并继续。**兼容容错**：模型把工具名直接放进 `type`（实测 flash 会输出 `{"type":"run_js","args":{...}}`）时也识别为工具调用（此容错在 after1 实跑后补上并有单测，见 §4 诊断）。
- **工具（通用、无领域专用工具）**：
  1. `validate_artboard`：提交/检查当前候选 ArtboardDoc，运行现有 `artboard::validate_doc`（schema/坐标/答案键/泄漏等）+ `artboard::render_check`（本地确定性组件/DOM 模型检查）+ `leak_report`，返回结构化 errors / render_summary / leak。
  2. `check_leak(doc, student_view=true)`：确定性检查学生可见内容（content 可见文字、task、占位、region label）是否命中答案/选项/坐标或泄漏短语，返回 hits / phrase_hits / validation_issue_codes。
  3. `run_js({"code":...})`：本地 Node 有界执行（临时目录；2s 超时并 kill；代码 ≤4000 字符；stdout/stderr 各 ≤2000 字符；`--max-old-space-size=64`；子进程 `env_clear` 后仅白名单 `PATH/PATHEXT/SYSTEMROOT/WINDIR/TEMP/TMP/LANG/LC_ALL`，不传 API key；输出做 `sk-`/Bearer 脱敏）。用途：通用数学/几何/逻辑/棋气/答案键重算；**不是 OS 级安全沙箱**，仅本机桌面上下文的有界执行。
  4. `critic_feedback`：调用现有 flash QA critic，返回结构化 issues/problems/repair_instructions/scores；final 时系统还会自动跑一次 critic 门（同一文档 hash 已通过则复用，不重复调用）。**未做**每轮真实 DOM 截图（需 WebView harness，太重）；循环内使用 `render_check` 确定性组件渲染检查，真实 DOM/截图仍由小集合 harness 验证。
- **边界与收敛**：`MAX_AGENT_STEPS=8`、每轮 token cap `28000`、墙钟 `120s`；每步/工具/观测/tokens 写入 `trace.jsonl`（`round.agent.step` / `round.agent.done` + 兼容 `round.validate`/`round.render_check`/`round.critic`）；预算/步数耗尽时采用最近一次通过确定性校验（含 auto-redact 安全网）的候选，否则安全通用 fallback；保留变式去重与本地兜底语义。
- **测试**：新增 6 个单测（步骤解析含 shorthand/非法格式、`run_js` stdout/超时/代码上限/脱敏、工具 dispatch + trace 字段、token 预算强制、坏协议 graceful fallback、wrapper 生成元数据与 fallback）。

## 2. 小集合科学验证（固定 9 条，同一 flash judge）

固定列表来自 `qa/domain-matrix-phaseD/SMALL_SET.md`：`go-owner-fixture, negotiation, philosophy, algorithms, film-language, piano-theory, color-theory, junior-math, mechanics`。
**基线**：使用已保存的 Phase D baseline（干净 Phase C + 全 Flash + 同一 `judge.js` 默认 flash，5/9）；本轮未重跑基线（节省预算，且 legacy 路径未改，仅新增 opt-in 分支）。**本轮未跑全量 59 领域矩阵（0 次）**。

| 指标 | Baseline（Phase D saved，全 Flash） | After1（Agent Loop，全 Flash） | 变化 |
|---|---:|---:|---:|
| judge overall_pass | **5/9** | **2/9** | **-3** |
| 通过集合 | go-owner, junior-math, algorithms, negotiation, color-theory | philosophy, piano-theory | 修好 philosophy/piano，但 5 个基线通过项全部翻车 |
| go-owner fixture | PASS | **FAIL** | 回归 |
| 平均 visual（9 条） | 3.67 | 3.33 | -0.34 |
| 平均 content（9 条） | 3.11 | 2.78 | -0.33 |
| 平均 control_fit（9 条） | 3.67 | 3.00 | -0.67 |
| 平均 leakage/triviality（9 条） | 3.67 | 3.44 | -0.23 |
| 平均 layout（9 条） | 4.11 | 4.11 | 0 |
| round gen tokens | 204,536 | 270,339 | +65,803 (+32%) |
| clarify/map tokens | （含在基线 calls/tokens 统计口径） | 20,655 | — |
| generation 侧 tokens 合计 | 204,536（基线口径） | 290,994 | — |
| round 模型 calls | 总 49（含 clarify；round 侧未单列） | 44（总 60 含 clarify 16） | 更多调用 |
| avg calls / 轮（总 calls） | 5.44 | 6.67 | +1.23 |
| 平均 tokens / 轮（round） | 20,117（summary cost） | 30,038 | +49% |
| judge tokens | 83,197 | 82,981 | -216 |
| 合计 tokens（该次运行） | 287,733 | 373,975 | +86,242 (+30%) |
| round 耗时 avg | 13,053 ms（中位/p95 未保存） | 14,634 ms；median 14,674 / p95 17,219 | 略慢 |
| LLM 耗时 | — | avg 13,529 / median 13,735 / p95 16,259 ms | — |
| fallback | 0/9 | 0/9 | 0 |

**失败簇（After1，9 条多标签）**：content_mismatch 5、trivial 3、control_mismatch 3、other 3、answer_leakage 1、content_wrong 1、visual_needed_but_text 1。
**After1 失败明细**：go-owner（19 路规格与目标不一致 + 答案键把“气数为 1 的空点”写成黑块气，答案错）、junior-math（数轴标出负数/正数近乎对号入座 + 目标/题目错位）、mechanics（力箭头未画出、答案区域无依据、validate 的 answer_duplicate/answer_leakage 未修完）、algorithms（order 选项文本直接泄露结果）、negotiation（task 要求标条件但只有 regions 多选 + 答案键标准不一致）、color-theory（色相环扇区与答案键/坐标错位）、film-language（缺 A–F 镜头画面，只有 4 格示意图却要求 6 镜头分 5 类）。
**After1 通过**：philosophy（选项框无判定性注释、regions 可点选）、piano-theory（谱线/间/下加一线 C4 位置正确；缺高音谱号、部分区域重叠被 judge 标 other 但仍 pass）。

**Token 预算**：本轮实测总消耗 = smoke 37,904 + after1 generation 290,994 + after1 judge 82,981 = **411,879 tokens**（≤ ~450k 上限）；全量矩阵 0 次。所有捕获请求 `models` 均为 `deepseek-flash`（after1 生成 60 次、judge 9 次；smoke 8 次），无 v4-pro。

## 3. 预跑 smoke（mechanics 单条，未判分）

在正式 9 条前用 `mechanics` 单条预跑（34k cap 旧配置）：8 次调用 / 37,904 tokens（含 clarify 2,541），4 steps + 2 次 critic，`stop=token_budget`，验证了协议可跑通、agent 会按 critic 反馈重写，但也首次暴露了后续正式跑的两大问题：每步重发 ~5.1k 规则提示导致预算很快耗尽；flash 会省略 `tool` 字段导致严格解析浪费一步。记录保留在 `smoke/records.jsonl`。

## 4. 诚实诊断：为什么 Agent Loop 没有带来提升（反而回退）

1. **协议解析缺陷浪费了 ~22.5% 步数（实现 bug）**：flash 在多轮里输出 `{"type":"run_js",...}` / `{"type":"final"...}` 的 shorthand；after1 时严格解析只认 `type=tool`，把这类响应判为 `parse_error`。40 个 agent step 中 **9 个 parse_error**（6/9 条至少 1 次，go-owner/piano/junior-math 各 2 次），每次白烧 ~5.5–6k tokens 且未执行工具/未推进文档。after1 之后已补容错（known tool name in `type` 识别为 tool）并加单测，但按 owner 规则与预算上限**没有重跑小集合**，所以上表是偏保守的“带 bug 实测”。即便扣除这 9 步，也仍看不到稳定胜出的迹象（见下）。
2. **每步成本过高 + 预算过紧，导致 critic/repair 门被跳过**：协议把完整 `ARTBOARD_TPL`（~5.1k tokens）在每一步重发；单次调用平均 4,850 tokens，agent 平均 4.44 步 + critic ~5.5k。28k/轮 cap 下 **5/9 条在预算耗尽时仍停在 tool/validate 阶段，没有跑 final critic**（`last_critic=null`），只能接受“最近确定性合法候选”收尾；整轮 `round.critic` 仅 4 次（baseline 每轮都有 critic/repair）。也就是说，在 5 个基线通过项上，agent loop 实际上丢掉了 baseline 最稳定的 critic+repair 质量门，导致 go-owner/negotiation/color-theory/algorithms 等回归。
3. **工具使用很浅，且改写策略不如 baseline 收敛**：after1 工具计数 validate_artboard 17、run_js 2、check_leak 0、critic_feedback 0（另有 9 次被 parse_error 吃掉的 run_js shorthand）。Agent 多数在“validate→整篇重写→validate”里循环，rewriting 在 token 压力下把原本正确的领域/地图项对齐改坏（如 junior-math 目标/题目错位；mechanics/negotiation 修一处坏一处），答案键/图形语义/领域事实错误（go-owner 气答案、color-theory 色相映射、film-language 缺 6 镜头画面）仍无法靠确定性 lint 或短预算内自检发现。工具本身不是领域专用、质量依赖 flash 自己写 JS 验证——实测 flash 的 JS 自检深度不足，未见收益覆盖额外开销。
4. **模型能力/协议开销权衡**：flash 能基本遵循 JSON 动作协议，但多轮整篇重写 + 每步 5k 规则前缀的协议开销，比 Phase C 的一次 critic + 最多 2 次定向 repair 更贵也更不稳定。baseline 的 5/9 是在相同 flash 下更便宜（287,733 vs 373,975 tokens）达到的；agent loop 在 ~450k 预算约束内没有显示可靠可复现的增益。

**结论（按 owner 规则）**：小集合无清晰提升（2/9 vs 5/9，且 go-owner fixture 回归），**停止该线**，不跑全量 59 领域（0 次），不反复重跑烧预算；Agent Loop 保留为 opt-in 实验代码（默认关闭），不改变产品默认路径；legacy 流水线与 ArtboardDoc 契约零回归。

## 5. 测试与复现（最终代码）

```bash
cd forge-app/src-tauri && cargo test --bin forge      # 124 passed; 0 failed; 2 ignored（原 118 + 6 新 agent 单测）
cd forge-app/src-tauri && cargo build --bin forge     # debug build ok
cd forge-app && node e2e/run.js --no-window           # 266/266 passed
```

小集合复现（Agent Loop 需显式 opt-in；默认不开）：
```bash
cd forge-app/e2e/real-domain-matrix
FORGE_AGENT_LOOP=1 node run-matrix.js --owner-go \
  --only go-owner-fixture,negotiation,philosophy,algorithms,film-language,piano-theory,color-theory,junior-math,mechanics \
  --out ../../qa/domain-matrix-phaseE/after1
node judge.js --records ../../qa/domain-matrix-phaseE/after1/records.jsonl \
  --out ../../qa/domain-matrix-phaseE/after1/judgments.jsonl --concurrency 6
node analyze.js --out ../../qa/domain-matrix-phaseE/after1
```

## 6. 交付、建议与未决

- 代码提交：`src-tauri/src/agent.rs`（新增）、`src-tauri/src/artboard.rs`（新增 `leak_report` 只读报告，不改 validate 逻辑）、`src-tauri/src/llm.rs`（opt-in wrapper + 若干 `pub(crate)` 可见性）、`src-tauri/src/main.rs`（`mod agent`）+ Phase E QA 报告/记录/metrics；PR #11 保持 open，不合并。
- **建议**：不要把当前 Agent Loop 设为默认。若继续探索，优先做低成本结构化修复而不是重复大 prompt 的 agent 循环：(a) 把 critic 问题→结构化最小补丁（只改指定字段/区域/答案键，而非整篇重写）；(b) 若保留 agent loop，需把规则改为 system/多轮消息或压缩提示，避免每步 5k 前缀，并按算子预算给足 critic+2 次修复（且把 shorthand 容错纳入回归测试）；(c) 增加真正独立的答案键重算工具/更可靠的 checker，而不是只靠 flash 写 JS 自证。
- 未决：因本轮无清晰提升且预算已用 411,879 / ~450,000，未重跑修复解析容错后的 after2，也未跑全量矩阵；Phase E after1 记录保留了 parser bug 的影响，结论偏保守。

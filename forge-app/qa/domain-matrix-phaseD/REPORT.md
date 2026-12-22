# Phase D 报告：回退 Phase D v1 回归、全 Flash 默认迁移、小集合科学验证

日期：2026-02（Phase D continuation，PR #11 同一分支 `YueDJ/phase-b-architecture-redesign`，基线提交 `e864932` = Phase C）
基准：Phase C Run2（`qa/domain-matrix-phaseC/run2/`）59 领域 **42/59 (71.2%)** + owner Go fixture **PASS**（合计 43/60）；历史 critic/repair/judge 使用旧质量档模型。
产物：本目录 `SMALL_SET.md`、`metrics.json`、`baseline/`、`after1/`（小集合 flash 判分记录）；历史 Phase D v1 目录（`qa/phaseD-run1`、`qa/phaseD-trial1`、`qa/phaseD-trial2`）仅保留在本地用于诊断，**未提交**。

## 1. 先诊断：Phase D v1（未提交 solver 改动）为什么回归

未提交改动（已回退）包含：
- `artboard.rs`：新增 `audio_material_missing` lint。
- `llm.rs`：生成/修复提示加入材料/防泄漏/图形/自检条款；从 critic 提示移除一段自检；**每轮确定性校验通过后都调用独立 solver（quality model，当时为旧质量档）**；solver 报 `solvable/leak/control/answer_mismatch` 就继续触发 repair；`confidence=high` 且答案不一致时**自动把 solver 答案写回 answer_key**。

保存的 `qa/phaseD-run1` 证据（60 条记录，359 次模型调用；生成侧 1,364,883 tokens + judge 491,393 tokens = 1,856,276 tokens）：
- Phase C Run2 合计 43/60 → Phase D v1 **30/60**（领域 30/59 + fixture FAIL）。
- solver 在 **24/60** 条记录上至少报出一次问题（38 个 `round.solver degraded` 事件）；这些记录通过 **8/24 (33.3%)**，无 solver 问题记录通过 **22/36 (61.1%)**。
- 典型 solver 问题：误判/过度严格（`ambiguous` 11 次、`answer_mismatch` 18 次、`unsolvable` 5 次、`control` 2 次、`leak` 1 次、`task_two_actions` 类）。其中很多是合法开放/近似答案被判死，或 solver 自身答案与图形同样不可靠。
- 自动写回 solver 答案在真实标记题上经常失败：solver 给出与预置棋子重叠的点（如 go-owner-fixture），`validate_doc` 拒绝后 mismatch 仍留给 repair；go-owner 被 repair 改到错误空点。
- **repair 震荡/耗尽**：22 条记录走到 3 次生成（2 次 repair 上限），仅 **3/22 (13.6%)** 通过；而一次生成即通过 **16/22 (72.7%)**。solver 增加 ~1.8 次调用/轮并挤占 repair 预算，使 `round.repair retry` 达 60 次、fallback 4 条（Phase C Run2 仅 1 条）。
- 对照：`qa/phaseD-trial1`（12 条，同一批难例）6/12 通过，`qa/phaseD-trial2` 因判分 HTTP 402 全部无 judge 结果（不是代码差异）；`run1` 同一子集 8/12 通过但整体因 25 个 Phase C 通过领域翻车而跌至 30/59，说明波动大且整体不可接受。
- 结论：solver 全量强制介入 + 自动改写答案键的架构性改动**不可靠且成本高**，在充分证据下未显示可保留的子集；按 owner 规则**回退** `src-tauri/src/artboard.rs` 与 `src-tauri/src/llm.rs` 到 `e864932`（仅保留全 Flash 默认迁移与测试更新），恢复到干净安全的 Phase C 行为基线。

## 2. 所有模型默认统一为 `deepseek-flash`（已落地并提交）

产品默认、前端预设、测试与 QA harness 全部改为 `deepseek-flash`，不再使用旧质量档模型名（provider 配置仍可手动编辑自定义模型）：
- `src-tauri/src/state.rs`：`QUALITY_MODEL_HINT = "deepseek-flash"`、注释与相关测试数据更新。
- `frontend/board.html`：DeepSeek 预设 `quality_model: 'deepseek-flash'`、输入框 placeholder 改 `deepseek-flash`。
- `src-tauri/src/commands.rs`、`src-tauri/src/llm.rs`：相关断言/测试数据改 `deepseek-flash`。
- `e2e/server.js`、`e2e/run.js`：mock/onboarding 期望改 `deepseek-flash`；自定义模型测试改用 `custom-main/custom-quality`。
- `e2e/real-domain-matrix/judge.js`：默认 `--model deepseek-flash`。
- `e2e/real-domain-matrix/analyze.js`：报告默认 judge_model 显示 `deepseek-flash`。
- `e2e/real-domain-matrix/run-matrix.js`：隔离 QA 配置默认主模型/质量模型均强制 `deepseek-flash`（显式 `--model`/`--quality-model` 仍可覆盖）。
- `e2e/real-domain-matrix/README.md`、`qa/domain-matrix-phaseC/REPORT.md`、`QA-batch5/6` 文档：移除旧质量档命令行用法，Phase C 历史说明标注为旧质量档模型。
- 说明：Phase A/B/C 已提交的历史 `judgments.jsonl` 中仍保留当时 `judge_model` 元数据（历史证据不改写）；当前活动代码、默认配置、harness 与报告均已全 Flash。

**全 Flash 确认**：本次小集合两次实跑（9 条 × 2）共 97 次模型调用，`models` 全部为 `{"deepseek-flash": ...}`；两次 judge 也全部为 `deepseek-flash`（见 `metrics.json`）。**脱敏确认**：`run-matrix.js`/`judge.js` 仍对 `sk-`、Bearer、owner key 做替换；本次提交的 `metrics.json` / `summary` / `judgments` 不含任何 API key 或请求头。

## 3. 小集合科学验证（固定 9 条：8 个 Phase C Run2 失败领域 + owner Go fixture）

固定列表与选择理由见 `SMALL_SET.md`：`go-owner-fixture, negotiation, philosophy, algorithms, film-language, piano-theory, color-theory, junior-math, mechanics`。

**基线来源说明（诚实）**：`qa/domain-matrix-phaseC/run2/records.jsonl` 未保留/未提交（git 中只有 judgments、summary、screenshots），因此无法直接对 Phase C Run2 原始记录重跑 flash judge。改为在**干净 Phase C 代码（回退后）+ 全 Flash 默认 + flash judge** 上先跑一次相同 9 条记录作为 baseline（未重跑 59 领域全量）。baseline 与 after 使用同一记录列表、同一 harness、同一 flash judge。

### 假设 H1
> 在生成提示加入通用“材料先于题面 / 防泄漏 / 单一动作与可区分图形 / 答案键独立重算”质量协议，并把修复提示改为“最小必要修改 + 画不清/算不准时简化或换原语”，再加 3 条确定性 lint（`material_missing`、`task_two_actions`、答案区域重叠 >25%）能减少内容缺失/泄漏/答案键错误/控件不匹配，提升小集合通过率。

做法：单次最小改动（提示 + lint + 单测），只跑 9 条小集合；结果不佳即停止该线并回退。

### 结果对比（同 9 条，flash judge）

| 指标 | Baseline（Phase C 代码 + 全 Flash） | After1（H1 实验） | 变化 |
|---|---:|---:|---:|
| judge overall_pass | **5/9 (55.6%)** | **5/9 (55.6%)** | 0 |
| 通过集合 | go-owner, junior-math, algorithms, negotiation, color-theory | junior-math, mechanics, algorithms, negotiation, film-language | 修好 mechanics/film，但 go-owner/color 翻车 |
| 平均 visual | 3.67 | 3.33 | -0.34 |
| 平均 content | 3.11 | 2.78 | -0.33 |
| 平均 control_fit | 3.67 | 3.33 | -0.34 |
| 平均 leakage/triviality | 3.67 | 4.33 | **+0.66** |
| 平均 layout | 4.11 | 4.22 | +0.11 |
| 生成侧 tokens / calls / 平均 calls | 204,536 / 49 / 5.44 | 195,742 / 48 / 5.33 | -8,794（-4.3%） |
| judge tokens | 83,197 | 65,247 | -17,950 |
| 总 tokens（生成+judge） | 287,733 | 260,989 | -26,744 |
| judge issues 计数 | content_wrong 2、content_mismatch 4、control_mismatch 2、answer_leakage 2、trivial 1、broken_layout 1、malformed_ui 1、other 1 | content_mismatch 3、content_wrong 2、visual_needed_but_text 2、control_mismatch 2、other 1 | 泄漏标签下降但内容/视觉/控制下降 |
| fallback | 0/9 | 1/9（philosophy 连续 3 次 SVG NaN） | +1 |

失败明细：
- Baseline 失败：mechanics（受力图答案键与图形矛盾）、philosophy（两个圈选动作 + 区域重叠/全选 + 提示泄露连接词）、piano-theory（键盘无 C 参照、答案=全部白键）、film-language（分镜人形无腿脚且 C/E/F 几乎相同，答案键无依据）。
- After1 失败：go-owner-fixture（随机局面 3 块黑棋均为 8 气、题面无解，answer 与棋子重叠）、philosophy（重复 3 次 SVG NaN → fallback 通用练习卡，缺三段论材料）、piano-theory（五线谱 n4 音位/答案键错）、color-theory（色相环 12 格无颜色填充，答案键角度间隔错误）。
- 解释：H1 在泄漏平均分上有正向信号（3.67→4.33），但通过率无提升、内容/视觉/控制均分下降，且失败原因仍是“视觉可区分性 + 领域事实/答案键正确性 + repair 收敛”这些硬问题；新 lint/提示未稳定改善。**按 owner 规则停止该线并回退实验改动**，最终代码只保留第 2 节的全 Flash 默认迁移与干净的 Phase C 行为。

**全量矩阵**：本轮**未跑全量 59 领域**（0 次；小集合无稳定提升 + token 预算约束，符合“≤2 次、 ideally 1、无小集合胜出不复跑全量”规则）。剩余失败类别与 Phase C 报告一致：内容材料不完整、答案泄漏/提示过明、领域事实/答案键/图形几何错误、视觉/控件适配残余；最突出的是 **flash repair 在 critic 指出问题后仍震荡/改坏**（基线与实验均如此）。

## 4. Token / 调用 / 时延统计（本 continuation session）

| 运行 | 记录数 | 生成侧 tokens | 生成侧 calls | judge tokens | 合计 tokens | 模型 |
|---|---:|---:|---:|---:|---:|---|
| Baseline 小集合 | 9 | 204,536 | 49 | 83,197 | 287,733 | 全 deepseek-flash |
| After1（H1，已回退） | 9 | 195,742 | 48 | 65,247 | 260,989 | 全 deepseek-flash |
| **本 session 合计** | **18** | **400,278** | **97** | **148,444** | **548,722** | **全 deepseek-flash** |
| 历史 Phase D v1 run1（上一位 worker，非本 session） | 60 | 1,364,883 | 359 | 491,393 | 1,856,276 | flash + 旧质量档 |
| 历史 trial1 / trial2（非本 session） | 12 / 12 | 265,265 / 209,803 | 70 / 68 | 106,985 / 0（402） | — | flash + 旧质量档 |

- 本 session 全量矩阵 0 次；小集合 2 次（baseline + after1），合计 548,722 tokens，**全部 deepseek-flash**，远低于 Phase C 单次全量（生成 923k + judge 约 0.9M tokens）与历史 Phase D v1 的 1.85M tokens。

## 5. 测试与复现（最终代码）

```bash
cd forge-app/src-tauri && cargo test --bin forge   # 118 passed; 0 failed; 2 ignored
cd forge-app/src-tauri && cargo build --bin forge  # debug build ok
cd forge-app && node e2e/run.js --no-window         # 266/266 passed
```

小集合复现命令（默认全 Flash；`--only` 固定 9 条）：
```bash
cd forge-app/e2e/real-domain-matrix
node run-matrix.js --owner-go \
  --only go-owner-fixture,negotiation,philosophy,algorithms,film-language,piano-theory,color-theory,junior-math,mechanics \
  --out ../../qa/domain-matrix-phaseD/smallset
node judge.js --records ../../qa/domain-matrix-phaseD/smallset/records.jsonl --out ../../qa/domain-matrix-phaseD/smallset/judgments.jsonl --concurrency 6
node analyze.js --out ../../qa/domain-matrix-phaseD/smallset
```

## 6. 交付与未决

- PR #11 分支新增提交：全 Flash 默认迁移 + QA harness 默认/报告更新 + Phase D 报告/小集合记录（不合并）。
- 未决：Phase C 代码在“全 Flash”下的小集合基线为 5/9；原始 Phase C Run2 记录缺失，无法给出同一批旧记录的 flash re-judge 基线。下一步若要继续冲 80%，应优先做**通用 repair 收敛**（critic 问题→最小补丁/结构化字段修复，而非整篇重写；失败时简化而非硬造图），并在新的小集合上验证后再跑全量。

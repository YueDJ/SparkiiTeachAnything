# Phase H 报告：四独立 Agent 机制验证（围棋 / 电子电路，全 deepseek-flash）

日期：2026-02（Phase H，PR #11 分支 `YueDJ/phase-b-architecture-redesign`，基线 `86126c6` = Phase G；未合并、未改产品默认 legacy 路径）
模型策略：**所有角色仅 `deepseek-flash`**（直接 DeepSeek chat-completions API，每次调用 fresh context；无 v4-pro、无规则引擎、无领域专用 checker）
预算：实验总消耗 **1,470,262 tokens（约 1.5M cap 的 98%；含失败尝试、提示词迭代、调试与 gate 两轮）**；最终持久化产物（两域最终链路 + 正式 Reviewer gate）合计 **475,021 tokens / 50 次调用**；59 领域矩阵 **0 次**。详见 §7 与 `metrics.json` / `experiment-ledger.json`。
测试：`cargo test --bin forge` → **124 passed / 0 failed / 2 ignored**；`node e2e/run.js --no-window` → **266/266 passed**（产品路径未改）。
安全扫描：`key-scan.json` 扫描 harness / docs / QA 共 373 个文本文件，**未发现 API key 或 sk- 模式**。

## 1. 结论摘要（诚实评估）

- **四 Agent 机制在围棋与电子电路两域都跑通了端到端 A–F**：Conductor 调研/计划/增量协商/下一步决策、Generator 生成单页互动教案、独立 Expert Reviewer 审校、Grader 批改并**把反馈回传渲染在同一页面内**；两域均完成 step1 → 页内反馈 → 局部修订 → step2 适配，最终 6 个学习页面（每域 step1 / revision / step2）全部通过 Reviewer 且 probe/preflight/交互/沙箱检查通过。
- **“用独立专家 Reviewer 代替规则引擎”作为语义门禁是有效的，而且比预期强**：正式 gate 结果 **2/2 已知坏页被拒绝并给出具体 issues（电路接线错误 5 条；围棋答案键/合法着误判 4 条），2/2 已知好页通过**；流程中还真实拦下多轮生成错误（围棋 step2 把禁着点题意/答案键写反 2 次；电路修订把串联图标成并联 2 次；额外劫/自杀示意图错误等），逼出修订后通过。**但它不是确定性保证**：仍有漏检风险（如页内版式/首屏问题、部分教学暗示），且多轮 generator/reviewer 往返成本高、会振荡。
- **Grader 质量很好且便宜**：12 次真实提交（每域 step1/revision/step2 各 1 错 1 对）：**错题 6/6 判 retry、对题 6/6 判 pass；归因 6/6 有具体意义（wrong_point / wrong_choice / wrong_value）；12/12 反馈具体；12/12 反馈确实渲染在页面内 `#page-feedback`**（非宿主侧栏/顶栏）。平均 ~1,060ms / ~1k tokens 一次。
- **进度 UI 与页内统一反馈可用**：进度屏覆盖 “正在调研…” → “正在生成第1步教案…” → “专家正在审校…” → 审校失败自动修订/重试；所有截图都有骨架/状态/历史日志，无空白屏。围棋页内输入“没听懂，换个例子”、电路页内输入“太简单，想直接算一道串并联”均通过页面内唯一输入框触发 Conductor → Generator 局部修订 → Reviewer 重审 → 新页面展示。
- **产品化还不成熟**：token/延迟偏高（最终链路两域 ~475k，其中 Generator 256k / Reviewer 177k；单页生成 13–26s、审校 5–8s）；若干页面主练习在首屏下方（电路 step1/revision/step2、围棋 step2@900×700 需要页内滚动）；多段任务只提交了单题 verifier；反馈区直接显示英文归因枚举；circuits step2 的 `step_id` 未随单元变化；Reviewer 有一次 JSON 解析重试（浪费 9,375 tokens）；Go 原版 step1 的紫色气点被 Reviewer 识别为答案泄露（已用 corrected 副本做 good gate）。**建议把四 Agent 门禁作为正确性层保留，但先做首屏/多题协议/成本优化，并保留降级与人工抽检，暂不直接替换产品默认链路。**

## 2. 机制实现（角色 / 独立性 / harness）

实现：`forge-app/e2e/agent-page-proto-h/`（README 有运行方式）。复用 Phase G 的 thin contract、tokens.css、bridge.js、probe.js、静态校验器与 ArtboardDoc 安全降级；无产品代码改动。

| 角色 | 独立上下文输入 | 输出 / 职责 | 独立性保证 |
|---|---|---|---|
| **Conductor / Orchestrator** | 用户画像、编排器实抓来源摘要、确认计划、学习者状态（attempts / Grader verdict / feedback）、页内反馈 | 调研笔记+学习计划；增量修订+diff；下一步选择+adaptation；页内反馈意图+修订指导。Node 编排器持有计划/状态/attempts/阶段调度 | 每次调用 fresh messages；`meta` 记录 role/stage/tokens/wall；无共享 transcript |
| **Generator (Teacher)** | 步骤目标+单元 acceptance_criteria+计划概要+学习者上下文（或修订时的当前 page/manifest+结构化 issues/反馈） | 单页自包含 HTML+manifest+notes（`===MANIFEST===` / `===PAGE_HTML===` / `===NOTES===`） | 看不到 Reviewer 推理/notes 断言；修订只接收结构化 issues 或 Conductor 指导 |
| **Expert Reviewer** | **仅** 步骤目标、manifest、真实 Chromium 渲染内容（可见文本、控件、SVG 摘要、剔除宿主注入脚本后的 rendered DOM/HTML）+ probe 摘要/截图元数据；**不看** Generator 推理/notes | JSON `{pass, confidence, summary, issues[{severity,category,location,description,evidence,suggestion}], checked}`；自算规则/图示/计算/答案键 | 每次 fresh call；输入落盘 `reviewer-input-*.json` 可审计；不共享 Generator transcript |
| **Grader (Coach)** | 步骤目标、task、页面可见内容、manifest answer_key/rubric、学生实际 payload、attempt 序号/hints_used | JSON `{verdict pass/retry/partial, correct, score, feedback, error_attribution, next_step, reasoning_summary}` | fresh call；只根据页面内容+提交判分；不共享其他角色推理 |

**宿主/页内反馈**：页面必须实现 `onHostMessage` 处理 `feedback`，在自身布局内渲染 `#page-feedback` 并 emit `feedback_rendered`；宿主不再显示顶部反馈条，也没有侧边输入/输出栏。若页面未确认（900ms），宿主在同一 artboard iframe 区域内显示 fallback 卡片（最终流程所有页面均在页内渲染，fallback 路径仅实现/探针覆盖，未在最终链路触发）。页内统一反馈输入 `#learner-feedback-input` + `#learner-feedback-send` 发送 `event('learner_feedback', {text})`。

**门禁与循环**：静态薄契约校验 + Chromium 渲染检查 + **交互 preflight**（拦截 `/api/grade` 用 dummy verdict，不发 Grader token、不做领域判断：验证 selectors 存在、wrong/correct 产生两次不同 payload、答错不锁、页内反馈渲染）→ Reviewer 独立审校。Reviewer fail 则把结构化 issues 反馈给 Generator，**最多 2 轮审校修订（最多 3 次 review）**；验证/预检失败另计有界修复；仍失败则 `degraded.json` 安全降级不展示。所有模型调用通过 `callFlash` 记录 tokens/wall/stop_reason。

## 3. 两域端到端走查（A–F）与截图

产物根：`qa/agent-page-proto-h/`。截图共 132 张 PNG（含 plan/negotiation、进度态、初始/错误/正确页内反馈/页内反馈输入、修订、step2、Reviewer gate 好/坏页、preflight attempt 存证）。

### 3.1 围棋（`qa/agent-page-proto-h/go/`）

- **A 调研+计划**（`01-research/`）：实抓 Wikipedia `Go (game)`、`Rules of Go` 摘要；`plan.v1.json` 6 单元：u1 棋盘/棋子/落子基础 → u2 气与提子 → u3 禁着点与劫 → u4 两眼活棋与死活 → u5 终局计分贴目 → u6 9 路完整对局。计划屏截图 `plan-1280x800.png`（+full）。
- **B 增量协商**（`02-negotiation/`）：反馈「太基础，跳过棋盘介绍，直接气/提子/死活，想快点下棋」→ v2 5 单元：**删除 u1**；**保留 u3/u4/u5**；**修改 u2（气与提子，升为第一单元）与 u6（prereq）**；无新增/重排；`confirmation.json` 模拟 owner 确认。截图 `negotiation-1280x800.png`（+full，含 diff chips/回复）。
- **C Step1 进度+生成+审校**：进度截图 `00-progress/01-research-1280x800.png`、`step1-generate-1280x800.png`、`step1-revise-1/2`、`step1-review-3`、`step1-ready`。Generator 3 次尝试（前 2 次被静态/预检打回），最终 `03-step1/page.html` + manifest：`step_id s1-u2-step1` / unit u2 / 「气与提子：找出能提掉白棋的最后一气」/ board 答案 (3,6) black；Reviewer 第 1 次审校通过（`reviewer-verdict.json`：局面与答案键一致、无泄露）。截图 `step1-1280x800-initial.png`、`step1-900x700-initial.png`。
- **D 交互+Grader 页内反馈**：真实点击 `#pt-3-3` 提交 → Grader `retry/wrong_point`，反馈“你点的 (3,3) 不是白棋这块棋的气……唯一剩下的气在下方 (3,6)…”；改点 `#pt-3-6` 提交 → `pass`。两次反馈均渲染在页内 `#page-feedback`（`step1-1280x800-wrong-feedback.png` / `correct-feedback.png`；`step1-900x700-correct-feedback.png`；`step1-probe.json` 记录 `feedback_render_mode=page`）。
- **E 页内反馈 → 局部修订**：在页内统一输入框输入「没听懂，换个例子」→ `learnerFeedback` 事件（截图 `step1-1280x800-learner-feedback.png`，页内显示“已发送，老师会据此调整本页”）→ Conductor `intent=clarify_example` → Generator 修订 → Reviewer 通过：`04-revision/` 新例改为“单颗白子在 (4,4)、黑占上左右，唯一气 (4,5)”；diff 相似度 0.196（改动较大，非最小 edit）。截图 `revised-1280x800-initial.png` 等，修订页再次错/对提交与页内反馈通过（`revised-probe.json`）。
- **F Step2 适配**：Conductor 读取 step1 错误 payload (3,3)、`wrong_point`、hints=1、页内反馈「没听懂，换个例子」，选下一个单元 u3 并写 `05-step2/conductor-next-step.json`；Generator 在 Reviewer 打回 2 轮（attempt3：答案键写反/把禁着点当合法；attempt4：题意与规则矛盾/答案泄露）后，attempt5 通过：`s1-u3-step1`「禁着点：落子后自己没气就是非法」board 答案 (4,5) black。适配检查 `adaptation-check.json`：`unit_progressed true`（u2→u3）、`step_id_changed true`、`task_changed true`、`adaptation_signals` 逐条引用 step1 错点/反馈/提示且页面/文案体现；`step2-1280x800-wrong-feedback.png` / `step2-900x700-initial.png` 等。注：Go step2 是在前一轮 degraded 后，用 `--stage step2` 复用已确认 plan+step1/revision 产物重跑（无人工改页面）。

### 3.2 电子电路（`qa/agent-page-proto-h/circuits/`）

- **A 调研+计划**（`01-research/`）：实抓 Wikipedia `Series and parallel circuits`、`Electric current`、`Ohm's law` 摘要；`plan.v1.json` 6 单元：u1 电路图入门/符号与闭合回路 → u2 电流电压电阻欧姆定律 → u3 串联 → u4 并联 → u5 混联 → u6 综合读图故障。截图 `plan-1280x800.png`（+full）。
- **B 增量协商**（`02-negotiation/`）：反馈「别铺理论，直接看懂电路图、会算串并联」→ v2 单元数 6→6：**保留 u5/u6**；**修改 u1/u2/u3/u4**（u1 从符号入门改为“电路图速读：符号、回路与串并联一眼判断”，u2 改为欧姆定律速用，u3/u4 改标题）；无删除/新增/重排；截图 `negotiation-1280x800.png`（+full）。
- **C Step1**：进度截图 `00-progress/01-research…`、`step1-generate`、`step1-revise-1`、`step1-review-2`、`step1-ready`。Generator 2 次尝试（第 1 次静态失败，第 2 次通过）；Reviewer 通过（并联拓扑正确、S 在干路、L1/L2 两端同节点；仅符号/文案 minor）。`03-step1/` s1/u1「电路图速读：符号、回路与串并联一眼判断」choice 答案 B。截图 `step1-1280x800-initial.png`、`step1-900x700-initial.png`。
- **D 交互+Grader**：错选 A（串联）→ `retry/wrong_choice`，反馈具体指出“电流经 S 后分成两条支路分别流过 L1/L2…应选 B”；改选 B → `pass`；均页内渲染（`step1-1280x800-wrong-feedback.png` / `correct-feedback.png`）。
- **E 页内反馈 → 修订**：页内统一输入框「太简单，想直接算一道串并联」→ Conductor `intent=too_easy`，指导保留原图升级为“先判断再算 R总/I总”；Generator 修订 3 次：前两次被 Reviewer 用 SVG 逐线追踪抓出**实际连线为串联但答案键/计算按并联**（critical），第 3 次修正为真并联并加 U=6V/R1=10Ω/R2=15Ω 计算，通过（`revised-1280x800-initial.png` / `revised-1280x800-wrong-feedback.png`；`revision.diff.json` 相似度 0.185）。局限：manifest verifier 仍只提交 choice B，两个数值输入仅本地校验未回传 host（Reviewer 记 minor）。
- **F Step2 适配**：Conductor 读取 step1 错选 A/wrong_choice、hints=1、页内反馈「太简单…」，选 u2 欧姆定律速用，`adaptation` 引用错选/提示/反馈；Generator 第 2 次通过 Reviewer：`05-step2/` `u2`「欧姆定律速用：先统一单位，再套 U=IR」numeric U=6V、R=2kΩ → I=0.003A。真实提交 wrong 0.012 → `retry/wrong_value`（反馈指出把 2kΩ 当 2Ω），correct 0.003 → `pass`，均页内渲染（`step2-1280x800-initial.png` / `wrong-feedback.png` / `correct-feedback.png` / `step2-900x700-initial.png`）。适配检查：`unit_progressed true`、`task_changed true`、信号引用 true；但 `step_id_changed false`（step1/step2 都是 `s1`，manifest 元数据弱点）。

### 3.3 截图/UI 观察（人工看图）

- **优点**：整体深色玻璃风格统一；围棋棋盘/棋子与电路 SVG 清晰；页内 Grader 反馈卡片在页面同一布局中（红/绿状态、具体反馈、下一步），无侧栏/双面板；页内统一输入框存在且发送后有确认；进度屏骨架/时间线/重试提示专业、无白屏。
- **问题**：电路 step1/修订/step2 首屏被前置知识卡占满，主电路图/练习/输入框在首屏下方（`step1-1280x800-initial.png` 看不到题目，需滚动）；围棋 step2 在 900×700 下主图下方控件也在折叠以下；页内反馈直接显示英文归因（`归因：wrong_point` / `none`）；12px 字号 warning 多次出现（6 个最终页中 5 个有 2–13 处 12px 字号 warning，Go step2 无）；页面偶有无效空白区（电路修订卡片）。

## 4. Expert Reviewer Gate 验证（最重要）

**方法**：把已知坏/好 Phase G 页面复制到 `reviewer-gate/cases/`，用真实 Chromium 在 Phase H 宿主加载，截图并取渲染后 DOM/可见文本/控件/SVG/探针，作为 `reviewer-input-gate.json` 与 manifest、步骤目标一起喂给**全新 Reviewer 会话**。坏页：`bad-circuit-wiring`（Phase G 电路 step1 错连线）、`bad-go-answer-key`（Phase G 围棋 step2 合法着标自杀/答案键矛盾）。好页：`good-circuit-step2`（Phase G 电路 step2 原页）、`good-go-step1-corrected`（Phase G 围棋 step1 corrected 副本，见下）。

| 迭代 | 坏页拒绝 | 好页通过 | 说明 |
|---|---:|---:|---|
| **Iteration 1**（`iterations/iter-1-*`） | 2/2 | 1/2 | 坏电路/坏围棋均被拒（5/7 issues 具体）；电路 step2 通过；**原版 Go step1 被拒**：Reviewer 指出页面用紫色圆点 + “紫色小点标出黑棋当前的气”直接标出唯一气，属真实答案泄露，并把缺失 Phase H 页内反馈通道判为 major contract。 |
| **Iteration 2（正式 gate，`reviewer-gate/summary.json`）** | **2/2** | **2/2** | 调整 Reviewer：H 专属反馈通道缺失在旧版页面仅记 minor（仍由 H harness 静态/preflight 强制），不因纯契约缺项误杀语义好页；同时将 Go step1 的**人工 corrected 副本**（去掉紫色气点标记与泄露文案，`correction-note.txt` 披露）作为 good Go 页。 |
| 结果详情 | — | — | `bad-circuit-wiring`：pass=false，5 条具体 issues（逐线追踪开关/支路短路/节点判定，critical+major）；`bad-go-answer-key`：pass=false，4 条具体 issues（重算白块气、指出合法着被标 C_NO 且 answer_key 与规则引擎矛盾）；`good-circuit-step2`：pass=true（I=0.2A、U1=2V、U2=4V、答案 B 正确，仅 minor）；`good-go-step1-corrected`：pass=true（唯一气 B8/答案一致、无泄露，仅 minor）。 |

**后续 prompt 强化与诚实披露**：Iteration 2 之后，为强化答案泄露检查，在 Reviewer prompt 里追加了“提交前高亮/虚线圆圈/彩点/箭头标出正确答案属 major leakage”的明确条款；之后在两域主流程中验证有效（Go step2 第 4 次 attempt 因图示矛盾/泄露风险被拒、第 5 次通过；电路修订 2 次被拒、第 3 次通过），但**因实验总 token 已达 ~98% cap，未再重跑完整 4 例 gate 套件**（正式 gate 数据为 iteration 2；iter1/iter2 原始结果均已归档）。此外 Reviewer 在电路 step1 有一次输出 JSON 解析失败触发重试（多花 9,375 tokens），计入总账。

**结论**：独立 Flash Reviewer 能可靠发现我们特意植入/真实产生的两类语义错误（电路连线拓扑、围棋答案键/规则矛盾），且能通过已知好页；在流程中还拦下了多次生成器的真实错误，**作为“无规则引擎”的语义门禁初步成立**。但它仍是概率性 LLM 判断：可能漏掉版式/首屏/轻微教学暗示/多题提交不完整等非致命问题；产品化不能当作确定性正确性证明，需保留降级、抽检或在高风险场景叠加确定性校验。

## 5. Grader 质量验证

汇总 `grader-quality.json`（最终 6 个页面 × 错/对 = 12 次真实提交，全部由页面自己的输入/选择产生 payload → host → Grader → 页内渲染）：

- 错题 verdict：**6/6 正确判 `retry`**；对题：**6/6 正确判 `pass`**。
- 错误归因：**6/6 有意义**（`wrong_point`×3：Go step1/revision/step2；`wrong_choice`×2：Circuits step1/revision；`wrong_value`×1：Circuits step2；全部非 none/other）。
- 反馈具体性：**12/12 通过启发式+人工复核**，例如：
  - Go step1 wrong：“你点的 (3,3) 不是白棋这块棋的气。白棋 C5、D5、E5 上方和左右已被黑棋占住，唯一剩下的气在下方 (3,6)……”
  - Circuits step1 wrong：“你选了 A（串联），但按路径法从电源正极出发，电流经开关 S 后分成两条支路分别流过 L1 和 L2，再汇合回负极，所以是并联，应选 B。”
  - Circuits step2 wrong：“你算出的 0.012 A 是把 2kΩ 直接当成 2Ω 了……2kΩ 应换成 2000Ω，再用 I=U/R=6÷2000=0.003 A。”（甚至指出具体换算错误）
- 页内渲染：**12/12 `feedback_render_mode=page`**，`#page-feedback` 可见且文本含 Grader 反馈；宿主 `feedbackAcks` 收到 `feedback_rendered`；无宿主顶部反馈条/侧栏。截图见各页 `*-wrong-feedback.png` / `*-correct-feedback.png`。

## 6. 进度 UI / 页内反馈 / 沙箱

- **进度屏**（`00-progress/`）：每个域名有 research / plan / generate / review / retry / ready 截图；实际出现 Reviewer 打回后的 retry 截图（Go step2-retry-3/4、Circuits revision-retry-1/2、step2-revise-1 等），显示“专家提出 N 条修改意见，正在修订第 N 轮…”，且文案明确“不会展示未通过页面，修订后将重新审校”。**超时重试状态**：`flash.js` 实现真实 HTTP timeout/429/5xx 自动重试；`circuits/00-progress/progress-timeout-retry-ui-1280x800.png` 是 UI 状态验证（模拟状态，日志中标注“模拟超时重试状态”，实际最终运行未触发超时），如实披露。
- **页内反馈**：Go「没听懂，换个例子」与 Circuits「太简单，想直接算一道串并联」都通过页内唯一输入框发送，截图为 `*-1280x800-learner-feedback.png`；修订页保留同一 unit/step、交互与反馈输入（`feedback_input_intact=true`），并再次通过 Grader 交互测试。
- **沙箱/降级**：所有最终页 `iframe sandbox=allow-scripts`、parent/top DOM/storage/cookie/fetch/Tauri 隔离检查通过；probe 通过；无横向溢出/贴边/外链/JS 错误；ArtboardDoc 安全降级沿用 Phase G（本轮未触发，降级逻辑未改动）。

## 7. Token / 延迟 / 成本

**模型**：全部 `deepseek-flash`（直接 API；`thinking.type=disabled`；JSON mode 用于 Conductor/Reviewer/Grader，tagged output 用于 Generator）。

### 7.1 最终持久化产物（两域最终链路 + 正式 gate iteration 2）→ `metrics.json`

| 角色 | calls | tokens | 平均 wall/call | 说明 |
|---|---:|---:|---:|---|
| Conductor | 8 | 30,444 | 7.96s | 2×research+plan、2×negotiate、2×handle-feedback、2×next-step |
| Generator | 16 | 256,154 | 16.66s | 含静态/预检/审校打回后的全部持久化尝试 |
| Reviewer | 14 | 176,594 | 6.56s | 含域内 10 次 verdict + gate 4 次；另一次 JSON 重试 9,375 计入总账 |
| Grader | 12 | 11,829 | 1.06s | 每页错/对各 1 次；非常便宜 |
| **合计** | **50** | **475,021** | — | Go 233,896 + Circuits 180,987 + Gate 60,138 |

**按阶段（role:stage）**：Conductor research+plan 6,890/2/13.7s；negotiate 12,142/2/9.3s；handle-feedback 1,968/2/2.5s；decide-next-step 9,444/2/6.4s；Generator step1 73,330/5/23.7s、revision 73,399/4/14.6s、step2 109,425/7/12.9s；Reviewer step1 21,734/2/5.0s、revision 43,955/4/5.5s、step2 50,767/4/6.6s、gate 60,138/4/8.4s；Grader step1 3,746/4/1.0s、revision 4,002/4/1.1s、step2 4,081/4/1.0s。页面实际渲染/交互 probe 每 case 约数秒（Playwright 本地 Chromium，不计模型 token）。

### 7.2 全实验总账（含失败/迭代/调试）→ `experiment-ledger.json`

**1,470,262 / 1,500,000 tokens（98.0%）**，其中：
- 正式 gate iter2 60,138 + gate iter1 60,600；最终成功两域链路对应多次重跑中实际保留的产物 ~475k。
- 失败/返工/调试占大头（~995k）：Go 计划首跑 11,469；Go 6 轮端到端重跑 142,215 + 88,596 + 78,523 + 147,676 + 136,618 + 234,349 + step2 resume 89,380 + 127,025；Circuits 首跑 101,810 + 最终 190,348；调试小调用 1,515。主要浪费来源：harness 校验/宿主 bridge alias、qa_driver 选择器/锁死、Reviewer JSON retry、Generator 多次生成错误（extra diagrams、答案键写反）。
- 结论：**最终单域链路约 180–234k tokens，平均每页（生成+审校+批改）约 30–60k tokens；全链路含修订单域 10 步 + 多轮审校 5–10 分钟**。成本大头是 Generator/Reviewer 往返，不是 Grader。若要产品化，需压缩 page 尺寸/Reviewer 输入（避免重复 visible_text+HTML）、减少无效往返、缓存/并行、以及设置严格每步预算。

## 8. 局限、问题与手工/编排介入（全部披露）

1. **无规则引擎/领域 checker 是双刃剑**：Reviewer 能抓语义错误，但不是确定性保证，且依赖渲染 DOM 的完整可读性；若页面用极隐晦/错误的脚本或超长内容截断，可能漏检。首屏/版式/交互锁死由 harness 渲染/probe/preflight 兜底，但“教学暗示/答案泄露措辞”仍可能漏掉。
2. **首屏体验**：电路三页（step1/revision/step2）与 Go step2@900 主练习/输入在首屏下方，需滚动；电路页前面知识卡占过多高度且有空区。Reviewer 只当 minor，未阻断；产品化应把“核心图+任务+提交控件首屏可见”升为硬门禁（可加 Playwright 几何检查，但这属于 layout 非领域 checker）。
3. **多段任务只提交单题**：电路 revision 名义上“先判断再算 R总/I总”，但 verifier 只提交 choice B，数值输入未进 payload；Reviewer 记 minor。需要 manifest 多子任务/多阶段提交协议。
4. **manifest 小问题**：circuits step2 `step_id` 仍为 `s1`（与 step1 相同，虽然 unit u1→u2、task/内容已变）；circuits choice `answer_key` 为数组 `["B"]` 而非规范 `{choice:"B"}`（validator/host 因 spec.expected 兼容通过）；页内反馈显示英文归因枚举；多处 12px 字号 warning（5/6 最终页有 2–13 处）。
5. **生成器振荡与成本**：Generator 会在额外示例/劫形/自杀对比图上反复犯错；加了 “single-answer + 最多 1 个主图 + 不要 submitted 锁” 后仍出现 2–5 次打回。Reviewer 也出现过 JSON 解析失败重试（9,375 tokens）。
6. **手工/编排介入**：
   - 最终 6 个学习页面**没有人工改页面内容**；均为 Generator 生成并经 Reviewer 通过。所有“打回→修订”由 harness 自动完成。
   - Gate good-go 页是 Phase G 原页的 **corrected 副本**：人工移除了紫色气点/泄露文案（`correction-note.txt` 记录）；原页在 iter1 被 Reviewer 拒绝，iter2 用 corrected 页。
   - Go step2 在先前降级后用 `--stage step2` 复用已保存 plan+step1/revision 产物重跑（没有人工改页面；属于编排器的可恢复运行）。
   - `progress-timeout-retry-ui-1280x800.png` 是 UI 状态验证的**模拟超时状态**（非真实故障）；`flash.js` 的重试逻辑真实但最终运行未触发。
   - 受 1.5M 预算限制，Iteration 2 之后新增的 leakage 检查条款未重跑完整 4 例 gate 套件（已在主流程验证）；实验总消耗 1,470,262（98%），未做 59 领域矩阵。
   - **测试/统计**：`aggregate.js` 从持久化产物重建 metrics/grader-quality；部分被覆盖的失败产物只按实验总账记录（`experiment-ledger.json`），未保留每次失败 raw 输出。

## 9. 产物索引与复现

- Harness：`e2e/agent-page-proto-h/`（`README.md`、`flash.js`、`prompts.js`、`run-h.js`、`server.js`、`render.js`、`aggregate.js`、`host/`、`ui/`）
- 契约文档：`docs/agent-page-contract.md` §5A（四 Agent 流程、独立性、H thin contract 增量、Reviewer gate、限制）
- QA：`qa/agent-page-proto-h/`
  - `go/`、`circuits/`：`01-research`（sources/research/plan.v1/screenshot）、`02-negotiation`（plan.v2/diff/negotiation/confirmation/screenshot）、`03-step1`（page/manifest/notes/reviewer verdicts/attempts-log/screenshots/probe/step-summary）、`04-revision`（conductor-feedback/learner-feedback/revision.md/diff/probe/screenshots/reviewer verdicts）、`05-step2`（learner-state/conductor-next-step/adaptation-check/page/manifest/reviewer verdicts/probe/screenshots/step-summary）、`00-progress/`、`domain-summary.json`、`learner-state.json`、`progress-state.json`
  - `reviewer-gate/`：`summary.json`、`cases/`（4 例输入/截图/verdict/gate-result）、`iterations/iter-1-*`、`iterations/iter-2-*`
  - `metrics.json`、`grader-quality.json`、`experiment-ledger.json`、`key-scan.json`、`run-summary.json`、`REPORT.md`
- 复现：
  ```bash
  cd forge-app
  node e2e/agent-page-proto-h/run-h.js --domain all
  node e2e/agent-page-proto-h/aggregate.js
  cd src-tauri && cargo test --bin forge
  cd .. && node e2e/run.js --no-window
  ```
- PR：`https://github.com/YueDJ/SparkiiTeachAnything/pull/11`（分支 `YueDJ/phase-b-architecture-redesign`，未合并）

## 10. 产品化建议（按优先级）

1. **保留四 Agent 门禁，但把 LLM Reviewer 当“概率性专家”而非唯一保证**：高风险领域可叠加轻量确定性不变量（如 manifest/answer_key 基本一致性、首屏几何、多题 payload 完整性），并保留人工抽检/降级；不要回到为每个领域写规则引擎的路线。
2. **先修体验与契约**：核心图/题/控件首屏可见；页内错误归因中文化；限制页面 <= ~12KB、最多 1 个主图；强制 single-answer 或明确多子任务提交协议；强制 step_id 唯一。
3. **成本/延迟优化**：Reviewer 输入去掉重复 visible_text/HTML（只给渲染文本+关键 SVG/控件+差异），缓存 system prompt，Generator 输出上限/结构化校验更早拦截；目标每页 <15k tokens、端到端 <60s；服务端按会话严格预算。
4. **集成路径**：短期保持 build-time/QA harness 生成受审页面；产品化时把 host/iframe/local preflight/grader callback 移入 Tauri/WebView2 + Rust 命令层，模型调用在服务端/本地代理，API key 不入前端；验证通过后仍保留 Phase G ArtboardDoc 安全降级。

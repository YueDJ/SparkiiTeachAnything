# Phase G 报告：薄契约 + 风格外壳 + Agent 生成互动页面（围棋 / 电子电路，全 Flash）

日期：2026-02（Phase G，PR #11 同一分支 `YueDJ/phase-b-architecture-redesign`，基线 `42d2f84`；不合并、不改产品默认 legacy 路径）
模型策略：**所有模型仅 `deepseek/deepseek-flash`**（Pi runtime `deepseek/deepseek-flash`、宿主 rubric 服务 flash；**无 v4-pro**；未调用独立 LLM judge，质量评估由本 agent 基于 45 张真实截图 + probe JSON + 页面/manifest 审查给出）
预算：原始 Pi 累计 **1,011,113 tokens**（约 1M，超出 11,113；其中 **465,777 tokens** 消耗在 smoke（5,267）+ 失败尝试/修复（460,510），见 §7），全量 59 领域矩阵 **0 次**。新增文件已做 key/token 扫描：**无 API key、无 sk- 模式落盘**。
测试：`cargo test --bin forge` → **124 passed / 0 failed / 2 ignored**；`node e2e/run.js --no-window` → **266/266 passed**（未改动产品路径）。

## 1. 结论摘要

- **薄契约 + 宿主外壳 + 沙箱 iframe + 自由生成页面这条链路是通的**：两域都完整跑完 研究计划 → 增量协商 → step1 页面 → “没听懂/换个例子”修订 → step2 自适应 → 真实 Chromium 渲染/交互/沙箱/降级测试；所有最终页面通过静态校验、布局/字号/边距检查、错误/正确两次提交判分、提示/主题/重置消息与 sandbox 隔离检查；无 fallback 触发（降级路径用坏页面与强制降级单独验证通过）。
- **生成质量“看起来像产品”，但领域语义正确性仍是硬伤**：视觉/排版/交互/自适应都明显好于固定组件模板（尤其电路 step2 与围棋修订页），但本轮真实抓到了两个确定性检查抓不到的严重错误：
  1) **电子电路 step1 第 1 题“串联”电路图连线错误**（L2 上端与开关上端悬空、电池正极经底边导线短接，路径高亮还跳过非导线线段）；
  2) **围棋 step2 第 1 题答案键错误**（把白棋落在 (8,4) 标成“自杀/不能下”，但按围棋规则该点连接白块且气很多，是合法着；manifest 又用 board 点 (8,4,white) 作为“正确提交”，与“不能下”题意自相矛盾）。
  说明：**当前宿主探针能保证安全/布局/协议/判分执行，但不能保证学科正确**；产品化必须加独立领域 checker（围棋规则重算/电路网表或图形语义校验）或强制 critic 自检。
- **增量协商与自适应是真实可验证的**：围棋保留 u4/u5/u6、改 u1/u2、删 u3（跳过基础数气，直接气与提子）；电路保留 u3/u6、改 u2/u4/u5、删理论单元 u1（第一单元变 u2 读图）。step2 都引用了 step1 的具体错误与提示/反馈信号并推进到下一单元。
- **成本/延迟可控但需工程优化**：调优提示后电路全链路 5 阶段仅 **147,405 tokens / ~121s Pi wall**（step1 34.9k/2 turns/46s；step2 38.8k/3 turns/31s）；围棋因早期 harness bug 与修复循环烧到 858,441 tokens（含 460,510 失败/修复），不可作为产品均值。渲染 probe 每 case 5.6–6.8s（含两次截图尺寸与交互）。
- **诚实局限**：围棋 step1 字号 10px→12px、围棋 step2 错误后重试状态、电路修订换例面板为 harness 在 Pi 失败/预算保护后人工修正/补写（均在 §5/§8 明示），不算纯 agent 产物；电路修订 Pi 调用 4 回合只读未写入即触 turn cap。

## 2. 管线走查（两域完整）

产物根目录：`forge-app/qa/agent-page-proto/`。Pi 阶段使用独立 temp workdir + `PI_CODING_AGENT_DIR`，JSONL 事件/usage 落盘、密钥只经 env 传入并脱敏；研究阶段允许 bash+curl 联网，其余阶段 `--offline`。

### 围棋（domain=`go`）
1. **研究+计划**（`go/01-research/`）：Pi 实抓 Wikipedia《Go (game)》、Sensei's Library《Liberty》《Ko》，BGA 规则页 404 明确弃用；`research.md` 记录抓取与失败来源、对未抓取常识（自杀/打吃/双真眼）明确标注；`plan.v1.json` 6 单元（u1 数气 → u2 提子 → u3 禁着 → u4 死活 → u5 连接布局 → u6 9 路完整对局），首单元已是实操数气。
2. **增量协商**（`go/02-negotiation/`）：反馈「太基础了，跳过棋盘介绍，直接从实战死活题/气与提子入手，我想快点能下棋」。修订 `plan.v2.json` 5 单元：**u4/u5/u6 原样保留**；u1 合并为「气与提子入门：实战小局面边数气边落子提子」；u2 改为「打吃、逃子与禁着点」；**删除 u3**（禁着并入 u2）；`negotiation.md` 逐条说明保留/改动/新顺序；`plan.diff.json/md` 记录 kept/modified/removed/reordered；`confirmation.json` 标记模拟 owner 确认。
3. **Step 1 页面**（`go/03-step1/page.html` + `manifest.json` + `notes.md`）：9×9 内联 SVG 木纹棋盘（坐标/星位/黑白子），实战角落局面，黑 3 子唯一气在 (1,1)，点选落白子→提交；`board` verifier `{points:[{x:1,y:1,side:"white"}]}`；交互：点选可移动、可清空、正确/错误反馈；`qa_driver` 错点 `#pt-4-5`→提交（wrong_point），再点 `#pt-1-1`→提交（正确）。真实渲染：1280×800 与 900×700 无横向溢出/不贴边；提示浮层、host↔page `hint/feedback/theme/reset` 全部通过；截图 6 张。
4. **“我没听懂/换个例子”修订**（`go/04-revision/`，Pi 真实修订）：Pi 先读原页（保留棋盘/题目/qa_driver/verifier），在页尾新增可展开「换个小例子」面板：3 张迷你 SVG 从“中腹 4 气→角上 2 气→堵掉 1 气”讲清气数并回扣共享气；同时更新 hints/teaching_approach；`revision.md` 列出改动；17,185→24,171 bytes；重新渲染 + 错/对提交通过；截图 6+2 张（含展开示例面板）。
5. **Step 2 自适应**（`go/05-step2/`）：learner-state 记录 step1 首次错点 (4,5)（`wrong_point`、missed_target_points）、用 1 条提示后答对、反馈“没听懂/换个例子”及修订摘要。Pi 生成确认计划下一单元 u2-s1「这一手能下吗？打吃、逃子与禁着点」：5 题 9 路小局面 + 内置围棋规则引擎（提子/自杀/劫判定）+ 每步检查器；`manifest.adaptation` 明确引用首次错因/提示/反馈并说明脚手架调整；真实渲染/提交通过；另有 `notes.md` 4.2KB 详细说明。
   - ⚠️ 严重问题：Q1 数据/答案键错误（见 §5/§6）；主机只收到第 1 题的 board 载荷代理，其余 4 题只在页内判分。

### 电子电路（domain=`circuits`）
1. **研究+计划**（`circuits/01-research/`）：Pi 用 curl 抓 Wikipedia《Series and parallel circuits》《Electric current》正文；Ohm's law/Voltage 仅确认条目存在（extract 失败，如实标注公式为课标常识）；All About Circuits 被 Cloudflare 拦截、未采用；`plan.v1.json` 6 单元（u1 符号/电表 → u2 识别串并联 → u3 串联计算 → u4 并联/电表 → u5 等效电阻 → u6 混联），4 条来源。
2. **增量协商**（`circuits/02-negotiation/`）：反馈「别铺太多理论，直接让我看懂电路图、会算串并联」。修订 `plan.v2.json` 5 单元：**u3/u6 原样保留**；**删除偏理论的 u1**；**u2 提升为第一单元并合并符号识读**；u2/u4/u5 修改；`plan.diff.json/md` 与 `negotiation.md` 齐全；确认完成。
3. **Step 1 页面**（`circuits/03-step1/`）：4 张内联 SVG 电路图（2 灯泡并排易混图/三灯/并联带开关+电流表/电压表并联），单选项串/并联 + 第 3 题点击导线标分支点并填数量；`choice` verifier `{"choice":"串联"}`；`qa_driver` 错选并联→提交（wrong_choice）→改选串联→提交（正确）；1280×800/900×700 截图；提示/主题/重置/sandbox 全通过。
   - ⚠️ 严重问题：Q1 串联图连线错误（见 §5/§6），`notes.md` 却声称已核对正确。
4. **修订**（`circuits/04-revision/`）：反馈“我没听懂，换个例子”。Pi 调用（19,853 tok/4 turns/6.0s）只做了 4 回合只读 bash 检查即触 turn cap，**未写入任何修改**（`changed=false`）。为在 ~1M 预算内完成验证，harness 按同一修订意图在 `</body>` 前追加独立可折叠换例面板（串联/并联各一张干净 SVG + 判定判据，使用 `--sp-*` tokens、文字 ≥12px、不改原 id/qa_driver/verifier），并如实写入 `revision.md` 与 `stage-summary.json`。重新渲染/错选/正确/展开截图通过（`revised-1280x800-example-panel.png`）。
5. **Step 2 自适应**（`circuits/05-step2/`）：基于 step1 `wrong_choice` + 用 1 条提示 + 换例反馈，推进到 u3-s1「串联中的电流与电压：用定律而非直觉」：正确串联电路图（6V 电池、开关、L1/L2 单回路、电流方向箭头），先破除“电流被灯泡消耗”直觉（choice B），再算 I=0.2A、U1=2V、U2=4V 并检查 U1+U2=6V；`manifest.adaptation` 写明信号与焦点；两轮提交、提示/主题/重置通过，截图 6 张。
   - 问题：host verifier 只覆盖 choice B，数值三空仅在页内校验未提交 host；第 2 步输入区在 1280×800 首屏下方，需要页内滚动。

## 3. 真实渲染 / 交互 / 沙箱 / 降级证据

- **渲染**：Playwright 驱动系统 Chrome（headless），真实加载 `shell/host.html` → session API → sandbox iframe。每 case 在 **1280×800** 与 **900×700** 两档截图（initial / hint / wrong / correct），加示例面板/沙箱/降级证据共 **45 张 PNG**；每 case probe 5.6–6.8s。
- **交互与判分**：6 个最终页面（go step1/revised/step2、circuits step1/revised/step2）全部：提示浮层显示且 page bridge 收到 `hint`；先提交错误答案→host 记录 `correct:false` + 非 `none` 归因（wrong_point / empty / wrong_choice）；再改正确→`correct:true`；host 显示反馈条并回发 `feedback`；主题切换 `data-sp-theme` + page 收到 `theme`；重置隐藏反馈 + page 收到 `reset`。`attempts.jsonl` 与 probe `attempts` 对应（见各 case `*-probe.json`）。
- **几何/版式**：所有最终页面 `doc.overflowX=0`、`edgeHuggingCount=0`、`minFont>=12px`；host shell 在 1280/900 两档左右上边距均 ≥24px（实测 24/32px 与 24px），host 无横向溢出；页内边距/层级/对比度检查通过（剩余 warning 仅 12px 小字与 tap 大小提示，逐项记录在 probe.json）。
- **沙箱**（`sandbox-probe/sandbox-probe.json`）：`iframe sandbox="allow-scripts"`；`parent.document`、`top.location`、`localStorage`、`document.cookie` 均 `SecurityError`；`fetch('https://example.com')` 被 CSP `connect-src 'none'` 拦截（console CSP violation 记录在案）；`__TAURI__/__TAURI_INTERNALS__` 为 undefined；host 读取 `contentDocument` 为 `null`；page→host `ready`/`submit` 与 host→page `hint` 正常。
- **安全降级**（`sandbox-probe/summary.json`）：坏页面（外部脚本 + 错误 schema + 缺 sparky 协议）被静态校验拦截 → 渲染 ArtboardDoc 简单降级页（`data-fallback=1`、显示题目/提示/原因、iframe 隐藏、不加载脚本）通过；对有效 `go/03-step1` 强制 `forceFallback=1` 再次验证通过；降级状态在 host 工具栏/徽标可见。
- **截图/证据位置**：`<domain>/03-step1/step1-*.png`、`04-revision/revised-*.png`（含 example/example-panel）、`05-step2/step2-*.png`、`sandbox-probe/*.png`；每 case `*-probe.json` 含 hostGeometry、probe、attempts、hint/theme/reset、sandbox、console/pageErrors；`metrics.json`、`assessment.json`、plan/manifest/notes/revision/adaptation/learner-state 齐全。

## 4. 质量评估（用户视角 rubric，1–5；证据=真实截图+probe+页面/manifest 审查，未调 LLM judge）

| 域 / 页面 | 专业观感 | 领域正确 | 计划对齐 | 交互意义 | 版式/字体 | 可信度 | 结论 |
|---|---:|---:|---:|---:|---:|---:|---|
| 围棋 step1 | 4 | 4 | 4 | 4 | 4 | 3.5 | 好看好用；提子成功后棋盘未真正移除黑子（文案说提掉但画面保留） |
| 围棋 修订 | 4 | 4 | 4 | 4 | 3.5 | 3.5 | Pi 真实最小修订：新增“换小例子”3 图；但面板在首屏下方需滚动、页 17→24KB |
| 围棋 step2 | 4 | **1** | 4 | 4 | 4 | 2 | 结构自适应好（5 题+规则引擎），但 Q1 答案键与棋理错误，host 只代理判 Q1 |
| 电路 step1 | 4 | **1.5** | 4 | 4 | 3.5 | 2 | 观感专业、交互丰富；Q1 串联图连线错误且 notes 误称已核对 |
| 电路 修订 | 3.5 | 4 | 4 | 3 | 3.5 | 3 | 换例面板两图清晰；但由 harness 补写（Pi 触 turn cap 未写入） |
| 电路 step2 | 4 | 4.5 | 4.5 | 4 | 4 | 3.5 | 本轮最佳：电路图正确、破除直觉+欧姆定律计算正确、自适应有据；数值空未上交 host |

**诚实问题清单（按严重度）**
1. **语义错误无法被现有确定性检查捕获**：电路 Q1 图连线错误；围棋 step2 Q1 答案键错误。host 的 board/choice 判分只按 manifest 比对，没有领域重算；生成页自检（notes）还会“自信地声称已核对”。→ 产品化必须加独立 checker / 强制 critic。
2. **多题页面与薄 manifest 的单题 verifier 不一致**：电路 step1 4 题/step2 两阶段、围棋 step2 5 题，但 manifest 只描述 1 题（或 choice B），其余交互只在页内判分、host 无记录；step2 围棋用“落子 board 点”代理“选择不能下”，语义别扭且错因变成 `empty`。
3. **修订/重试体验**：围棋修订的新例面板默认在 iframe 首屏下方（hint 有指路但需滚动）；900×700 多数页面需要页内纵向滚动；12px SVG/标签仍触发小字 warning（合格但偏小）。
4. **交互状态同步**：围棋 step2 原生成页在答错后锁死选项/提交，导致 host 无法重试（harness 手工修 `state.answered` 复位后才通过）；契约已补充“答错后必须可重选再提交”，但需要生成/校验都强制。
5. **手工介入披露**：围棋 step1 坐标标签 10→12px；围棋 step2 重试状态修复；电路修订换例面板；均为 harness 在失败/预算保护后的最小修正，不是纯 Pi 产物；对应 token 失败成本仍计入。
6. **提示/反馈可用但简单**：hint overlay 只做逐条揭示；page 侧提示联动仅部分页面实现（围棋 step1/step2、电路 step2 有页内反馈）。

## 5. 领域细节核对（关键发现与复现）

- **围棋 step1**：目标黑块 (0,0),(1,0),(0,1)，白围 (2,0),(2,1),(2,2),(1,2),(0,2)，另 4 颗装饰散子不影响解；唯气 (1,1) 正确；答案/落子/判分一致。缺点：正确提交后未执行“移除被提黑子”的绘制更新（仅高亮选中点/文字说明）。
- **围棋 step2 Q1 反例**（`go/05-step2/page.html` ITEMS q1）：白子 `(8,3),(8,2),(7,4)`、黑子 `(6,3)`、候选 `(8,4)` 白。落子后白 (8,4) 邻接白 (8,3) 与白 (7,4)，整块气至少含 (8,5),(7,3),(8,1),(7,2),(6,4),(7,5)，**合法**，不是自杀；但 `expected:"C_NO"` 且 manifest `answer_key.points=[{x:8,y:4,side:"white"}]`。页面 `answerOf()` 直接返回硬编码 `expected`，规则引擎未用来校验答案键 → 错题被当成正确教学。
- **电路 step1 Q1 反例**（`circuits/03-step1/page.html` lines 167–197）：电池两极 (160,80)/(176,80)；负极 → (240,80) → L1 → 底轨 (240..316,225)；**L2 上端 (316,136) 无导线续接**；底轨右端 → (380,225) → 开关下触点 (380,88)，**开关上触点 (380,40) 悬空**；电池正极经 (80,80)→(80,225)→底轨与 L1 下端同轨，非“电源→L1→L2→开关→电源”单回路；虚线路径 `M160,80 L240,80 L240,225 L380,225 L380,40 ...` 还跳过了非导线线段。Q2/Q3/Q4 仅做结构与交互检查，未逐线验证（Q3 分支点逻辑与 Q4 电压表并联从 notes/代码看自洽）。
- **电路 step2 正确性**：单回路 6V、R1=10Ω、R2=20Ω → R总=30Ω，I=0.2A，U1=2V，U2=4V，U1+U2=6V；步骤 1 选 B（串联电流处处相等）正确；图与文案一致。

## 6. Token / 延迟 / 轮次明细（全 deepseek-flash）

Pi 每阶段 `meta.json` 记录 usage（input+cacheRead+cacheWrite+output+reasoning）、turns、wall_ms、stop_reason；累计见 `metrics.json`。

| 域 / 阶段 | tokens | Pi turns | wall | 备注 |
|---|---:|---:|---:|---|
| 围棋 研究+计划（成功） | 52,200 | 6 | 42.8s | 另失败尝试 70,539 + repair 40,369（早期预算/turn 设置不当） |
| 围棋 协商 | 45,073 | 5 | 19.3s | 增量 diff：kept u4/u5/u6；mod u1/u2；removed u3 |
| 围棋 step1 生成 | 146,224 | 9 | 42.7s | stop=token_budget（已写出有效文件）；另 repair-1 99,220 + repair-2 95,758（harness `st` bug 导致误触发，纳入失败成本） |
| 围棋 修订 | 94,232 | 7 | 25.2s | 真实新增换例面板；另 repair 54,445（修复 9px 字号） |
| 围棋 step2 | 60,202 | 3 | 51.6s | 另 repair-1 45,409 + repair-2 54,770（字号/重试状态；最终状态人工小修） |
| 围棋小计 | **858,441**（含失败/修复 460,510） | 77 | ~260s | 早期低效提示 + harness bug 拉高 |
| 电路 研究+计划 | 25,341 | 4 | 28.0s | turn_cap 时已产出合法 plan；4 来源（2 正文+2 条目确认） |
| 电路 协商 | 28,521 | 3 | 17.6s | kept u3/u6；mod u2/u4/u5；removed u1；首单元 u1→u2 |
| 电路 step1 | 34,874 | 2 | 46.3s | 一次并行写 3 文件即达标 |
| 电路 修订 | 19,853 | 4 | 6.0s | Pi 只读未写入触 turn cap；harness 按意图补写换例面板 |
| 电路 step2 | 38,816 | 3 | 31.1s | 最终页面通过，adaptation pass |
| 电路小计 | **147,405** | 16 | ~129s | 调优提示后的代表成本 |
| smoke（研究联网 sanity） | 5,267 | 3 | 3.2s | 1 次 curl 验证 |
| **合计** | **1,011,113** | 96 | **423.5s** | 约 1M（+1.1%）；其中失败尝试/修复 460,510（45.5%）+ smoke 5,267；成功阶段 545,336 |

- 渲染/交互 probe 每 case 5.6–6.8s（6 case ≈ 37s），真实截图共 45 张。
- 未调用额外 LLM judge / rubric grade（两域均用确定性 verifier；`/api/grade` flash 路径已实现但本轮未消耗 token）。所有模型调用均为 `deepseek/deepseek-flash`。

## 7. 失败与限制（诚实记录）

1. **早期提示/预算低效**：首版研究提示允许 8+ 回合 curl 导致 70.5k 超预算未写文件；随后收紧“最多 3 条 curl、首回复并行写文件”后成功（电路 plan 25k/4 turns）。首版 step1 9 回合 146k。
2. **Harness 自身 bug 造成大额浪费**：render probe 引用未定义 `st` 导致误报失败，触发围棋 step1 两次无意义 repair（195k）；probe 把渐变背景按钮误判低对比度；host CSS `.feedback[hidden]` 被 `display:flex` 覆盖导致 reset 检查误报；host frame 高度超出视口 5px。均已修复并在 `stage-summary.json` 记录；被浪费 tokens 全部保留在 `_failed-attempts/` 与 repair meta 中计入总量。
3. **turn/token cap 的副作用**：cap 在 assistant message_end 检查，单回合大幅超限会在工具执行前杀进程；本轮电路修订即因 4 回合只读触 turn cap 没写入。已把 cap 视为“预算护栏”，并在 README/REPORT 说明。
4. **网络研究**：Wikipedia REST/action=query 可用；BGA 404、All About Circuits Cloudflare 拦截；Ohm's law/Voltage 仅确认存在未取正文，已在 research/plan 标注。fallback 标注字段已实现（本轮两域 network_used=true）。
5. **rubric verifier 未实跑**：`/api/grade`（flash，key 不入浏览器）已实现并接入 host，但两域页面都是确定性 verifier（board/choice），rubric/code 路径未在真实页面验证。
6. **无独立语义 checker / 生成自检不可靠**：最严重限制（见 §4/§5）。
7. **QA driver 仍是原型胶水**：依赖 manifest 里的测试选择器；多题页面只覆盖单题提交，未做到每题/每阶段都回传 host。

## 8. 薄契约文档要点（详见 `docs/agent-page-contract.md`）

- **四件事入契约**：风格外壳+CSS tokens；薄 manifest+postMessage 提交协议（含本地判分/错误归因/rubric 服务）；沙箱（`sandbox="allow-scripts"` 不带 same-origin + 严格 CSP + 无网络/存储/Tauri/parent）；渲染后检查+有界修复+ArtboardDoc 安全降级。**不规定内容结构与教学模板**，ArtboardDoc 保留为降级/简单题兼容。
- **Token 体系**：冷灰玻璃色板、语义色、棋盘色、字体/圆角/间距 1–6、`--sp-page-pad`；宿主注入 `tokens.css`+基础 reset+bridge+probe；浅色主题通过 `[data-sp-theme="light"]`。
- **消息 API**：`window.sparky.ready/submit/resize/event/onHostMessage`；`{source:'sparky-page'|'sparky-host', type, payload}`；提交 payload `{type, value}` 与 verifier 对应；答错后可改再提交（本轮验证后补入契约）。
- **Manifest**：`agent-page-1`：schema_version/domain/unit_id/step_id/title/task/size_mode/verifier{type,spec}/answer_key/hints/sources/teaching_approach/adaptation(可选)/qa_driver(QA only)；verifier 列表 board/numeric/choice/regions/match/order/text/code/rubric；spec 与 answer_key 必须一致（validator 强制）。
- **宿主检查阈值**：静态校验 + 6s ready 超时 + post-render（横向溢出>2px、贴边<4px、字号<12px、外链、空文本、外部请求/CSP、JS 错误→降级；字号12–13/对比度/小点击目标/token 使用量/大黑块→warnings）；shell 边距≥24px；两档截图；降级用 `fallbackDoc`(artboard-1) 纯展示页。
- **安全验证**：`sandbox-probe.json` 实测 parent/top/storage/cookie 均 SecurityError、fetch 被 CSP 拦截、Tauri undefined、postMessage 双向可用；坏页面与强制降级均成功回退。

## 9. 产品化所需（下一步建议）

1. **领域正确性门禁**：为高风险领域加独立 checker（围棋：落子/气/提子/禁着规则重算答案键与图形坐标；电路：由 SVG 线段生成网络表并校验串并联/回路连通性/数值；数学/物理重算），并把 critic/自检作为强制步骤；至少对答案键独立重算，禁止页面硬编码 `expected` 绕过规则引擎。
2. **多题/多步页面协议**：一个 step 可声明多个可判分子任务（或要求页面把每个子任务进度/结果通过 `event` 上报并定义总提交），manifest 与 host 记录要覆盖页内所有练习，避免“页面教 5 题只判 1 题”。
3. **宿主落地**：把 shell/tokens/sandbox/host/本地判分移入现有 Tauri/WebView2 前端 + Rust 命令层（HTML 存本地、iframe srcdoc 注入、postMessage 校验 `source`、CSP 同款）；rubric 评分保留在 Rust/服务端用 flash；不需要 Node 常驻。
4. **计划协商 UI**：当前用固定反馈模拟；产品需聊天/可编辑计划 UI，展示 kept/modified/removed diff、确认按钮与版本；Pi 产物已带 `negotiation_history` 与结构化 diff 可直接复用。
5. **Pi 集成选项**：短期保持“外部构建/QA harness 生成 → 产品加载受检 HTML+manifest”（风险最小）；中期可选本地 agent 服务/内嵌 Rust loop，但需先解决 §7 的语义检查、回合/预算经济学与延迟；不建议把完整 Node/Pi runtime 塞进安装包（Phase F 结论）。
6. **体验打磨**：契约强制“答错可改再提交 + 所有提交回传 + 关键内容首屏不滚动/900×700 布局”；把小字 warning 升为硬约束前先统一下限（例如 SVG 标签≥11/12px）；修订面板不要放首屏以下；为页面提供真实用户 hint 联动而非只靠宿主浮层。
7. **成本模型**：tuned prompt 下每页 25–40k tokens / 30–50s；若每轮 5 stage 约 150k tokens，需要缓存/紧凑契约/并行写入/更小模型或本地草稿；把 cap 逻辑放到服务端按会话统计（避免单回合超限）。

## 10. 产物与复现

- 契约：`docs/agent-page-contract.md`；harness：`e2e/agent-page-proto/`（`README.md`、`run-proto.js`、`pi-stage.js`、`render-probe.js`、`validate-page.js`、`server.js`、`shell/`、`contract/`）。
- QA：`qa/agent-page-proto/`：`go/`、`circuits/`（plans before/after + diff/negotiation/confirmation、pages+manifest+notes、screenshots、probe.json、attempts.jsonl、learner-state.json、adaptation.json、revision.md、meta/stage-summary）、`sandbox-probe/`（沙箱/坏页面降级/强制降级）、`metrics.json`、`assessment.json`、`_failed-attempts/`（失败尝试与 token 留证）、`_smoke/`。
- 复现：
  ```bash
  cd forge-app
  node e2e/agent-page-proto/run-proto.js --domain go --stage all
  node e2e/agent-page-proto/run-proto.js --domain circuits --stage all --reuse
  node e2e/agent-page-proto/run-proto.js --stage sandbox
  # 产品回归
  cd src-tauri && cargo test --bin forge
  cd .. && node e2e/run.js --no-window
  ```
- PR：`https://github.com/YueDJ/SparkiiTeachAnything/pull/11`（分支 `YueDJ/phase-b-architecture-redesign`，未合并）。

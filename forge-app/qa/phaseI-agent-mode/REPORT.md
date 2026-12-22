# Phase I 报告：四 Agent 机制产品化进真实 Tauri 应用（全 deepseek-flash）

日期：2026-02；分支 `YueDJ/phase-b-architecture-redesign`（PR #11，未合并）；基线 `5c5953a`（Phase H）。
模型策略：所有 Agent 角色只调用 **`deepseek-flash`**（`AGENT_MODEL` 强制；无 v4-pro、无规则引擎、无领域专用 checker）；每次角色调用独立 fresh context，无共享 transcript。语义正确性门禁 = 独立 Expert Reviewer；静态/版式检查只做薄契约、安全、首屏与渲染检查。
测试：`cargo test --bin forge` → **138 passed / 0 failed / 2 ignored**；`node e2e/run.js --no-window` → **307/307 passed**。真实 Flash 冒烟与 QA 迭代总消耗 **1,979,174 tokens**（含 9 次真实冒烟迭代；约 2M 上限内；59 领域矩阵 0 次）；最终持久化两域链路 362,921 tokens + 门禁探针 2,397 tokens。密钥扫描（29 个文本产物）**0 命中**，运行时 key 未打印/未入库。

## 1. 产品化内容（真实应用，不只是原型）

### 1.1 后端四 Agent 编排（`src-tauri/src/agent_flow.rs` + `commands.rs` + `llm.rs`）
- 新增 Tauri 命令：`agent_state / agent_start / agent_plan_feedback / agent_plan_view / agent_plan_confirm / agent_generate_step / agent_review_step / agent_repair_step / agent_revise_page / agent_grade / agent_hint / agent_request_review`，沿用取消令牌、trace、usage、设置与本地数据目录。
- 角色独立上下文：**Conductor**（调研+计划、增量协商 diff、下一步选择+adaptation 简报、页内反馈意图/修订指导、判后复盘）、**Generator**（page.html+manifest+notes，及校验/版式/Reviewer 结构化 issues 驱动修订）、**Reviewer**（只给步骤目标+单元验收+manifest+真实渲染 DOM 审计/probe+page HTML；看不到 Generator notes/推理；结构化 `{pass,issues[]}`；critical/major 即 fail）、**Grader**（只给步骤/页面上下文+manifest answer_key/tasks/rubric+学习者原始 payload；结构化 verdict/feedback/error_attribution/next_step）。
- 每次调用强制 `deepseek-flash`；按角色设置 `max_tokens`（Conductor/Grader 2048、Reviewer 4096、Generator 8192），沿用现有 OpenAI 兼容客户端重试/取消/超时；trace 记录 `stage=agent:<Role>:<stage>`、`prompt_version`、`model=deepseek-flash`、tokens、duration_ms、result/error；`metrics.jsonl` 与 `session.role_usage` 同步记录。
- 硬限制：阶段 token 180k / wall 240s；Reviewer 最多 3 轮（初始+2 次 Generator 修订）；校验修复最多 2；版式修复每个候选最多 2（**与 Reviewer 修订预算分离**）；局部修订每步最多 2；计划最多 8 单元；取消令牌在方向切换/关窗/取消按钮时中止在途调用，取消不静默降级。
- 研究/来源：当前产品运行时未引入联网抓取，Conductor 基于模型知识输出计划并在 `research` 标注 `network_used=false / fallback_to_model_knowledge=true`，`sources` 提供可引用公开资料链接；诚实标注在计划 UI 与方案中。
- 安全/薄契约校验：manifest schema/step_id/单题或 `tasks` 多题 verifier 与 answer_key 一致性、自包含（禁外链/网络/存储/Tauri/父 DOM）、必需 ID（`#page-feedback`、统一反馈输入/发送、`feedback_rendered`）、设计 token 使用、体积限制；无任何领域规则检查器。
- 多题协议：`manifest.tasks[]` + `{type:"multi", value:{answers:[{id,type,value},...]}}`；Grader 逐子题核对，原始结构化 payload 原样存储/透传；单题仍兼容原 `verifier`/`answer_key` 协议。
- Phase H 遗留修复：`step_id` 由编排器统一生成 `v<plan_version>-<unit_id>-s<seq>`（跨单元必变，manifest 强制覆写）；首屏主练习/提交控件硬检查（`first_screen.ok`）+ 失败自动修复；多题完整提交；Grader 返回中文 `error_attribution_zh`（页面/宿主反馈显示“归因：选错位置/选项错误/数值错误…”）；页内反馈输入/快捷 chips 与页内反馈区契约化；本地修订保持同 unit/step_id 并重新过 Reviewer；Reviewer JSON 解析失败一次精简 JSON 重试。
- 安全降级：校验/审校/修订/解析/超时失败达到上限时返回**带标注的可读安全教学卡**（自包含、含 token/页内反馈/统一反馈区、宽松 rubric 基础练习），不展示未审校/语义错误页面；宿主在 iframe 同一区域还有可读降级卡 + 基础输入 + 重试/旧版流程按钮。

### 1.2 前端壳 + 沙箱 iframe + 计划协商 + 进度 + 记录（`frontend/agent.js`, `frontend/agent_assets.js`, `frontend/board.html`）
- 新在线方向默认进入 Agent 模式：`create_direction`（online+key）后 `agent_start`；启动/切方向先 `agent_state` 恢复持久化计划/步骤/候选，旧方向/无 session 走原 legacy `get_round`；离线/无密钥完全走原离线 legacy（E2E 验证无 `agent_start` 调用、离线徽标）。
- 计划协商 UI：Research/来源、阶段→单元（目标/前置/验收/教学法/时长）、版本 chips 可回看历史版本、自然语言输入 + 快捷 chips（太基础/太深入/跳过/重点学X/换顺序）、Conductor 增量回复、diff 高亮（保留/修改/删除/新增）、确认按钮置于计划顶部（长计划也无需滚到底），确认后映射到现有地图/进度并开始第 1 步。
- 进度 UI：5 阶段时间线（调研/计划/生成/审校/呈现）+ 骨架 + 实时阶段历史 + 修订/版式修复/超时重试状态 + 取消按钮；取消用 flow generation guard 防止迟到响应覆盖；错误态有重试/旧版流程/看记录，不白屏。
- 步骤壳：设计 tokens、外层 ≥24px 边距、compact/standard/fullscreen、紧凑头部；iframe `sandbox="allow-scripts"`（**无 allow-same-origin**）+ `referrerpolicy=no-referrer` + srcdoc CSP（`default-src 'none'; connect-src 'none'`）+ 注入 tokens/bridge/probe/防 Tauri guard；页面内统一反馈区（`#page-feedback` + `#learner-feedback-input/#learner-feedback-send` + chips）负责提交与反馈渲染，宿主不设侧边输入/输出栏；页面不 ack 时在**同一 artboard iframe 区域**显示兜底反馈卡（900ms）。
- 宿主渲染后检查：候选页面在隐藏沙箱 iframe（与可见 frame 同尺寸）真实渲染并采集 DOM 审计（可见文本、控件、元素边界/滚动/溢出/字号、SVG 摘要、内容摘录、首屏几何、JS 错误），回传后端供 Reviewer 与 Generator 修复使用；显示后若出现硬版式问题自动修复（受界），失败降级可读卡。已通过 1280×800 与 900×700 模型布局检查（mock 页面 784×448 frame 下主练习/提交均首屏可见）。
- 持久化/兼容：`logs/agent/<方向>/` 存计划版本+meta、session、candidate、pending（schema `agent-pending-1`，含 page HTML+manifest+渲染上下文+状态）、attempts.jsonl、metrics.jsonl；导出/导入包含 `logs/agent/**`（不含密钥；旧包导入清空旧 agent 目录）；旧 pending/md/export 兼容；每轮判分写入可读 md（新增可选 `- 单元：`/`- 步骤：` 行，旧解析器兼容），地图/进度/错因本/报告沿用现有 md 数据；重启恢复 pending 页与上次页内反馈；步骤推进/step_id 变更正确。
- 现有功能适配：提示来自 manifest 渐进显示并标注来源（安全降级/通用提示明确标注未调用模型）；判后复盘用新 Conductor 调用（离线/降级标注）；错因本/报告/导出/导入/设置继续工作；legacy 变式/巩固/脚手架策略保留在旧流程，Agent 模式用计划协商+Conductor 自适应替代并已在契约文档说明。
- WebView2 安全实测：`parent.document`/storage/cookie 被 opaque origin 阻止；CSP 阻止 `fetch`；注入 guard 将 `__TAURI__`/`__TAURI_IIFE__`/`ipc` 置 undefined。WebView2 仍会给子 frame 注入不可配置的 `__TAURI_INTERNALS__` 全局对象，但从 opaque-origin 沙箱调用 `invoke('get_state')` 被拒绝（`Origin header is not a valid URL` / 超时未成功），未获得任何 Tauri 能力；作为平台限制如实披露。

## 2. 自动化测试证据

- Rust：`cargo test --bin forge` → **138 passed / 0 failed / 2 ignored**。新增 14 项 `agent_flow` 单测覆盖：角色上下文隔离（Reviewer 不见 Generator notes；Generator 修订只见结构化 issues）、Reviewer gate（pass=true 但含 critical 仍拒绝）、有界审校循环→安全降级、安全降级快速通道不调用 Reviewer、取消/超时/token 上限、薄契约/安全/多题一致性校验、计划 diff/协商解析、渲染检查 hard/warnings/首屏、校验修复上限→安全降级、多题 payload 原样透传+步骤/单元 md 记录+中文归因/错因本、局部修订同 step_id/有界/有 trace、next-step 选择与 step_id 唯一性、agent 产物导出导入往返+无密钥+旧包兼容、trace 字段。
- 前端 E2E：`node e2e/run.js --no-window` → **307/307 passed**（原 266 全保留 + 41 项 Agent 模式）。覆盖：入口→计划 v1→快捷 chip+自然语言反馈→增量 diff/版本回看→确认→进度态→题1页（iframe sandbox/CSP/无 Tauri/无存储/父 DOM 隔离、1280×800 与 900×700 首屏、字号/溢出）→多题错误提交→页内中文归因反馈→正确提交→统一页内反馈→Conductor/Generator 局部修订→Reviewer 重审→同 step_id 新页→step2 适配（step_id/单元变化+adaptation）→wrong/correct→复盘→重启恢复 pending 页+上次反馈→日志/记录/错因本→Reviewer 打回进度态与重审→宿主版式硬问题触发修复→页面不 ack 时同区域兜底反馈卡→离线回退 legacy（无 agent_start）→取消不被迟到响应覆盖→计划失败优雅错误+旧版回退；无 JS 错误。
- 单测/E2E 截图：`qa/phaseI-agent-mode/e2e/`（mock 布局/反馈/修订/恢复/900×700）。

## 3. 真实 Flash 冒烟（真实 Tauri/WebView2 + 真实 Rust IPC + 真实 DeepSeek API）

脚本：`e2e/agent-mode-real/run-real-smoke.js`（隔离 `FORGE_DATA_DIR`；运行时从 `%APPDATA%\com.forge.desktop\forge\settings.json` 读取 key 仅写入隔离临时目录，结束删除；产物脱敏并扫描；未打印/未提交 key）。证据根：`qa/phaseI-agent-mode/real/`（`run-summary.json`, `key-scan.json`, 每域 `flow.json` / `metrics.json` / `artifacts/` / `screenshots/`, `reviewer-gate-probe/`）。

### 3.1 两域结果（最终链路，全部 `deepseek-flash`）

| 域 | 方向/目标 | 计划 v1→v2 | Step1（Reviewer 通过后展示） | Step1 错/对 | 页内反馈→局部修订 | Step2 适配 | 重启恢复 / 900×700检查 |
|---|---|---|---|---|---|---|---|
| 围棋 | 围棋（clarify 建议名“围棋”）| v1 3 单元 → v2 3 单元：保留 u3，修改 u1/u2（跳过基础，直接气/提子/吃子/逃气）| `v2-u1-s1`「气与提子：数气并提掉只剩一口气的棋块」，**非降级**，2 子题 multi，13.2KB，校验通过，首屏 frame 728×558 通过 | wrong `retry/数值错误`，correct `pass`，均页内渲染 | 同 `step_id`/unit，页面变更；Conductor 1 次 + Generator 1 次 + Reviewer 2 次（打回修订后再审通过）| `v2-u2-s2`「吃子与逃气」，**安全降级教学卡**（Reviewer 打回后 Generator 修订输出未通过静态薄契约，安全降级），adaptation 含 4 条学习者信号 | 同 step_id 恢复、上次页内反馈重渲染、提交计数保留；实际 WebView 窗口 1000×820，首屏通过（900×700 于 Chromium E2E 验证）|
| 电子电路 | 电子电路 | v1 3 单元 → v2 5 单元：修改 u1-u3，新增 u4/u5（直接读图+会算串并联）| `v2-u1-s1`「看懂电路图符号与连接：标出串联支路与并联支路」，**非降级**，2 子题 multi，校验通过，首屏通过 | wrong `retry/选项错误`，correct `pass`，均页内渲染 | 同 `step_id`/unit，页面变更；Conductor 1 + Generator 1 + Reviewer 3（含版式修复后重审）| `v2-u2-s2`「串并联等效电阻计算」，**非降级**，2 子题，adaptation 4 条信号；wrong `retry/选项错误`，correct `pass` | 同 step_id 恢复+上次反馈页内重渲染 |

- 两域全链路端到端均成功（各 9 个阶段），所有真实验证检查通过：计划展示、自然语言反馈 diff、确认、进度态截图、iframe 安全（sandbox=allow-scripts；parent/storage/cookie/CSP fetch 阻断；`__TAURI__`/`__TAURI_IIFE__` 已隐藏；`__TAURI_INTERNALS__.invoke` 未成功）、首屏主练习/提交可见、错/对提交均经真实 Grader 在页内渲染中文归因与下一步、局部修订保持 step_id 且重过 Reviewer、step2 step_id/单元变化与 adaptation、重启恢复 pending 页。
- 围棋 step2 为**安全降级**（非缺陷隐藏：Reviewer 先打回生成页；Generator 修订输出缺少 `sparky.ready/submit/onHostMessage` 被静态薄契约拦截，按上限降级为可读教学卡；仍保留 adaptation 信号并通过宽松 rubric 错/对判分）；电路两页均为真实生成非降级页。见 3.4 局限。

### 3.2 真实链路 tokens / 延迟（按角色与阶段，`metrics.json`）

| 域 | 角色 | calls | tokens | 平均 wall/call |
|---|---|---:|---:|---:|
| 围棋 | Conductor | 5 | 10,480 | 4.80s |
| 围棋 | Generator | 5 | 61,628 | 23.19s |
| 围棋 | Reviewer | 4 | 48,692 | 4.46s |
| 围棋 | Grader | 4 | 14,343 | 1.57s |
| 围棋 | **小计** | **18** | **135,143** | wall 197s |
| 电子电路 | Conductor | 5 | 11,454 | 5.15s |
| 电子电路 | Generator | 9 | 99,819 | 17.68s |
| 电子电路 | Reviewer | 9 | 101,783 | 4.40s |
| 电子电路 | Grader | 4 | 14,722 | 1.75s |
| 电子电路 | **小计** | **27** | **227,778** | wall 264s |

按阶段（节选 `metrics.json.by_role_stage`）：
- 围棋：Conductor research_plan 2,596/9.3s；negotiate 1,616/4.2s；next_step 5,130/3.3s（2 次）；Generator generate_step 18,883/22.2s（2 次）；local_revision 12,783/27.8s；review_rejected 29,962/21.9s（2 次）；Reviewer step1_review1 23,572/3.4s（2 次）、step1_review2 11,539/3.1s、step2_review1 13,581/8.0s；Grader 14,343/1.6s（4 次）。
- 电路：Conductor research_plan 2,549/8.1s；negotiate 1,973/9.1s；next_step 5,745/3.0s（2 次）；Generator generate_step 16,999/13.2s（2 次）；layout_repair 70,701/17.4s（6 次，宿主首屏/版式硬检查触发）；local_revision 12,119/28.6s；Reviewer step1_review1 67,581/4.5s（6 次，含版式/局部修订重审）、step2_review1 34,202/4.3s（3 次）；Grader 14,722/1.8s（4 次）。所有 model 字段均为 `deepseek-flash`（`all_flash_only=true`）。

### 3.3 Reviewer 门禁与修复证据
- 真实产品运行时**受控已知坏页探针**（串联 10Ω+15Ω 题，manifest answer_key/verifier 故意写 40）：`reviewer-gate-probe/gate-probe.json` → Reviewer 真实调用 1 次（2,397 tokens，3.8s）判 fail，理由指出“正确总电阻应为25Ω 但答案键 40 与题意矛盾”，后端按上限降级为安全教学卡（`gate_blocked=true`）。
- 真实主流程中 Reviewer 也实际拦截：围棋局部修订页被打回 1 次（Generator 修订后 review2 通过）；围棋 step2 被打回后修订输出未过静态校验→安全降级；电路多次宿主版式/首屏硬检查触发 Generator 版式修复（每次候选上限 2 轮）后重过 Reviewer，最终页面均为非降级真实页。说明 Reviewer 是概率性专家门禁，非确定性证明。

### 3.4 截图索引（每域 `screenshots/`）
- 进度：`01-plan--progress-*.png`, `02-negotiation--progress-*.png`, `03-step1--progress-*.png`, `06-revision--progress-*.png`, `07-step2--progress-*.png`
- 计划/协商：`01-plan-v1.png`, `02-plan-diff.png`
- 步骤页与页内批改：`03-step1-initial.png`, `03c-step1-900x700.png`, `04-step1-wrong-feedback.png`, `05-step1-correct-feedback.png`, `06-step1-revised.png`, `07-step2-initial.png`, `08-step2-wrong-feedback.png`, `09-step2-correct-feedback.png`, `10-resumed-step2.png`
- 关键截图路径示例：`qa/phaseI-agent-mode/real/go/screenshots/03-step1-initial.png`、`.../go/screenshots/04-step1-wrong-feedback.png`、`.../go/screenshots/06-step1-revised.png`、`.../circuits/screenshots/03-step1-initial.png`、`.../circuits/screenshots/05-step1-correct-feedback.png`、`.../circuits/screenshots/07-step2-initial.png`、`.../circuits/screenshots/10-resumed-step2.png`。
- 真实窗口：WebView2 实际 inner 尺寸 1000×820（`resize_board` 到 900×700 在该机被窗口/屏幕几何限制未缩到 900；900×700 首屏/边距由 Chromium E2E 验证）；页面 iframe 视口 728×558。步骤页均可见主练习与提交按钮无需滚动。

### 3.5 预算与密钥
- 最终持久化两域链路：**362,921** tokens（围棋 135,143 + 电路 227,778）+ 门禁探针 2,397 = **365,318** tokens。
- 全部 QA 真实冒烟迭代（9 次，含提示词/布局/取消保护迭代及失败重跑）：**1,979,174** tokens（agent 1,957,536 + gate 21,638），约 2M 上限内；59 领域矩阵未跑。
- 密钥：`qa/phaseI-agent-mode/real/key-scan.json` 扫描 29 个 real 产物、`qa/phaseI-agent-mode/key-scan.json` 扩展到 QA/docs/harness 32 个文本文件，均 **0 命中**（运行时 key 与 sk- 模式均无）；临时隔离目录结束删除。

## 4. 局限与后续决定（如实披露）
1. **Reviewer 是概率性专家**：真实冒烟显示它能拦截答案键矛盾/歧义/多题不一致等，也会因“单页练习题量未覆盖单元验收标准”等边界产生打回；产品已把单元验收标准约束为单页可完成并明确 Reviewer 对齐分寸，但不能当确定性正确性证明，仍建议保留安全降级/人工抽检。
2. **围棋 step2 最终为安全降级卡**（Reviewer 打回后 Generator 修订未过静态契约）；adaptation 与错/对判分仍工作；未隐藏。后续可增加一次带静态契约反馈的定向修订或提高 Generator 输出上限（当前 8192 tokens）。
3. **真实 WebView2 全局对象限制**：Tauri 注入的 `__TAURI_INTERNALS__` 不可配置，无法删除；我们 shadow 了 `__TAURI__`/`__TAURI_IIFE__`/`ipc`，且实测 opaque-origin 下 invoke 被拒绝/不返回；但根上消除需 Tauri 支持不向 sandbox 子 frame 注入或改为独立安全 webview。当前已验证“无法获得 Tauri 能力”。
4. **成本与延迟**：两域最终链路 ~135k–228k tokens、197–264s wall；主要成本在 Generator（修订/版式修复）与 Reviewer。电路页版式修复较多（6 次）提示生成页首屏紧凑性仍需提示词/模板优化；已把预算上限、版式修复上限与 Reviewer 修订分开、并在 `metrics`/`trace` 全量记录便于后续压缩。
5. **未做预生成下一步**：当前在用户点“下一步”后展示进度屏完成 Conductor+Generator+Reviewer（需求允许“否则进度屏覆盖”）；后台预生成+取消/落盘一致性留待后续。
6. **能力适配边界**：legacy 的变式/巩固队列/脚手架策略仍只在旧流程；Agent 模式使用计划协商与 Conductor adaptation；错因本/报告/导出导入继续走 md/zip 并已有单测/E2E 覆盖；Agent 模式下的变式/巩固没有单独 UI，已在契约文档说明。
7. **前端 E2E 使用 mock 后端**验证 UI 行为（包括 900×700 与取消/错误态）；真实后端由 Rust 单测 + 真实冒烟覆盖；未做真实 Win32 托盘/菜单交互回归（本次无改动）。

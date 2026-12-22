# Sparky Learn Anything v3 · 实施清单（Implementation Checklist）

> 配套规范：`docs/design/DESIGN.md`、`docs/design/tokens.css`；设计稿与截图见 `qa/uiux-v3/`。
> 原则：**不改变 Agent 协议与后端能力**，只重构呈现层与窗口/菜单行为；所有改动按 P0 → P1 → P2 合入，避免与并行 bugfix worker 冲突（先 rebase 到最新 main，按文件小步提交）。
> 当前代码基线：`main @ 52d1e03`（`forge-app/frontend/*`、`forge-app/src-tauri/src/*`）。

---

## P0 — Beta 前必须完成（直接对应 owner 抱怨）

### P0-1 移除「点击桌面/失焦就收起」并修复重开旧 UI
**文件与位置**
- `forge-app/frontend/board.html`
  - 删除 `document.addEventListener('click', ... hide_board)`（约 2172–2176 行，点击画板外即收起）。
  - 删除 `window.addEventListener('blur', ... hide_board)`（约 2178–2183 行，切到桌面就消失）。
  - `Escape`（约 2167 行）改为分层：先关当前菜单/提示/复盘抽屉/弹层；都没有时才 `hide_board`。输入法组合中（`ev.isComposing`）不处理。
  - `window.addEventListener('focus', ...)` 改为先拉取**最新状态**（`agent_state` / view）再渲染，禁止在 `paint()` 里先画旧 `board.html` 双栏再切 Agent 视图。
- `forge-app/src-tauri/src/main.rs` / `commands.rs`
  - 检查 `on_window_event`、`show_board`：不因失焦隐藏；`show_board` 只负责 show/focus 与恢复尺寸，不重置视图。
  - `commands::quit` 已存在（`commands.rs:3803`），但需确认会触发 `cancel_inflight()`、保存状态并退出所有窗口/进程；在三个菜单入口接入。
- 验收：点击桌面/切换应用，课堂窗口保持可见；按 Esc 仅收起；重开永远回到上次的页面/计划/进度，无旧双栏闪现。

### P0-2 三个菜单统一并加入「退出 Sparky」
**文件与位置**
- `forge-app/frontend/pet-menu.html`：菜单数据改为与 `panel.html` 共用的条目模型（建议抽到 `common.js` 的 `F.menuItems(state)` 或新 `menu-model.js`）：
  - 收起课堂 / 打开课堂（Esc）、继续上次（两行）、新建方向…、分隔、学习记录、错因本（待巩固数）、学习报告、设置…、分隔、**退出 Sparky**（danger + 电源图标；`F.invoke('quit')`）。
  - 删除含义模糊的「关闭」「上一笔」。
- `forge-app/frontend/panel.html`（窗口 ⋯ 菜单 + 托盘左键当前共用）：
  - 窗口菜单：专注模式 / 标准窗口（✓）/ 全屏课堂 F11 / 始终置顶（✓）/ 最小化到托盘 / 设置… / **退出 Sparky**。
  - 托盘右键：当前 `main.rs` 调 `show_sys_menu`；改为同一套托盘菜单（首项「打开课堂」+ 上述条目 + 「退出 Sparky」+ 脚注）。
  - 面板高度由 `resize_menu('sysMenu', 272, 340)` 等动态适配新条目，避免截断；`place_menu` 保持 `by_pet=true` 时在桌宠上方 8px 右对齐，托盘时限制在任务栏上方。
- `forge-app/src-tauri/src/main.rs`：`TrayIconEvent::Right` 仍打开新托盘菜单；左键单击切换/打开课堂；双击打开课堂。`TrayIconBuilder` 如使用原生菜单则同步加 Quit 项并 `on_menu_event` 调 `commands::quit`。
- 验收：桌宠右键、托盘右键/图标、窗口 ⋯ 三处都能退出；退出后任务管理器无残留 Sparky 进程；「最小化到托盘」只隐藏窗口、桌宠和托盘仍在。

### P0-3 重做进度页（去除粗大闪烁块与骨架）
**文件与位置**
- `forge-app/frontend/agent.js`
  - `renderProgress()`（约 284 行起）：删除 `.ag-timeline`（5 列等宽块）与 `.ag-skel / .ag-sk-box`（约 300–305 行）；改为 DESIGN.md §6.1 的 `sp-progress` 结构：
    ```html
    <div class="sp-progress" role="status" aria-live="polite">
      <div class="sp-stage done">…</div>
      <div class="sp-stage active"><span class="sp-spinner"></span>…<span class="sp-line"><i></i></span></div>
      <div class="sp-stage">…</div>
    </div>
    ```
  - 顶部 H1/副标题/取消按钮保留，文案按 DESIGN.md 更新；当前阶段行只加 6% 冷青底 + 2px 细线，无大块闪烁。
  - 移除样式表中旧的 `ag-timeline` 网格与 `.ag-skel` 相关 CSS（约 71–90 行及附近），新增 `.sp-*` 进度样式（可从 mockups/base.css 抽）。
  - 所有「生成/审校/下一步」等待视图统一走同一组件（`renderProgress` / `renderStep` 内 loading 状态）；删除「等待旧版轮廓」类视觉。
- 文案：搜索并替换 `agent.js` 中 `未联网抓取`（约 375 行）与任何 `没有抓取到网上的信息` → `已基于模型知识生成计划` / `已基于模型知识生成计划（未联网核对，建议按教材校对）`；实际以计划状态字段决定是否展示来源列表。
- 验收：进度屏截图（1280×800、900×700）与 mockup 03/05 风格一致；无粗块闪烁；全部阶段可见；取消可点。

### P0-4 计划页：自然语言协商 + 内联 Diff（按设计稿）
**文件与位置**
- `forge-app/frontend/agent.js` `renderPlan()` / `renderPlanDiff()`（约 322–390 行）
  - 结构改为：`plan-head`（标题 + 元信息 chips + 版本 seg）/ `plan-grid`（主列表 + 288px 资料侧栏，≤1000 隐藏侧栏并在头部保留来源 chip）/ `plan-dock`（输入 + 发送 + 确认；下行快捷 chips）。
  - 复用现有 `data-agent-act="plan-chip" | "send-plan-feedback" | "confirm-plan" | "plan-version"` 行为，不换后端字段。
  - Diff 状态类：`.unit.kept/.mod/.added/.removed` + `.utag` 标签（保留/已调整/新增/已移除）+ 修改原因行；使用 `--sp-diff-*` token；删除旧 `.ag-chip kept/mod/removed/added` 视觉（或保留映射到新样式）。
  - 移除把反馈框放在页面底部的旧布局；把反馈框/确认按钮固定在底部 dock，保证不用滚到底即可反馈。
  - 版本切换时旧版只读预览 + 顶部提示条 + 返回当前版本；确认按钮仅当前版可用。
  - 修订中点：主列表 opacity .55 + 顶部 2px 细线 + 禁用确认；失败保留旧计划并就地提示。
- 验收：mockup 04 的保留/修改/新增/移除四态在真实数据下均渲染正确；900×700 下无需横向滚动且确认/输入首屏可见。

### P0-5 课堂外壳 + 沙盒页 + 页内反馈卡
**文件与位置**
- `forge-app/frontend/board.html`
  - 在线 Agent 流程只渲染一个新的壳：`sp-shell` = `sp-topbar`（54px，品牌 + 面包屑 + 步骤 ticks + 记录/设置/更多）+ `sp-toolbar`（40px：返回计划 / 尺寸 seg / 提示 / 重置 / 换种讲法）+ `sp-artboard`（包裹 iframe 的暖纸画板，圆角 18，页面四周 ≥24px）。
  - `board.html` 的旧双栏 `.b-cols / .b-col / .look / .task` 只在旧离线路径（如保留）使用；在线 Agent 流程**不得**渲染；`ag-grid2` 两栏布局从在线计划页移除。
  - 页面加载：iframe 继续用 `sandbox="allow-scripts"` + CSP + 注入 `tokens.css`/`bridge.js`/`probe.js`；页面默认 `data-sp-surface="paper"`；`board.html` 壳层不重复页面标题与任务（只在顶栏放面包屑）。
  - 工具条：提示 → 画板右上角轻量 popover（复用 `ag-hint-panel` 数据但改位置/样式，不遮棋盘与提交）；重置；换种讲法打开 P0-6；尺寸 seg 调 `resize_board` 与 iframe 容器尺寸（不重载页面）。
  - 记录/复盘：右侧 320px 侧滑抽屉，Esc 优先关闭；在线流程不显示旧侧栏输入框。
- `forge-app/frontend/agent.js` `renderStep()`（约 453–560 行）
  - 删除/停用顶部重复的 `ag-title / ag-lead`（页面内已有标题与任务）；保留顶栏面包屑与步骤信息。
  - 删除旧独立反馈条「页脚 verdict + 提示/复盘」作为唯一反馈来源；反馈卡改由页内渲染（见下）：
    - **推荐实现**：在注入的 `bridge.js` 中新增 `renderFeedback(payload)` + `#sparky-feedback` 挂载约定；页面 `window.sparky` 收到 `feedback` 消息后渲染统一卡片（使用纸面 token，放在任务下方/主内容流，样式照 mockups/base.css `.pg-feedback`）。
    - 宿主仍在 `ag-grade` 后把 `{verdict, correct, attribution, message, attempt, next, actions}` 通过 postMessage 发给页面；壳层不再另画侧边输入或重复卡片。
    - 若时间不足改 bridge：生成 prompt 强制每页包含 `<div id="sparky-feedback" aria-live="polite"></div>` 并由页面自带样式；同时 `probe.js` 检查该挂载点存在且位于首屏；至少保证与 mockup 07/08 结构一致。
  - 答错后保持可编辑（现有 probe/contract 已要求）；同一张卡原地更新，不叠加。
  - 「下一步」按钮：通过后壳层按钮可用 + 页内主按钮发 `next_step` 消息/事件；统一走 `generateStepFlow`。
- 提示/复盘归属：提示在壳层 popover；复盘在壳层侧滑；判分卡在页内；不得新增第三套反馈位置。
- 验收：1280×800 与 900×700 下棋盘/题目/提交/反馈卡均在首屏；壳层边距 ≥24；iframe 无横向溢出；答错可改可再提交；答对出现下一步。

### P0-6 本地修订（换种讲法 / 没听懂）
**文件与位置**
- `forge-app/frontend/agent.js`
  - 新增/改写 `renderReviseSheet()`：在页面容器（iframe 所在画板）内叠一层底部居中纸面抽屉（不是新窗口/新页面），包含 chips「没听懂 / 换个例子 / 太简单 / 换个图 / 讲慢一点」+ 输入 +「重新讲这一页」+「先不用」+ 说明「只重讲这一页，学习计划不变」。
  - 触发：工具条「换种讲法」、页内帮助 chips（由 bridge 消息 `request_revision` 或宿主注入按钮）、答错卡「换种讲法」。
  - 发送：复用现有 `agent_revise_page` 后端调用与 `ag-frame` 更新流程；加载时抽屉内显示细线进度「正在换一种讲法…」；成功关闭抽屉 + 3 秒轻提示「已换用新例子重新讲这一页 · 本步要点不变」；失败保留原页面与原输入。
  - 不修改计划版本、不影响其他步骤、不重置 attempts（或仅标记修订记录）。
- 验收：修订只更新当前 iframe 页面；计划页与记录不变；900×700 下抽屉完整可见且不遮住输入框。

### P0-7 首次启动 / Key 设置
**文件与位置**
- `forge-app/frontend/board.html` 或新视图（建议 `renderOnboarding` 在 `board.html` / `agent.js` 内，进入应用时若 `get_state()` 显示未配置 Key 则渲染）
  - 布局照 mockup 01（960×620；900 下 852×588 两栏 38/62）：左品牌/三步，右表单。
  - 复用现有 `providers` 保存/测试接口；输入框 44px、眼睛切换、外链 `https://platform.deepseek.com/api_keys`、测试状态就地显示。
  - 明确「全部环节统一使用 deepseek-flash」；主按钮「连接并开始」；次入口「先离线体验简化练习」；隐私文案「Key 只保存在这台电脑上，不会上传到 Sparky 服务器」。
- `forge-app/frontend/panel.html` / `agent.js` 设置页：替换/升级为 mockup 12 的分区结构（见 P0-9）。
- 验收：未配置 Key 不再直接掉进旧界面或聊天框；测试成功后可进入入口页（02）。

### P0-8 离线简化模式（明确标注，单列）
**文件与位置**
- `forge-app/frontend/agent.js`
  - 删除在线流程所有「用旧版流程继续 / 使用旧版流程」按钮（约 614、1229 行 `data-agent-act="legacy-flow"`）以及 `renderError(..., { legacy: true })` 分支（约 802、880、909 行）。
  - 网络失败/无 Key 时进入离线视图（mockup 15）：顶栏琥珀 chip「离线简化模式 · 非 Agent」+ 提示条 + 单列练习卡（题目 + 棋盘缩略图 + 单选 + 提交/解析）；不渲染旧 `.b-cols` 双栏。
  - 离线提交只判对错/解析，不写错因本、不调 Grader、不生成新课堂；「重新连接」成功后恢复当前计划/课堂。
  - 离线题库空时给空状态（不是报错堆栈）。
- 验收：断网打开课堂不会出现旧双栏；页面明确标注「离线简化模式 · 非 Agent」；可一键重连。

### P0-9 设置、档案（错因本 / 报告）
- `forge-app/frontend/panel.html` / `agent.js` 的 providers / logs 视图：
  - 设置采用左侧 196px 导航 + 右侧滚动区 + 固定底栏（mockup 12）；保存现有 providers 字段与测试接口；新增「窗口与桌宠」开关（点击桌面不收起默认开、置顶、桌宠吸附、减少动效）与「连接与离线」开关；这些开关写入 `state`（如后端暂无字段，先写本地前端配置并持久化，不阻塞 P0 其余项）。
  - 档案页统一 tabs：学习记录 / 错因本（active）/ 学习报告（mockup 10、11）；错因卡用小棋盘缩略图（可用现有 round 数据画 mini SVG 或复用页面截图）；「再练一次」接现有生成同类题/重新生成流程；报告用 SVG 柱状图（不引外部库）。
  - 空状态按 mockup 16：不显示 `暂无数据`，给下一步行动。
- 验收：tabs 可切换；900×700 不错位；设置滚动区底部渐隐、不出现被切一半的控件。

### P0-10 Token 落地与设计系统收口
- `forge-app/frontend/common.js`：将 `docs/design/tokens.css` 接入为单一样式来源（可复制/构建到 `common.js` 的 `css` 数组，或单独 `<link rel="stylesheet" href="tokens.css">` 供各 HTML 引用——注意 Tauri 前端资源路径）。保留旧变量别名（`--surface/--line/--accent...`）指向新 `--sp-*`，避免一次性改爆。
- 页面 iframe 注入：`tokens.css`（含 `--sp-paper*`、`--sp-pass-ink` 等纸面语义）替换/扩展 `e2e/agent-page-proto/shell/tokens.css`；`bridge.js` 注入 `data-sp-surface="paper"` 与基础 reset；`probe.js` 同步检查纸面对比度与 24px 页边距。
- 壳层组件类统一前缀 `sp-`（`sp-topbar`, `sp-toolbar`, `sp-artboard`, `sp-chip`, `sp-btn`, `sp-progress`, `sp-feedback`），先加新类再删旧类，降低回归风险。
- 验收：视觉走查对照 `qa/uiux-v3/screenshots/`；重点检查 900×700 无横向滚动、无文字被裁。

---

## P1 — 体验打磨（紧随 P0）

1. **焦点与键盘**：所有新控件 `:focus-visible` 用 `--sp-focus-ring`；菜单 `role=menu` ↑↓/Enter/Esc；输入 Enter 发送、Shift+Enter 换行；Esc 分层（菜单/抽屉/弹层/收起）。
2. **动效与 reduced-motion**：接入 `--sp-dur-*`/`--sp-ease-*`；窗口/菜单 320ms emerge；页内反馈卡 280ms 上移；`prefers-reduced-motion` 时全部即时；去掉旧的大面积 pulse/shimmer。
3. **桌宠细节**：hover 环 + 提示气泡；thinking/offline 状态（接 agent 事件与在线状态）；拖拽吸附边距 16px 并持久化；任务栏存在时底边 56px；右键菜单在桌宠上方 8px 右对齐。
4. **窗口行为**：尺寸模式 seg 与窗口菜单同步；`resize_board` 按 compact 720 / standard 1120 / fullscreen 视口计算；记住位置与尺寸；多显示器 clamp；置顶开关即时生效。
5. **验收错误恢复**：超时（90s）→ 继续等待/先回计划；取消 → 计划保留；断网 → 保留上次保存；重试按钮不重复扣费/不重复写入（注意幂等）。
6. **状态恢复**：`agent_state` 返回 `kind` 后直接渲染对应视图；若上次停在生成中，恢复为可取消的进度或超时卡；绝不先 `paint()` 旧 board 双栏。
7. **文案全量巡检**：按 DESIGN.md §7 替换「未联网抓取 / 失败堆栈 / 错误码 / 关闭 / 上一笔」；确认无 emoji 当图标。
8. **课堂页工程约束**：生成 prompt 增加「必须保留 `#sparky-feedback` 容器并在任务下方首屏内」「使用 `--sp-paper*` 纸面 token」「页边距 ≥24px」「不重复大标题」；`validate-page.js`/`probe.js` 同步加检查。
9. **记录与报告数据**：错因归因文案映射表（`wrong_point → 落点没有紧到白棋的气` 等）集中在前端；报告数字从真实 attempts 聚合，不用假数据。
10. **可访问性**：`aria-live` 进度、错误 `role=alert`、菜单/开关语义（`role=switch` + `aria-checked`）、按钮 aria-label、对比度抽检、最小命中 32/36px。

---

## P2 — 后续可选

- 浅色主题（`[data-sp-theme="light"]` 已在 tokens.css 定义，未纳入本次范围）。
- 学习报告导出格式增强（Markdown/PDF/分享图）。
- 离线题库扩展与「稍后重连」后台自动恢复。
- 自定义强调色/桌宠皮肤（保持冷青为默认）。
- 更细的课堂页键盘操作（棋盘方向键落子）。

---

## 旧 UI 删除清单（在线流程）

| 位置 | 删除/停用内容 |
|---|---|
| `frontend/board.html` | 点击画板外 `hide_board`（约 2172–2176）、`window blur → hide_board`（2178–2183）；在线 Agent 流程中的 `.b-cols / .b-col.left / .b-col.right` 双栏教学区；旧 outline/地图重复渲染 |
| `frontend/agent.js` | `ag-skel / ag-sk-box` 骨架块与旧 `.ag-timeline` 5 列块；`legacy-flow` 「用旧版流程继续 / 使用旧版流程」按钮（614、1229 行附近）与 `{ legacy: true }` 错误分支；`未联网抓取`（375 行）；在线计划的 `ag-grid2` 双栏；重复的 `ag-title/ag-lead`（壳层已有面包屑，页面内有标题）；旧页脚 verdict 作为唯一反馈 |
| `frontend/panel.html` | 旧的「关闭 / 上一笔」类模糊菜单项；在线流程里打开的旧教学侧栏；替换为统一菜单模型 + Quit + 分区设置 |
| `frontend/pet-menu.html` | 「关闭」菜单项 → 「收起课堂」+ 统一条目 + 退出 Sparky |
| `frontend/common.js` | 旧 `--surface/--glass` 等变量保留为别名（勿直接删，防其它页爆），新增 `--sp-*` 为源；去掉粗块/闪烁旧样式 |
| `src-tauri/src/main.rs / commands.rs` | 托盘右键改统一菜单；任何 focus-out 隐藏逻辑；确保 quit 清理所有窗口/任务/子进程 |

---

## 状态与转场规则（实现对照）

1. **单一状态源**：`get_state / agent_state → kind` 决定唯一主视图；渲染前清空旧 view；禁止两个 view 叠加显示。
2. **生成中**：`planning / generating / reviewing / repairing` 共用平静进度组件；阶段事件只推进当前行；取消/超时进入对应卡片；成功只替换主区域（不整页闪烁）。
3. **计划修订**：发送反馈 → 锁定确认与输入（loading）→ 成功：保留旧列表位置、仅 diff 变化项做 280ms 淡入、更新版本 seg 与统计；失败：恢复旧版 + 就地提示 + 输入保留。
4. **课堂提交**：submit → 宿主 grade（本地或 LLM）→ postMessage `feedback` 给页内卡片 → 记录 attempt → 通过时开放「下一步」；答错不锁页。
5. **本地修订**：打开抽屉 → 发送 → 抽屉内进度（页面只读）→ 成功替换当前 iframe 页面 + 轻提示；失败还原旧页 + 抽屉内错误 + 保留输入。
6. **菜单/Esc**：菜单打开时 Esc 只关菜单；抽屉打开时 Esc 只关抽屉；弹层打开时只关弹层；都没有才收起课堂。
7. **离线切换**：网络/Key 失败 → 顶栏状态变「离线简化模式 · 非 Agent」，显示离线提示条与单列练习；重连成功恢复原视图并保留进度。
8. **退出**：先 `cancel_inflight()`、保存状态、关闭所有窗口/托盘，再 `app.exit(0)`；不弹确认框（用户已明确点退出）。

---

## 文案替换表（代码搜索用）

| 旧字符串（搜索） | 新字符串 |
|---|---|
| `没有抓取到网上的信息` / `未联网抓取` / `未联网` | `已基于模型知识生成计划` / `已基于模型知识生成计划（未联网核对）` |
| `用旧版流程继续` / `使用旧版流程` | （删除按钮；离线走单列简化模式） |
| `关闭`（菜单） | `收起课堂` / `最小化到托盘` |
| `上一笔` | （删除） |
| `生成学习计划失败` / `生成学习步骤失败` / `页面审校/修订轮次已达上限` | `这一步准备得比预期久` / `这次没准备好，原计划还在`（具体按 16 状态卡） |
| `取消`（进度页） | `取消这一步` / `先停一下` |
| `正在准备…` / `加载中` | `正在搭建第 1 步 · 气与提子` 等具体阶段文案 |
| `暂无记录` / `暂无数据` | `还没有学习记录` + 行动按钮 |

---

## 风险与注意事项

- **R1 与并行 bugfix worker 冲突**：`board.html`、`agent.js`、`commands.rs` 是热点文件。先 rebase 最新 main，按 P0-1/2/3/4/5 分小提交；`common.js` token 别名先行，减少大范围样式冲突；改 Rust 菜单/退出前先与 bugfix 分支确认 `commands::quit` 清理行为。
- **R2 Tauri 多窗口失焦/置顶**：`board.html` 的 `blur` 与 click-outside 是 v2「点桌面就消失」的直接原因；删除后需确认主窗口不会因 `always_on_top` 抢占焦点；「最小化到托盘」不要销毁 webview（否则丢状态/旧 UI 重载），只 `hide()` 并在 show 时刷新状态。
- **R3 沙盒 iframe 无法注入 DOM**：页内反馈卡需要 `bridge.js` 约定 `renderFeedback`/`#sparky-feedback`，并同步更新 `agent-page-contract.md`、`validate-page.js`、`probe.js`；否则只能靠 prompt 约束生成页，稳定性差。过渡期可先由页面内固定挂载点 + 宿主 `feedback` postMessage 事件兜底。
- **R4 重开旧 UI / 双轨闪现**：根因可能是 `board.html` 启动先 `paint()` 旧双栏、或 `agent.js` 初始化先显示旧视图再切 Agent。修复顺序必须是「先读状态 → 再决定 view → 一次渲染」；`refreshState` 不要与本地 A 状态竞争。
- **R5 WebView2 性能**：窗口/菜单/页面避免过多 `backdrop-filter` 大面积叠加（课堂页画板本身不 blur）；进度动画只用 transform/opacity；`prefers-reduced-motion` 需真正停掉循环动画。
- **R6 排版回退**：纸面与深色语义色不同（`--sp-pass` vs `--sp-pass-ink` 等），生成页校验脚本需针对 `data-sp-surface="paper"` 检查对比度；不要只改壳层 tokens 导致页面文字对比度不达标。
- **R7 退出清理**：`quit` 若直接 `app.exit(0)` 需确认子进程（Pi/网络请求/临时文件）被取消或回收；托盘菜单/桌宠窗口需在退出前关闭，避免托盘图标残留。
- **R8 900×700 回归**：所有新栅格必须在 900×700 做截图/人工走查（计划侧栏收起、档案时间线收起、课堂棋盘 270px、设置左导航 156px、菜单/弹层宽度 clamp），不能只看 1280×800。

---

## 验收清单（P0 完成时逐项打勾）

- [ ] 点击桌面/切换应用课堂不消失；Esc 分层收起；重开恢复最新状态，无旧双栏闪现。
- [ ] 桌宠右键、托盘、窗口 ⋯ 三处菜单都有「退出 Sparky」且能彻底退出（任务管理器无残留）。
- [ ] 进度屏无粗块闪烁；阶段清单清晰；取消/超时/断网/空状态均按 mockup 16 文案与布局。
- [ ] 计划页四态 diff（保留/修改/新增/移除）+ 自然语言反馈 + 快捷 chips + 版本 + 确认可用；900×700 无溢出。
- [ ] 课堂壳 + 沙盒页：1280×800 / 900×700 首屏见棋盘/题目/提交；答错页内反馈卡可重试；答对页内反馈 + 下一步。
- [ ] 本地修订只改当前页，计划/其它步骤不变。
- [ ] 首次启动 Key 设置完整（测试连接/全 Flash 说明/离线入口）。
- [ ] 离线模式明确标注「离线简化模式 · 非 Agent」，单列不沿用旧双栏。
- [ ] 错因本/学习报告/设置可用且有真实空状态。
- [ ] 对照 `qa/uiux-v3/screenshots/` 走查 1280×800 与 900×700 无文字裁切、无横向滚动、无丑条。

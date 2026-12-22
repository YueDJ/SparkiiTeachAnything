# Phase K · v3 UI/UX 落地报告

- 分支：`YueDJ/feature-phase-k-v3`（新 child worktree `grampus`，基线 `main @ e84be9d`，包含 PR #12 / Phase I + J-A）
- 范围：把 `docs/design/DESIGN.md`、`tokens.css`、`IMPLEMENTATION-CHECKLIST.md` 与 `qa/uiux-v3/` 的 16 屏设计落到真实 `forge-app` 前端；不改 Agent 协议与后端能力，保留 Phase I / J-A 行为与全部测试。
- 设计交付物已随分支提交：`forge-app/docs/design/`、`forge-app/qa/uiux-v3/`。

## 1. 设计系统与 Token 落地

- 新增 `frontend/tokens.css`（与 `docs/design/tokens.css` 同源），所有宿主页面（`board.html` / `panel.html` / `pet-menu.html` / `pet.html`）引用；`common.js` 保留旧 `--surface/--line/--accent/--shadow` 别名映射到 `--sp-*`，避免旧视图回归。
- 冷灰玻璃舞台 + 冷青点睛 + 暖纸画板：窗口 22px 圆角、v3 玻璃渐变与 `--sp-shadow-window`；课堂画板使用暖纸渐变与 `--sp-shadow-paper`；棋盘木色沿用 `--sp-board-*`。
- 共享图标：`common.js` 提供线性 SVG 图标集（1.6px 描边、圆角端点、24 viewBox），菜单/按钮/状态均不再使用 emoji 当图标。
- 字体、字号阶梯、间距、圆角、阴影、动效时长/缓动、焦点环（`--sp-focus-ring` / paper 版）与 `prefers-reduced-motion`、`data-sp-reduce-motion` 全局生效。
- iframe 注入：`e2e/agent-page-proto/shell/tokens.css` 升级为完整 v3 tokens + 纸面反馈卡/学习反馈条基础样式；`bridge.js` 默认设置 `data-sp-surface="paper"`，新增 `window.sparky.renderFeedback(payload)` 标准纸面反馈卡（pass/retry 图标+文字+颜色、归因、下一步、提交次数），并保留 page 自定义渲染覆盖能力；`probe.js` 适配 paper 表面与首屏/可访问性审计；`agent_assets.js` 由 shell 文件重新生成。
- Agent 生成 prompt 与契约文档同步：纸面工作台默认表面、24px 页边距、>=32px 点击热区、`#page-feedback` 标准反馈卡/`renderFeedback`、统一 learner feedback chips；Rust 安全降级页改为暖纸卡片并继续满足契约校验。

## 2. 逐屏实现情况

| 屏 | 实现 |
|---|---|
| 01 首次启动 / API Key | 两栏 960×620 卡片：同心圆光点、三步清单；右侧 DeepSeek Key 44px 输入 + 显隐切换、测试连接回执、全部环节统一 deepseek-flash 说明卡、连接并开始主按钮、先离线体验入口、仅本机隐私说明；保留多配置/预设/质量档字段（放在主表单下方，兼容多 Provider CRUD 测试）。 |
| 02 入口 + 桌宠 | 居中大标题、composer 输入卡（54px 输入、提示与生成计划主按钮）、5 个快捷示例 chips、继续上次与最近方向两张卡；顶栏在线状态/记录/设置/收起。 |
| 03 调研/计划进度 | 58→50px 思考光点（轻微呼吸）、阶段清单 5 行（完成/进行中/等待/重试）、17px 细环 + 2px 柔光细线；无骨架块/粗块闪烁；当前 substep 文本、安心提示条、取消按钮与已用时；阶段事件原地更新同一 `.ag-progress-card`。 |
| 04 计划协商 + Diff | 计划头（目标/画像/元信息 chips/版本 seg）、两栏（主列表 + 288px 调研侧栏；≤1000px 隐藏侧栏）；保留/已调整/新增/已移除四态标签 + 软色卡（移除项虚线折叠卡）、diff 摘要条与统计、历史版本只读横幅 + 禁用确认；底部协商坞（自然语言输入、发送反馈、主确认按钮、快捷 chips）；修订中原地变暗 + 细进度线，失败保留旧计划并在原页提示。 |
| 05 课堂生成/审校进度 | 与 03 同一平静进度组件（lesson 阶段文案：学习计划已确认/提取本步要点/生成互动课堂/专家审校/准备批改与错因分析），审校拒绝/版式修复自动修订展示、可取消。 |
| 06 课堂 Shell | 54px 顶栏（品牌、方向/第 N 步/标题面包屑、进度 ticks、步骤标识、Reviewer/降级 badge、记录/设置/收起）；40px 工具条（返回计划、专注/标准/全屏 seg、提示/重置/换种讲法/复盘/下一步）；暖纸画板 + iframe 沙盒；底部轻状态条（提交次数/渲染提示）；尺寸切换只改容器不重载 iframe。 |
| 07/08 页内判分反馈 | 页内 `#page-feedback` 标准纸面反馈卡（bridge `renderFeedback`）：错误=琥珀 × + “再想想 · 还差一点”；正确=玉绿 ✓ + “答对了 · 做得不错”；含归因、具体中文反馈、下一步、提交次数；宿主 fallback 使用同一 `.sp-fb-card` 契约，显示在同一画板内且不锁页。 |
| 09 本地修订 | 工具条/页内触发页内底部暖纸修订条：标题 + “只重讲这一页，学习计划不变”、5 个 chips（没听懂/换个例子/太简单/换个图/讲慢一点）、输入、重新讲这一页、先不用、说明；发送后抽屉内细线与审校进度（保持当前页可见），成功后关闭并轻提示“已换用新讲法重新讲这一页 · 本步要点不变”，失败保留原页与原输入。 |
| 10 学习记录 / 错因本 | 档案顶栏 + 三 tab（学习记录/错因本/学习报告）+ 本地保存 chip；两栏卡片：方向/上下文/操作、地图项、可折叠历史时间线；错因本卡（木棋盘缩略图、×次数、最近错点、改名/合并、移除、恢复、当前错点、统计）；保留重命名/重画/导出/导入/删除确认等全部功能与文案。 |
| 11 学习报告 | 报告卡（阶段复盘标签、本地统计/模型润色徽标、生成/重新生成、复制 Markdown、保存路径、空状态引导）+ 真实方向/进度/记录数摘要 chips；保留真实报告 Markdown 数据、导出与离线降级标注。 |
| 12 设置 / 模型服务 | 左导航（模型服务/课堂与窗口/连接与离线/数据与隐私/关于）+ 右侧滚动区 + 固定底栏（保存更改/恢复默认）；Provider 列表卡片（当前/测试/编辑/切换/清除密钥/确认删除）、Key 44px 输入与眼睛、测试连接、预设 chips、质量档提示与“与主模型相同”；窗口/桌宠/离线/减少动效开关（本地持久化 + `data-sp-reduce-motion`）。 |
| 13/14 桌宠 / 托盘 / 窗口菜单 | `pet-menu.html` 与 `panel.html` 重写为 v3 玻璃菜单：头部品牌+在线/离线状态、打开/收起课堂、继续上次、新建方向、方向列表、学习记录/错因本/学习报告/设置…，底部“退出 Sparky”+ 电源图标 + 退出脚注（保持 `data-act="quit"` 为最后一个直接子项）；`panel.html` 保留 Provider 摘要/内联编辑/测试/保存/清除密钥；`main.rs` 原生托盘菜单同步为打开课堂/继续上次/新建方向/学习记录/错因本/学习报告/设置/退出 Sparky。 |
| 15 离线简化模式 | Agent 离线视图改为明确标注“离线简化模式 · 非 Agent”的暖色提示条 + 说明（计划与记录都在本机、不调用 Agent/不写错因本）+ 重新连接/检查 Key/查看当前方向记录/学习记录入口；不再进入旧双栏。 |
| 16 超时/错误/取消 | 状态卡（role=alert、图标、冷静文案“这次没准备好，记录不会丢 / 可以再试一次/回到入口/看记录”，无大面积红底）；取消卡（已取消这一步、计划保留、重新开始/回到入口）；加载/空状态文案同口径。 |
| 桌宠 | `pet.html` 改为 58px 玻璃圆 + 同心圆扩散/中心呼吸（6s/6.4s，reduced-motion 停止）、hover 外环、active 轻放大；保留 30px 命中半径与 450ms 点击防抖、拖拽/右键菜单。 |
| 旧离线/兼容视图 | 旧双栏 `b-cols` 仅保留在 `LEGACY_COMPAT` 测试兼容与离线历史兼容路径；在线 Agent 流程均走新单轨 v3 视图；旧 `panel` 教学侧栏不进入在线流程。 |

## 3. 保留的 Phase I / J-A 行为与新增测试

- 保留：单轨 Agent 流程（无旧 clarify/outline 闪回）、调研诚实来源/模型知识回退、计划协商/diff/版本、四智能体审校/修复/门禁、多题 payload、step_id 隔离、页内判分/重试/下一步、本地修订、复盘、记录/错因本/报告/导出导入、首次启动引导、Provider 多配置、菜单刷新、打开/隐藏/点击桌面不收起、桌宠双击、退出 Sparky 全清理。
- 新增 E2E（`e2e/run.js` `layerPhaseK`，+17 断言）：tokens 生效、onboarding/entry 布局、平静进度（17px 环/2px 线/无骨架）、计划四态 diff 与历史版本、900×700 计划首屏、课堂壳/暖纸 iframe、页内标准反馈卡、宿主 fallback 同契约、本地修订抽屉、档案 tabs、设置开关 + reduced-motion、统一菜单含退出 Sparky、桌宠 58px 玻璃圆、离线标注、错误卡 role=alert/无大红块。
- 新增验证脚本：
  - `e2e/phaseK-shots.js`：对真实 frontend 以 1280×800/900×700 截取 16 屏（E2E mock server）。
  - `e2e/phaseK-real-verify.js`：隔离 `FORGE_DATA_DIR` 启动真实 `forge.exe`，运行时读取真实 Flash key（不打印/不落盘），覆盖 onboarding→entry→调研进度→计划→协商 diff→课堂进度→真实生成课堂（1280×800 窗口 + 标准模式 + 900×700 emulation）→错/对页内反馈→本地修订→档案/错因本/报告→设置→桌宠/系统菜单→退出清理。

## 4. 验证结果

- `cargo test --bin forge`：**144 passed / 0 failed / 2 ignored**（最终运行）。
- `node e2e/run.js --no-window`：**338/338 passed**（原 321 + Phase K 17 条，全部原 Phase I/J-A 断言保持通过）。
- 真实 Flash smoke（`e2e/phaseK-real-verify.js`）：
  - 围棋入门：20/20 项检查通过，真实生成被 Reviewer 拒绝 3 轮后按设计进入“已降级 · 简版页面”，错误/正确判分、本地修订、档案、报告、设置、菜单、退出清理全部通过；`quit` 退出码 0、残留进程 0；trace 模型仅 `deepseek-flash`。
  - 电子电路：20/20 项检查通过，真实生成**未降级交互课堂页**（选择题 + 电路图，step_id `v2-u2-s1`），错/对页内反馈（`选项错误` / `无（回答正确）`）、本地修订保持同一 step_id、报告模型润色生成；退出码 0、残留进程 0；trace 仅 `deepseek-flash`；key 扫描 0 命中。
  - 证据：`qa/phaseK-v3-ui/REAL-SMOKE.json`、`REAL-SMOKE-circuit.json`、`key-scan.json`（均脱敏，无 Key）。
- 截图：
  - `qa/phaseK-v3-ui/screenshots/01…17-*_1280x800.png` / `_900x700.png`：37 张 E2E 真实 frontend 截图（含菜单/桌宠）。
  - `screenshots/real-*.png`：真实 WebView2 围棋 smoke（onboarding/entry/progress/plan/diff/lesson/feedback/revision/archive/report/settings/menus/pet）。
  - `screenshots/real-circuit-*.png`：真实 WebView2 电子电路 smoke（含真实生成电路课堂标准窗口与 900×700 截图、真实反馈卡、修订条、档案/报告）。

## 5. 与设计的偏差及原因

1. **Esc 只关闭最上层，不收起课堂**：DESIGN §3.1/§3.3 期望无浮层时 Esc 收起课堂；但 J-A 明确约定/测试要求 Esc/切出/点桌面不隐藏窗口（避免误收起），因此保留“Esc 逐层关闭菜单/提示/抽屉/修订条”，课堂通过顶栏收起按钮、桌宠点击、菜单收起/最小化到托盘收起。
2. **档案页 tabs**：设计稿为单 tab 切换；为保证学习记录、错因本、报告的全部数据/功能在打开档案后即达（并兼容既有 E2E 直接操作各区块），实现为三 tab 快速定位 + 两栏卡片同屏可见；900 下自动单列。
3. **报告图表**：未新增按天/能力聚合的柱状图，避免在日志缺少稳定时间序列时编造数据；使用真实报告 Markdown（进度、错因聚合、趋势、建议、来源轮次）+ 真实摘要 chips，并保留生成/重新生成/复制/导出/离线降级标注。错因本缩略图为统一暖木小棋盘装饰图，不伪造具体落子。
4. **Onboarding 表单密度**：在 Key/测试/Flash 说明/离线入口之外保留服务地址/模型/质量档/预设（多配置兼容与测试需要），因此比 mockup 01 略多字段，但保持单列表单与克制留白。
5. **真实生成页反馈卡**：bridge 会先渲染标准 `.sp-fb-card`；若生成页用自己的 handler 覆盖 `#page-feedback`（真实电子电路页使用自绘暖纸卡），宿主不强制覆盖。视觉与语义契约一致（图标+文字+颜色、归因、下一步）；E2E mock/安全降级页使用标准 `.sp-fb-card`。
6. **窗口尺寸**：真实窗口包含 52px 透明阴影/安全边，fit 会按设计宽高 + 边距请求；900×700 真实截图用 CDP viewport 模拟（真实 Tauri 窗口的 900×700 等价布局已在 E2E 精确验证）。真实生成页 manifest 默认 `compact` 时窗口较窄（专注模式），可点工具条「标准」即时切换。
7. **桌宠气泡**：桌宠独立窗口仅 140×140，未在窗口内放 hover 气泡（会裁切），用 `title`/`aria-label` + hover 外环替代；菜单与托盘的提示/脚注完整呈现。
8. **设置「外观」**：v3 主发布主题仅深色舞台玻璃（tokens.css 浅色主题按规范不在本次范围），导航保留模型服务/课堂与窗口/连接与离线/数据与隐私/关于。

## 6. 剩余缺口 / 后续可做

- 专用“超时（继续等待/先回计划）”独立状态卡：当前超时统一走自动重试 + 平静进度/错误恢复卡（文案与可恢复路径已按 16 对齐，但未做独立双按钮超时页）。
- 报告柱状图/掌握度条（需要后端暴露稳定的按日统计聚合）；错因本真实小棋盘缩略图（需要持久化每轮棋盘 payload 并在日志解析）。
- 设置“外观”分区、桌宠 hover 气泡（若未来放大桌宠窗口）、托盘左键弹出菜单（当前左键打开课堂，右键原生菜单，符合 J-A 托盘行为）。
- 所有环节模型均为 `deepseek-flash`，无 Key 写入文件或日志。

## 7. Phase K2 桌面窗口修复（owner 反馈）

- **方形阴影根因 & 修复**：原生 `transparent/decorations(false)/shadow(false)` 已开启，方形暗影来自透明窗口内 18–26px 留白 + 外阴影 `--sp-shadow-window: 0 32px 96px...` 被窗口矩形裁切。现圆角窗体填满窗口（body padding 0），删除全部窗口外壳外阴影/留白，仅留 inset 边缘高光；`--sp-shadow-window`/`--sp-shadow-menu` 改为 inset-only。
- **拖拽/缩放**：顶部栏全部支持 `data-tauri-drag-region="deep"`（grab/grabbing 光标，按钮自动排除）；新增 8 向透明边缘/角落热区（6px 边/14px 角）调用 Tauri `start_resize_dragging`，capability 增加 `allow-start-resize-dragging`；`resizable(true)` + `min_inner_size(760,600)`；`fit()/resize_board` 不再在视图渲染/窗口 resize 时抢回尺寸或位置（仅「专注/标准/全屏」显式按钮调整尺寸）；布局改为填满窗口响应式。
- **几何持久化**：移动/缩放写入 `window-board.json`，重启按显示器可见区夹取恢复（真实验证 `(120,90,980×680)` 重启精确还原）。
- **验证**：`cargo test --bin forge` 146 passed/0 failed/2 ignored；`node e2e/run.js --no-window` 360/360；`node e2e/phaseK-window-fix-verify.js` 11/11（真实 Tauri/WebView2，隔离数据目录，raw alpha 四角=0、圆角外 alpha 最大=0，5 尺寸截图合成桌面背景）。证据与截图见 `qa/phaseK-v3-ui/window-fix/`（含 `REPORT.md`、`WINDOW-FIX-VERIFY.json`、`screenshots/desktop-*.png`、旧问题对照 `before-entry_old-square-shadow.png`）。

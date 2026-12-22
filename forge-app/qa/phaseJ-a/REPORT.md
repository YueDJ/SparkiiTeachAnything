# Phase J-A 报告：v2 beta 架构/行为修复（单一 Agent 流程 + 窗口/退出/调研/进度）

## 根因定位（对应 owner 症状）
1. **配置密钥后出现旧大纲/旧画面**：`board.html` onboarding 保存后走 `loadRound()` 或旧 `entry`；在线旧 entry 仍调用 `clarify → draft` 生成旧大纲，再在 `start` 后 `create_direction → AgentUI.startFlow`，所以旧大纲先出现、随后被研究进度覆盖（症状 1/2）。
2. **进度页底部粗矩形块闪烁**：`agent.js` 进度页渲染 `.ag-skel`（`.ag-sk-line` 细条 + 96px `.ag-sk-box` 大块），CSS `@keyframes agsh` 1.25s 无限扫光；且每次 phase 事件整块 `setRootHtml`（症状 3）。
3. **「没有抓取到网上的信息」**：Phase I 调研是纯模型知识，prompt 明确写「当前运行时未提供联网抓取 / fallback=true」，模型在 research.summary 里写出失败口吻；前端默认文案也写「未联网抓取」；且 Conductor `max_tokens=2048` 在 4–6 单元计划时常截断 JSON 导致计划降级（症状 4/5）。
4. **点桌面/失焦后黑板消失**：`board.html` 同时挂了 `window.blur → hide_board`、document 外部点击 `hide_board`、`Escape → hide_board`；透明非激活窗口一失焦就隐藏（症状 6）。
5. **双击桌宠重开显示旧两栏教学画面**：`commands::open_board` 无条件 `emit_view("round")`，board 的 `onView('round')` 走 `loadRound()` 旧流程并 `AgentUI.deactivate()`（症状 7）。
6. **没有退出**：`commands::quit` 已存在但托盘无原生菜单、panel/pet-menu 无退出项；且 quit 未显式移除托盘/隐藏窗口；另有旧入口/旧视图在在线路径仍可达。

## 修复摘要
- **单一在线流程**：onboarding 保存后直达 Agent 入口/恢复；Agent 入口 `data-agent-entry` 输入领域 → `create_direction` + `agent_start`（不再 clarify/大纲）；在线/默认不展示旧两栏 round、旧 clarify/outline/control UI；旧方向改为只读/迁移视图；离线改为新壳内清晰标注「离线模式」的简洁页（配置模型 / 只读旧记录），不显示旧界面。旧 md/错因/报告/导出导入/agent 产物恢复保持兼容。
- **旧代码隔离**：legacy round/clarify/artboard 路径仅在 E2E 兼容开关 `window.__FORGE_E2E_LEGACY__`（仅 e2e/server.js 注入，真实 Tauri 从不设置）下保留用于旧内部回归测试；在线产品路径不可达。详见 `docs/phaseJ-a-single-track.md`。
- **窗口**：移除 blur/外部点击/Escape 隐藏；`open_board` 改为广播 `resume`，保持当前 Agent 进度/计划/步骤或按方向恢复；Agent 顶栏加显式「收起」；桌宠圆点加 450ms 去抖（双击只切换一次）；失焦不再丢状态。
- **退出**：新增托盘原生菜单（打开 Sparky / 系统菜单设置 / 退出），sysMenu 与 petMenu 底部加「退出」；`quit` 取消请求、隐藏/移除托盘、隐藏所有窗口、`app.exit(0)`。
- **调研**：新增 `research.rs` 真实联网 Wikipedia 检索（并行抓摘要；超时/失败/取消诚实回退），后端强制校正 `network_used/fallback` 与真实 citation、清理惊吓措辞；UI 显示「已参考联网来源生成计划（N 个来源）」或「已基于模型知识生成计划（未联网检索）」，来源标注真实抓取/模型参考（未联网核验）。Conductor plan `max_tokens` 2048→6144，修复截断 EOF 误降级。
- **进度**：删除 skeleton/shimmer CSS 与节点，改 5 阶段时间线 + 当前子步骤 + 轻量历史，并原位增量更新（无粗块闪烁/整页替换）；保留取消与修订/修复状态。

## 自动化测试（最终）
- `cargo test --bin forge` → **144 passed / 0 failed / 2 ignored**（原 138 + 6 新增：research 3、agent_flow 调研诚实性 2、menus/quit/单轨契约 1）。
- `node e2e/run.js --no-window` → **321/321 passed**（原 307 + 14 项 Phase J：首启 key→Agent 入口无旧大纲、调研联网/回退诚实文案、进度无闪烁块、blur/外部点击不隐藏、resume 保持 Agent 计划/步骤、旧方向只读/迁移、离线新壳标签、sysMenu/petMenu 退出、错误页无旧版回退等）。

## 真实 Tauri/WebView2 冒烟（隔离数据目录 + 运行时读取 owner 密钥；未打印/未入库）
- 脚本：`e2e/phaseJ-real-verify.js`（`--domain 电子电路 --cdp-port 9374`），产物脱敏后扫描：`key-scan.json` 0 命中。
- 结果：`flow.json` 全检查通过（`ok: true`，12/12 checks）。
  - 首启 onboarding 填 key 保存 → 直接 `data-agent-entry`；MutationObserver 期间旧 `.b-cols/[data-field=draft]/.e-list/.e-input` 0 次出现。
  - 领域输入 → 真实调研进度（`03-research-progress.png` 无任何粗闪烁块/skeleton 0/动画 none）→ 真实联网来源 2 个：计划显示「已参考联网来源生成计划（2 个来源）」，`research.network_used=true`，sources 为 zh.wikipedia 真实 URL（`04-plan.png`，6 单元非降级）。
  - 确认计划 → 生成真实 step（`v1-u1-s1`，非降级，`page_html_len=10667`，《欧姆定律》互动页 `06-step1.png`），DOM 无 `.b-cols` 旧界面。
  - 失焦/外部点击事件：Win32 窗口保持 visible=true、step/DOM 不变（本会话桌面锁屏，OS 级鼠标/前台切换无法注入；blur/外部点击/Escape 事件在真实 WebView2 页面派发验证，另有 Chromium E2E 覆盖）。
  - 显式「收起」后 board Win32 visible=false；在真实 pet WebView 中通过其 click 处理器连续双触发（双击去抖）→ board 重新 visible=true，仍是同一 `u1 · v1-u1-s1` iframe 页面（`08-restored-step-via-pet.png`）。
  - 菜单：petMenu 与 sysMenu 最后一项均为「退出」（`09-sysmenu-quit.png`）；点击 sysMenu 退出 → 进程 exit code 0，退出前 1 个 `forge.exe` + 11 个 `msedgewebview2.exe` 子进程，退出后 lingering=0。
  - 所有模型 trace：`deepseek-flash` only；trace 无 key。
- 截图/产物：`forge-app/qa/phaseJ-a/01-onboarding.png`、`02-agent-entry.png`、`03-research-progress.png`、`04-plan.png`、`05-step-progress.png`、`06-step1.png`、`07-after-focus-outside.png`、`08-restored-step-via-pet.png`、`09-sysmenu-quit.png`、`flow.json`、`key-scan.json`。
- 说明：真实冒烟前曾有一次因 Conductor 2048 max_tokens 截断触发安全降级计划，已修复为 6144 并复测通过；真实调研首次因 7s 总超时冷启动回退，已提到 6s/14s 并并行抓取摘要后复测联网成功。

## 仍存在 / 后续
- 桌面会话语义：本机测试会话处于锁屏（`Windows 默认锁屏界面`），无法做真正 OS 鼠标点击桌面/托盘图标的自动化；托盘原生菜单的创建由启动日志 `tray ready`、源码/单测与系统菜单/桌宠菜单真实点击退出共同佐证，建议人工在解锁桌面再点一次托盘「退出」确认。
- 视觉细化留给设计 worker（当前为行为/结构清理，进度页与入口已保持可继续设计的干净结构）。
- 桌面后台目前还有 owner 自己启动的 v2 beta 打包实例（`Sparky Learn Anything.exe`）未被触碰；真实冒烟按 PID/profile 隔离。

PR：https://github.com/YueDJ/SparkiiTeachAnything/pull/12

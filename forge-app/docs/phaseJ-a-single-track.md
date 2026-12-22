# Phase J-A：单一 Agent 在线流程与旧版清理说明

目标：把「在线配置了模型」时的学习流程收敛为唯一可见的 Agent 流程（领域/目标输入 → 联网调研/诚实模型知识回退 → 计划协商 → 确认 → 互动学习页），并修复窗口失焦消失、退出、进度闪烁块与调研误导文案。

## 1. 移除 / 收敛（在线与默认路径）

- **首启 onboarding 后不再进入旧 clarify / 大纲 draft / 旧 round 视图**：`saveProviderForm(onboarding)` 在在线模式下直接刷新状态并进入 Agent 入口/恢复当前 Agent 视图；不再调用 `loadRound()` 或旧 `entry`。
- **在线入口改为 Agent 入口**：`agent.js` 新增 `data-agent-entry`，输入领域/目标后直接 `create_direction` + `agent_start`，不再调用 `clarify` 生成旧地图草稿，也不再先展示两栏教学画面。
- **旧版双栏教学画面（legacy round）与旧 clarify/outline 编辑器、旧 control/artboard 互动路径**：在线模式与默认启动不再可达。`board.html` 的 `loadRound`/`showEntry`/`draftHtml` 等旧逻辑仅在显式 E2E 兼容开关 `window.__FORGE_E2E_LEGACY__` 下运行；真实 Tauri 应用从不设置该开关，仅用于保留旧前端内部的回归 E2E（artboard/coach/md 日志渲染）。
- **Agent 错误页/降级卡不再提供「使用旧版流程」**：在线失败只提供重试、回到 Agent 入口、看记录；旧版回退按钮已移除。
- **旧方向在线打开**：不再走 `agent_state none → loadRound`；改为清晰只读/迁移视图（`data-agent-direction`），可「用 Agent 重新规划」或「新建方向」，旧 md/错因/报告保留。
- **离线/无密钥默认页**：改为新壳内清晰标注「离线模式」的简洁页面（`data-agent-offline`：配置模型 / 查看当前方向只读记录 / 旧记录），不展示旧两栏教学画面或旧大纲编辑器。

## 2. 保留（离线/旧数据兼容）

- 旧 `logs/*.md` 日志、地图项、错因本、阶段复盘、导出/导入格式与旧 pending 兼容读写全部保留；记录的「记录/报告/导出」视图仍可从 Agent 打开，并可返回当前 Agent 视图而不是旧 round。
- `logs/agent/<方向>/` 的计划版本、session、pending、attempts、metrics 与重启恢复保持兼容；未完成步骤恢复为同一 Agent step 页面。
- 旧方向在离线模式只读查看；在线模式可迁移到 Agent 重新规划，不复活旧双栏教学界面。
- 旧前端 legacy 运行时代码保留在仓库中但被 E2E 兼容开关隔离，在线产品路径不可达；对应旧功能回归 E2E 仍使用隔离开关保持绿色。

## 3. 窗口 / 退出 / 调研 / 进度

- **窗口**：移除 `board.html` 的 `blur → hide_board`、点击外部 `hide_board`、`Escape → hide_board`；点击外部/其它窗口不再隐藏或销毁课堂。隐藏只通过 Agent 顶栏「收起」按钮、桌宠圆点（单击/双击去抖后只切换一次）、托盘显式操作；`open_board` 不再广播 `forge-view: round`，而是广播 `resume`，前端保持当前 Agent 视图（进度中/计划/步骤/待审校）或按当前方向恢复，不会回退旧界面。
- **退出**：托盘原生菜单（打开 Sparky / 系统菜单设置 / 退出）、`sysMenu`（panel.html）与 `petMenu`（pet-menu.html）底部均有「退出」，调用 `commands::quit`：取消在途请求、隐藏并移除托盘图标、隐藏窗口、`app.exit(0)`；真实冒烟确认退出后 `forge.exe` 与其 11 个 `msedgewebview2.exe` 子进程全部结束，无残留。
- **调研**：新增 `src-tauri/src/research.rs`，通过维基百科公开 API 真实联网检索 1–2 个来源（6s HTTP / 14s 总超时，并行抓取摘要，失败/超时/取消不报错而是诚实回退）；`Conductor` 提示收到真实来源摘要时要求只引用真实 URL，未联网时要求使用平实口吻并留空来源。后端 `apply_research_context` 强制校正 `network_used/fallback` 与真实来源引用，并把「没有抓取到网上信息/抓取失败」等惊吓措辞清理为「未联网检索」。计划 UI 明确显示「已参考联网来源生成计划（N 个来源）」或「已基于模型知识生成计划（未联网检索）」，来源区标注「真实抓取来源」或「模型参考（未联网核验）」。
- **调研 / 计划输出预算**：Conductor 计划调用 `max_tokens` 由 2048 提升到 6144，修复真实运行中 4–6 单元计划 JSON 被截断导致 EOF 解析失败并误降级为模板计划的问题。
- **进度**：删除 `.ag-skel/.ag-sk-line/.ag-sk-box` 与 `agsh` shimmer 动画（原闪烁粗矩形块来源）；进度页改为 5 阶段时间线 + 当前子步骤文字 + 轻量历史，并改为同 DOM 增量更新（不整块替换/闪烁），保留取消按钮与修订/修复状态。
- **调研子步骤**：后端 `emit_phase` 依次推送「正在联网检索可靠来源…」「已抓取 N 个可靠来源，正在整理调研笔记并生成计划…」或「未联网检索，正在基于模型知识生成学习计划…」，前端阶段映射同步推进调研/计划。

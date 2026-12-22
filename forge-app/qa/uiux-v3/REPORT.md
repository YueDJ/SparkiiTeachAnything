# Phase J-B 设计交付简报（Sparky Learn Anything v3）

**设计方向**：冷灰玻璃「舞台」+ 暖纸「画板」。壳层安静克制（冷青点睛、细线、低对比玻璃），课堂页用暖纸工作台与木棋盘成为视觉主角；所有界面统一 `--sp-*` token，建立「一个舞台、一条流程、一套组件」的专业桌面观感。

**对照 v2 抱怨的关键改进**
- 进度屏：阶段清单 + 17px 细环 + 2px 柔光细线，彻底替代粗大闪烁矩形/骨架块。
- 去双轨：在线流程只保留 Agent 单轨视图；给出旧双栏/旧 outline/旧 UI 的删除清单与重开恢复规则。
- 文案去恐吓：调研降级统一为「已基于模型知识生成计划」，错误/超时/断网只讲事实与下一步。
- 窗口/桌宠：点击桌面不收起；仅桌宠/菜单/Esc 收起；24px 桌面边距 + 88px 桌宠带；从桌宠上方展开、全屏时桌宠收边。
- 退出：桌宠右键、托盘、窗口 ⋯ 三处菜单统一含「退出 Sparky」，并明确「最小化到托盘」与完全退出的区别。
- 计划协商：保留/修改/新增/移除四态内联 diff（颜色 + 标签双编码），底部就近自然语言输入 + 快捷 chips + 版本回看。
- 学习页：沙盒 iframe 壳 + 暖纸画板，1280×800 与 900×700 首屏可见棋盘/题目/提交；答错/答对反馈卡与「换种讲法」都在页内完成，不设独立侧边输入。
- 离线与档案：明确标注「离线简化模式 · 非 Agent」的单列练习；统一学习记录/错因本/学习报告 tabs；设置分区 + 就地测试 Key。

**交付物（均在 forge-app/ 下）**
- `docs/design/DESIGN.md`（432 行完整规范：原则、旅程地图、16 屏逐屏规范、组件、文案库、抱怨对照）
- `docs/design/tokens.css`（颜色/字体/间距/圆角/阴影/动效/焦点/纸面/深浅主题 token）
- `docs/design/IMPLEMENTATION-CHECKLIST.md`（P0/P1/P2、精确文件与行号、旧 UI 删除清单、状态规则、风险）
- `docs/design/CRITIQUE.md`（设计取舍自评）
- `qa/uiux-v3/mockups.html` + `mockups/01…16-*.html`（16 屏自包含高保真稿，无外链资产）
- `qa/uiux-v3/screenshots/`（32 张 PNG：16 屏 × 1280×800 / 900×700）
- `qa/uiux-v3/QA-REVIEW.md`（抱怨对照与迭代走查记录）
- `qa/uiux-v3/scripts/shoot.mjs`（一键重渲染截图）

**实施优先级 Top（详见清单）**
1. P0-1：删除 `board.html` 的 click-outside 与 `window blur → hide_board`，改为分层 Esc；修复重开先渲染旧 UI。
2. P0-2：`pet-menu.html` / `panel.html` / 托盘三处统一菜单并接入「退出 Sparky」（复用已有 `commands::quit` 并确认清理）。
3. P0-3：`agent.js` 进度页换平静进度组件；删除 `ag-skel/ag-timeline` 与「未联网抓取」「用旧版流程继续」。
4. P0-4/5：计划页四态 diff + 底部协商坞；课堂壳/纸面画板/页内反馈卡（建议在 `bridge.js` 提供 `#sparky-feedback` 标准挂载点）。
5. P0-6/7/8：页内本地修订抽屉；首次启动 Key 设置；离线简化模式（单列、明确标注、不沿用旧双栏）。

**说明**：未修改任何产品代码（仅新增 `docs/design/` 与 `qa/uiux-v3/`）；无 API Key 写入；工作树分支 `YueDJ/phase-jb-sparky-ui`，基线 `main @ 52d1e03`。

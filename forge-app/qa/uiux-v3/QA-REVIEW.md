# QA / 设计走查记录（Phase J-B）

## 交付物
- 规范：`forge-app/docs/design/DESIGN.md`、`tokens.css`、`IMPLEMENTATION-CHECKLIST.md`、`CRITIQUE.md`
- 设计稿：`forge-app/qa/uiux-v3/mockups.html`（索引）+ `mockups/01-*.html` … `16-*.html`（自包含，仅本地 `base.css` 与内联 SVG，无外链资产/CDN）
- 截图：`forge-app/qa/uiux-v3/screenshots/<id>_1280x800.png` 与 `_900x700.png`（16 屏 × 2 = 32 张）
- 重渲染：`cd forge-app/qa/uiux-v3 && node scripts/shoot.mjs`（可用 `node scripts/shoot.mjs 04-plan 06-lesson` 只跑指定屏）

## 对 v2 抱怨的设计回应
| 抱怨 | 设计稿中的解决 | 截图 |
|---|---|---|
| 双轨/重复旧大纲闪现 | 在线单轨；计划/课堂只渲染一个主区域；无旧 outline；旧 UI 删除清单见实施清单 | `04-plan`、`06-lesson` |
| 进度屏粗大闪烁矩形块 | 阶段清单 + 17px 细环 + 2px 柔光细线；无骨架块/整屏闪烁 | `03-research`、`05-lesson-progress` |
| 「没有抓取到网上的信息」吓人 | 改为「已基于模型知识生成计划」+ 安心提示条 + 来源如实列在侧栏 | `03-research`、`04-plan` |
| 点击桌面窗口消失，重开旧 UI | 页面无 click-outside / blur 收起；只有桌宠、菜单、Esc 收起；重开恢复最新状态 | `13-pet-menu`、`14-tray-menu`、`12-settings` |
| 找不到退出 | 桌宠右键、托盘、窗口 ⋯ 三处菜单均含「退出 Sparky」+ 退出脚注 | `13-pet-menu`、`14-tray-menu` |
| 页面风格不统一 | 统一壳层 + 暖纸画板 + `--sp-*` token + 页内标准反馈卡 | `06`–`09`、`tokens.css` |
| 窗口/桌宠位置不清 | 24px 桌面安全边、88px 桌宠带、尺寸模式、从桌宠上方展开、全屏时桌宠收边 | `02`、`06`、`13`、`14` |
| 错因/报告/设置弱 | 档案 tabs + 错因卡缩略棋盘 + 报告建议 + 设置分区/就地测试 | `10-error-book`、`11-report`、`12-settings` |
| 离线/失败粗糙 | 明确标注的离线单列简化练习 + 可恢复四态 + 非指责文案 | `15-offline`、`16-states` |

## 截图走查与迭代记录
1. 初次渲染：发现窗口 `emerge` 动画在无头截图里截到半透明帧 → mockups 静态稿去掉入场动画（动画时长/缓动保留在 `tokens.css` 供实现使用）。
2. 走查 1280×800：`03-research`、`05-lesson-progress` 底部操作栏被窗口下沿裁切 → 窗口高 604 → 636，并收紧上边距；重截通过。
3. 走查 900×700：`02-entry` 内容偏上、下方留白大 → 改为垂直居中；`15-offline` 离线提示描述在窄屏被隐藏 → 保留描述并收紧字号；`14-tray-menu` 桌宠被任务栏裁切 → 桌宠抬到任务栏上方 56px，菜单与桌宠错开 8px。
4. 走查 `12-settings`：发现 `.settings-body` 继承 `win-body` 的纵向 flex，导致导航与主内容上下错位 → 改为 `flex-direction: row`；滚动区底部加 26px 渐隐避免控件被切一半。
5. 走查 `11-report`：SVG 窄视窗被 `meet` 居中导致柱状图两侧空、柱子视觉悬浮 → 改为 `width:100%; height:auto; aspect-ratio` 并按基线 100 重算柱高；重截柱子贴基线、铺满卡片。
6. 走查 `06`–`09`：进度 ticks 与「第 1 步 / 共 4 步」语义不一致 → 统一为当前步 `now`，通过后为 `done + now` 并标注「1 / 4 · 已通过」；`09` 修订条在 900×700 下完整可见。
7. 终检：32 张截图逐张检查，无横向溢出、无文字裁切、无粗块闪烁、无红色大块错误；主要操作在 1280×800 与 900×700 首屏可见；菜单项含退出且可读。

## 备注
- 截图由 headless Chrome（`--headless=new --hide-scrollbars --force-device-scale-factor=1 --window-size=1280,800|900,700`）生成，尺寸与 `screenshots/` 文件名一致。
- mockups 使用系统字体（Segoe UI / Microsoft YaHei UI），在目标 Windows 环境上的字形与截图一致；无网络字体、无外链图片。
- 本阶段未修改任何产品代码（`forge-app/frontend/*`、`forge-app/src-tauri/*` 均未改动）。

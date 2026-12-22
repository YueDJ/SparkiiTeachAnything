# Phase K2 · 桌面窗口修复报告（去方形阴影 + 拖拽/缩放）

- 分支：`YueDJ/feature-phase-k-v3`（PR #13，未合并）
- 目标：修复 owner 在 v3 构建中看到的两个真实桌面问题：圆角窗口背后的方形阴影，以及窗口不能拖动/缩放。
- 未触碰 owner 真实数据目录；真实 App 验证使用隔离 `FORGE_DATA_DIR` 与独立 WebView2 用户目录，未使用真实 Key。

## 1. 根因

1. **方形阴影**：`main.rs` 其实已经设置了 `transparent(true) + decorations(false) + shadow(false)`（Windows 原生阴影关闭）；问题是前端在透明窗口里仍然保留了 18–26px 的“阴影安全边”，并在 `#surface` / `.ag-shell` 上绘制了巨大的外阴影（`--sp-shadow-window: 0 32px 96px ...`）。透明窗口的矩形边界把这些外阴影裁成一个比圆角卡片更大的暗色方块，看起来就是“圆角窗口后面露出的方形阴影”。旧证据：`before-entry_old-square-shadow.png`（旧版 raw 截图，透明边距里 alpha 阴影被矩形裁切）。
2. **不能拖动**：`decorations(false)` 的无边框黑板窗口顶部栏没有 `data-tauri-drag-region`（只有桌宠 `pet.html` 有），系统标题栏又不存在，因此没有任何可拖动区域。
3. **不能缩放**：`board` 已是 `resizable(true)`，但 `board.html` 的 `window resize` 监听会调用 `fit()` → `resize_board`，`agent.js` 的 `fit()` 又按视图写死窗口尺寸，`resize_board` 还会 `anchor_board` 把窗口重新吸附回桌宠旁边。用户刚拖完边/角，窗口立刻被前端“抢回”原尺寸/原位置，表现为完全缩放不了；此外页面中也没有 8 向缩放热区/光标反馈。

## 2. 修复实现

- **去方形阴影**：
  - 圆角窗体改为填满整个透明窗口（`#surface` / `.ag-shell` `width:100vw;height:100vh`，`body padding:0`），移除 36/52px 阴影留白与所有窗口外壳的外阴影；窗口/chrome 只保留 `inset` 边缘高光（`--sp-shadow-window`、`--sp-shadow-menu` 改为 inset-only，菜单同步去掉外阴影）。
  - 保留原生 `transparent(true) / decorations(false) / shadow(false)`；圆角由 22px `border-radius` + 透明页面背景产生，不再有矩形阴影背板。
- **拖拽移动**：
  - 黑板窗口三种顶部栏（`board.html` 旧 `.b-rail`、onboarding/settings `.sp-topbar`、`agent.js` `.ag-topbar`）统一加 `data-tauri-drag-region="deep"`，使用 Tauri 2 内置 drag 脚本（按钮/输入等可交互元素自动排除；双击标题区由 Tauri 内置 `internal_toggle_maximize` 切换最大化）；顶栏 `cursor:grab / grabbing` 反馈。
  - 隐藏/重开/切换视图不再调用 `place_board` 把窗口拉回桌宠位置，用户拖动后的位置保持不变。
- **8 向缩放**：
  - `board.html` 增加 8 个透明窗口边缘热区（`data-resize-dir`: North/South/East/West/NorthEast/NorthWest/SouthEast/SouthWest），6px 边 / 14px 角，对应 `ns/ew/nesw/nwse-resize` 光标；`pointerdown` 调用 Tauri `start_resize_dragging`，capability 增加 `core:window:allow-start-resize-dragging`。
  - 原生窗口配置 `.resizable(true)`、`.min_inner_size(760.0, 600.0)`（无上限，可任意放大）；`resize_board` 最小尺寸下限同步为 760×600，并只做显示器可见范围夹取不再重锚定。
  - 视图渲染/窗口 resize 不再自动调用 `resize_board`；仅工具条「专注/标准/全屏」是显式用户操作，会按模式请求窗口尺寸（820×680 / 1280×800 / 屏幕可用尺寸）。
  - 布局改为填满窗口响应式：plan 侧栏 ≤1000px 隐藏，顶部栏窄窗隐藏次要 badge/上下文但保留计划状态与步骤标识，step 工具条窄窗可换行，内容区内部滚动不撑开 body。
- **窗口几何持久化**：
  - 窗口移动/缩放事件节流写入 `FORGE_DATA_DIR/window-board.json`（逻辑坐标）；隐藏/退出前强制落盘最终几何。
  - 重启时读取并在显示器可见范围内夹取（不足最小尺寸补到 760×600），多显示器/离屏几何自动拉回；无有效记录时保持旧的桌宠锚定初始位置。

## 3. 真实 App 验证（隔离数据目录）

脚本：`node e2e/phaseK-window-fix-verify.js`（结果：`WINDOW-FIX-VERIFY.json`，全部 11 项断言通过）。

- 窗口信息：Win32 probe 确认 `Tauri Window` 可见、≥760×600；Tauri API `isResizable()=true`、`isDecorated()=false`。
- 真实尺寸/位置/重启恢复：Win32 移动到 `(120,90,980x680)` → `window-board.json` 记录 `{x:120,y:90,w:980,h:680}` → 退出码 0 重启后 Win32 rect 精确恢复为 `(120,90,980x680)`。
- `resize_board(300,200)` 被夹到 `760×600`（最小尺寸下限生效）。
- 真实 WebView：顶栏 `data-tauri-drag-region="deep"`、cursor `grab`；8 个 `data-resize-dir` 热区全部存在、`pointer-events:auto` 且光标映射正确。
- 像素级无方形阴影验证：真实透明截图 raw alpha 检查 + 合成到深色桌面渐变：
  - 四角 alpha 全为 `0`；圆角外区域（每角 22px 半径外）最大 alpha 为 `0`、不透明像素为 `0`；
  - 窗口边缘中点 alpha ≈ 232–236（半透明玻璃窗体本身），证明没有额外方形背板/外阴影；
  - 5 个尺寸 × 2 个真实视图（onboarding、entry）均通过：圆角 22px、computed box-shadow 仅 inset、body 透明、无横向溢出、关键控件在视口内。
- 截图（`qa/phaseK-v3-ui/window-fix/screenshots/`）：
  - `desktop-onboarding_{760x600,900x700,1100x760,1280x800,1400x900}.png`
  - `desktop-entry_{760x600,900x700,1100x760,1280x800,1400x900}.png`
  - `desktop-restored-entry.png`（重启恢复几何后的真实窗口）
  - 旧问题对照：`../before-entry_old-square-shadow.png`

## 4. 自动化测试

- `cargo test --bin forge`：**146 passed / 0 failed / 2 ignored**（原 144 + 2 条新增：几何夹取/最小尺寸、窗口 chrome 契约检查）。
- `node e2e/run.js --no-window`：**360/360 passed**（原 338 + 22 条 Phase K2 窗口断言，覆盖配置、无外阴影 CSS、drag region、8 向手柄方向与光标、mock 下 `start_dragging`/`start_resize_dragging` 调用、窗口 resize 不再触发 resize_board 回弹、以及 760×600/900×700/1100×760/1280×800/1400×900 布局无溢出）。
- `node e2e/phaseK-window-fix-verify.js`：真实 Tauri/WebView2 验证 **11/11** 通过。

## 5. 限制

- 自动化环境无法真实按住鼠标拖动系统窗口，拖拽通过「真实 WebView DOM/内置 Tauri drag region + E2E mock 断言 `start_dragging` 调用」与 Win32 程序化移动/缩放共同验证；人工可在桌面直接拖顶栏/拖 8 向边缘确认手感。
- 窗口几何按逻辑像素保存；极端多显示器 DPI 切换时由夹取逻辑保证可见，但可能不会保留精确像素比例。
- 历史 Phase K 的 `qa/phaseK-v3-ui/screenshots/real-*.png` 为旧构建留档，未覆盖；本次新证据统一在 `window-fix/`。

# Batch 6 · 内测打磨：P1 遗留清单 + P2 快赢

日期：2026-12-21（本机 Windows / WebView2 / debug build）
范围：只处理 batch 5 内测 backlog 中的 P1 遗留项（提示词与真实输出质量、错误呈现、系统菜单状态新鲜度）与 P2 质量模型提示；不新增产品功能，不改已有用户配置。

## 1. 真实模型输出质量约束与离线样本回归

- **变式近似换皮（1a）**
  - 提示词升级 `task-v5`：变式块明确「先换情境再出题」（先换角色/案例/场景至少 2 个要素），禁止只换数字、同义词、语序或错别字的近似改写；被判重后的强化重试 prompt 额外带入上一次重复生成的题面（禁止照搬）。
  - 本地确定性去重保留：同答案键时字频 0.78 / bigram Dice 0.58；仍重复则重试 1 次后回退带标注本地兜底变式。
  - 新增离线回归夹具 `src-tauri/fixtures/real_model_regression.json`（batch 5 真实样本，已脱敏），单测断言样本被识别为重复。
- **入门地图非练习项（1b）**
  - 提示词升级 `clarify-v2`：地图项必须是可练习、可验收的能力动作，禁止把注册账号、下载/安装软件、购买器材、加微信/进群、关注公众号、扫码、充值/付费/订阅当成地图项；明确说明学软件需要准备环境时可写成「安装环境并跑通示例」这类练习动作。
  - 本地确定性校验/清洗：只拦「无学习动作」的纯注册/下载/购买/关注/安装软件条目（「安装环境并跑通示例」「安装 Python 环境并运行第一行代码」等合法项保留），命中项替换为可练习表述并带「已改为可练习项」标注；`ClarifyView.map_note` + trace `map_cleaned` 记录改写。
  - 回归夹具 + 单测覆盖误杀/漏拦样例。
- **judge 怪词/乱码（1c）**
  - 提示词升级 `judge-v5`：要求自然通顺中文与正常术语，不自造术语、不堆叠重复字符/异常符号；D2 结构化字段与长度上限保持不变。
  - 本地轻量清洗：去控制/零宽/替换字符/私用区字符，折叠 ≥3 个连续重复符号与 ≥4 个重复字符；结构化 JSON 的 feedback 为空时回退到 error_point/next_focus/自然中文提示，绝不把整段 JSON 当点评显示；棋类上下文把明显怪词「黑盘」修正为「棋盘」。
  - 回归夹具 + 单测覆盖重复符号、重复字符、空 feedback 回退。

## 2. 错误呈现（测试连接 + 普通请求失败）

- `LlmError` 拆成用户可见的 `message/summary()`（按类别简明中文原因 + 状态码）与 trace 专用 `detail/trace_detail()`（原始上游片段，脱敏 + 截断 ≤200 字符）。
- 分类覆盖：密钥无效/未授权（401/403）、余额不足（402）、模型不存在（404 或响应提示 model_not_found）、请求参数/请求被拒绝（400）、限流（429）、服务暂不可用（5xx）、地址不可达/网络失败、超时、返回格式异常（非法 JSON/空内容）。
- `test_connection`、clarify / round / judge / hint / review / report 的降级与失败路径均改用简短用户原因；原始细节只进 trace（`trace_detail()`，如 HTTP 状态 + 脱敏后的 body 片段）。
- 单测覆盖分类、密钥脱敏、≤200 截断、trace 落盘与普通请求失败；E2E 覆盖测试连接失败与 judge 失败 UI 不出现 JSON/超长片段。

## 3. 系统菜单 show 时主动刷新

- `show_sys_menu` / `show_pet_menu` 在显示窗口后通过 `app.emit("forge-menu-refresh", "sysMenu"|"petMenu")` 主动推送刷新；`common.js` 新增 `F.listen`，`panel.html` 与 `pet-menu.html` 监听并按窗口标签重新拉取 `system` / `get_state`，原有 focus/visibility 监听保留为兜底。
- 单测校验事件接线；E2E 模拟外部窗口修改 provider/方向后直接推送 show 事件，断言菜单无需 focus 即更新。

## 4. P2 质量模型提示与一键同主模型

- 引导/模型设置/托盘系统菜单保留既有默认（DeepSeek 预设 `deepseek-v4-pro` 不改已有配置），在质量模型输入下方新增延迟/费用提示（更强模型约 1.2s+、费用更高）与「与主模型相同」一键按钮（把主模型当前值复制到质量模型）。
- 单测 + E2E 覆盖 onboarding 与 sysMenu 面板的提示展示、一键复制与保存值。

## 5. 测试证据

```sh
cd forge-app/src-tauri
cargo test --bin forge
# -> 100 passed; 0 failed; 2 ignored（deepseek_live_smoke / deepseek_live_validation）

cd ..
node forge-app/e2e/run.js --no-window
# -> 246/246 passed

# 运行中 debug app（隔离 FORGE_DATA_DIR）：
node forge-app/e2e/run.js
# -> 253/253 passed（含 7 项真实 Win32 窗口几何检查）
```

真实模型 live 验证（临时隔离数据目录，运行时从本机配置注入 `FORGE_API_KEY`，不落盘、不打印）：

- `deepseek_live_validation`：**42/42 checks passed**，约 27s，35 条 trace 事件，prompt 版本覆盖 clarify-v2 / look-v1 / task-v5 / hint-v1 / judge-v5 / review-v1 / report-v1 / ping；未降级；导出/报告/trace/usage 均无 key。

## 6. 脱敏确认

- 新增/修改源码、测试、E2E、fixture（`real_model_regression.json`）与本文档均不含真实 API key；测试中出现的 `sk-forge-e2e` / `sk-e2e-test` / `sk-secret-test` 均为占位假 key。
- live 测试只从环境变量 `FORGE_API_KEY` 读取密钥，写入独立临时目录（不在 `%APPDATA%\com.forge.desktop\forge`）；真实用户配置只读未写。
- `trace_detail()` 对实际 key、`sk-…`、`Bearer …` 形式脱敏并截断 ≤200 字符；单测与 live 均断言 trace/usage/logs/export/report 无 key。
- 已扫描本次所有变更文件与未跟踪文件，未发现本机真实 key 明文。

## 7. 局限与决策点

- 地图项清洗与 judge 乱码清洗采用轻量确定性规则 + 提示词约束，不额外自动重试 clarify/judge（避免增加延迟与 token）；极端新变体外部动作词可能漏检，需后续按真实样本扩充。
- judge 怪词修正目前只对棋类上下文的「黑盘/白盘 → 棋盘」做确定性修正，其他领域术语仍主要依靠 `judge-v5` 提示词约束。
- 默认质量模型仍保持 `deepseek-v4-pro`（不改变已有配置与预设），只增加提示与一键同主模型；是否把首次引导默认改为 `deepseek-flash` 待 owner 决策。
- 真实窗口验收通过 CDP + Win32 几何探针完成；未复测全局鼠标合成点击、托盘右键菜单键盘操作、高 DPI/多显示器等 batch 5 已记录的手工项。

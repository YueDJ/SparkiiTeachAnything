# Batch 5 · 真机真 key 验收与内测打磨记录

日期：2026-12-21（本机 Windows / WebView2 159.0.4402.72 / debug build）
模型：DeepSeek `https://api.deepseek.com`，主模型 `deepseek-flash`，质量模型（owner 配置）`deepseek-flash`；另探测 `deepseek-v4-pro` 也被端点接受。
**所有输出、日志、报告、导出包、提交记录均不包含 API key；密钥只在运行时从环境变量 / 隔离目录读取。**

## 1. 隔离数据目录（新增）

- `state::resolve_data_dir(app_config)`：优先读 `FORGE_DATA_DIR`，其次 `SPARKY_DATA_DIR`，均为空时回落 `<app_config>/forge`。
- `main.rs` 启动时改用该解析结果；QA 全程使用 `%TEMP%\sparky-qa-*` 隔离目录，并复制旧 `settings.json` 进去验证迁移。
- owner 真实 `%APPDATA%\com.forge.desktop\forge` 全程未写入（mtime 仍为 2026-12-20 22:20，旧单配置字段 `api_key,base_url,model,quality_model,active` 保持原样）。
- 单测：`state::tests::data_dir_override_respects_env_and_falls_back_to_app_config`。

## 2. 真实模型端到端（`src/live_tests.rs`，ignored）

运行：

```sh
cd forge-app/src-tauri
# FORGE_API_KEY 来自本机真实配置（这里不写出）
cargo test --bin forge deepseek_live_smoke -- --ignored --nocapture
cargo test --bin forge deepseek_live_validation -- --ignored --nocapture
```

最终结果（最终代码）：

- `deepseek_live_smoke`：1 passed，3.25s；ping 347ms reply=OK；clarify 真实译名与地图，get_round 真实板书+题面。
- `deepseek_live_validation`：**42/42 checks passed**，29.41s，35 条 trace 事件，累计 **15,209 tokens**（completion usage 合计），全部 `model=deepseek-flash`，prompt 版本齐全（clarify-v1 / look-v1 / task-v4 / hint-v1 / judge-v4 / review-v1 / report-v1 / ping）。
- 中间第 2 次运行曾出现 40/42：真实报告润色输出含「判定为再练」被误判为改判 → 已修复并回归（见第 4 节）；修复后最终运行 42/42 且报告润色保持 `polished=true`。

分阶段实测（最终运行，两个领域：围棋 = board 任务，AI Agent = text 任务）：

| 阶段 | 实测 | 延迟 | tokens | 结果 |
|---|---|---|---|---|
| `test_connection`（saved + 表单未保存值） | 主/质量模型均连通，返回 OK | 296ms / 266ms | 0（连接自检） | pass |
| 模型名接受度 | `deepseek-flash` 296ms；`deepseek-v4-pro` 1887ms | — | — | 均 OK |
| clarify（地图生成） | 围棋 map=8、AI Agent map=8，非离线降级 | 1750 / 2646ms | 550 / 532 | pass |
| get_round（look_html + task + control） | 围棋 board 19 路（answer=1，本地可判）；AI Agent text；look 721 / 1030 chars，无降级 | 1416 / 1677ms | 1261 / 1297 | pass |
| hint level 1 / 2（含防泄漏） | 2 次请求均 model 直出、≤80 字、未命中答案/选项/坐标，level 2 与 level 1 不同；第 3 级被本地硬拒 | 721/532ms；604/594ms | 202/212；200/205 | pass |
| submit_round / judge-v4 | 围棋走本地 board-v1 优先（LLM 解释不得改判）；AI Agent LLM 判定；attribution 全部 structured，字段与长度在上限内 | 824 / 732ms | 579 / 577 | pass |
| generate_review + regenerate_review（命令核心） | 两次真实模型复盘，命令核心 + pending 路径替换成功 | 1149 / 1095ms | 344 / 397 | pass |
| variant round（task-v4，再练变式 + 去重） | `variant=model`，题面与上次不同、去重未命中 | 1819ms | 1548 | pass |
| judge-v4 专项（无本地判定） | structured JSON，passed/feedback/error_point/misconception/next_focus 齐全，句数/字数未越界 | 800ms | 576 | pass |
| verifier 优先级 & concise 上限 | 本地 retry / 本地 pass 强制覆盖模型 passed；concise 档 ≤2 句、≤160 字 | 多轮 590–872ms | 577–629/轮 | pass |
| report-v1 模型润色 | label=本地统计版+模型润色，持久化可加载，文件无 key | 1021ms | 951 | pass |
| report 本地模板（无 key） | 离线本地统计版，tokens=0，明确标注「未生成（未配置模型）」 | 4ms | 0 | pass |
| 脱敏扫描 | trace / usage / logs / 报告 / 导出 zip 均不含 key | — | — | pass |

注：真实模型偶发输出怪词（如把「棋盘」写成「黑盘」）、变式题面与原题贴近、入门地图项带「下载打谱软件/注册账号」等非纯练习动作，属于提示词/模型质量问题，已记录在内测 backlog；本地兜底与去重保证不静默复用原题。

## 3. 真实 Windows 窗口 / WebView2 验收

构建与启动：`cargo build`（debug，`target/debug/forge.exe`），`FORGE_DATA_DIR=%TEMP%\sparky-qa-main2` 隔离目录，复制 owner 旧版 `settings.json` 验证自动迁移（v1 → v2、`onboarding_done=true`、key 保留在隔离目录）。启动日志确认 pet / board / petMenu / sysMenu 创建成功。

自动化方式：真实窗口存在 + Win32 几何探针（`e2e/win32.ps1`）+ WebView2 远程调试 CDP 连接**真实 Tauri 页面与真实 Rust IPC**（不是 mock server）。`webview2` 进程 159.0.4402.72。

结果：

- `node forge-app/e2e/run.js --no-window`：**238/238 passed**。
- 应用运行中执行 `node forge-app/e2e/run.js`（含 Layer 1 真窗口）：**245/245 passed**（7 项 Win32 真实几何检查全过：pet+board 窗口存在、锚点 rightGap=24px、gap=12px、在 workArea 内、宽度按内容自适应 784px 等）。
- 真实窗口 CDP 分阶段验收：
  - 主链路 Phase A（入口→clarify→draft→get_round→hint1/2→submit→review→regenerate→next 变式→log/错因本→rename/skip→export→import→report）：**19/19**。
    - clarify 1521ms / draft 8 项；get_round 1131ms，19 路 board、task 正常；hint1 913ms / hint2 669ms，按钮 2/2→1/2→0/2，第 3 级被拒；submit 1298ms，本地 board-v1 + 结构化错因 UI；review 1529ms、regenerate 1608ms 且显示「重新生成中」并替换正文；变式轮 1951ms 且题面不同；日志 2 轮、错因本 2 类、当前错点 2 条；导出约 3.8KB、无 key；导入生成 backups/ 且**保留本地 key 并保持 online**；report-v1 润色 867–1021ms `label=polished`。
  - 系统菜单 / 多 Provider Phase B：**11/11**。系统菜单 272×528 无裁切；编辑区回填 base/model/quality，key 留空；面板「测试」真实连通（341ms · OK）；错误 key 测试返回 `HTTP 401 · 鉴权失败…`（不崩溃）；新增坏 provider → 保存 → 测试失败 → 删除 → 恢复原 provider，隔离 settings key 完整；退出时留下未完成轮次 + 1 级提示。
  - 重启持久化：**4/4**。杀进程重启后 pet 点击打开黑板，恢复同一题面与 1 级提示（剩余 1/2）、方向/轮次/错因本/报告全部保留，无 JS 错误。
  - 首次运行 onboarding + 离线模式：**9/9**（修复 onboarding 被 `forge-view(round)` 覆盖后）。首启显示引导、3 个预设、默认 DeepSeek（`deepseek-flash` / `deepseek-v4-pro`）；错误 key 测试显示 401 且留在表单；真实 key 测试 `已连通 · 主模型 275ms · 质量模型 1236ms`；保存后进入在线入口且 `onboarding_done=true`；清除密钥 → 离线模式标签；离线 clarify 显示「离线草稿（未调用模型）」；离线提交显示「离线自评 · 未计入进度」；离线复盘显示「离线复盘（未调用模型）」。
  - 方向管理（隔离离线目录）：删除确认/取消/确认返回入口通过；离线重画地图成功（离线模板确定性相同，故「题面必须变化」的脚本断言不适用，无 JS 错误）。
  - 最终构建冒烟：**3/3**（level-2 提示最终文本 48 字、句末完整无「而不…」截断；最终 report-v1 润色 `polished=true`；无 JS 错误）。
- 真实 Win32 全局鼠标点击（`win32.ps1 -Action click`）本次会话返回 clicked=true 但未触发 pet 点击（board 仍隐藏）；改用 CDP 真实点击 pet 页面 `#stage` 可正常打开黑板窗口。本机 Win32 几何探针工作正常；合成 `mouse_event` 点击受会话/前台影响，未作为通过依据。托盘右键菜单、拖动 pet 等全局鼠标手势未自动验证（见遗留项）。

## 4. 实机发现并修复的 Bug / 粗糙点

1. **首启 onboarding 被启动事件覆盖（真机必修）**
   - 现象：首次运行打开黑板时，`open_board` 发出 `forge-view=round`，前端 `onView('round')` 忽略 `needs_onboarding=true` 直接 `get_round`，后端返回「还没有方向」，页面落到离线入口并记 `ui.error`；用户在真实窗口根本看不到首次引导。
   - 修复：`frontend/board.html` 中 `loadRound` 与 `onView('round')` 先检查/刷新 `needs_onboarding`，引导优先，且事件早于 state 加载时先等 `refreshState`。E2E 回归：`forge-view(round) during first run keeps onboarding`（238/238）。
2. **导入备份会悄悄抹掉本机 API key（数据安全）**
   - 现象：导出 zip 按要求脱敏（key 为空）；同机导入自己的备份时，导入的 settings 覆盖本地 provider 并把 key 清空，立即变成离线/「还没填密钥」，报告降级、面板测试失败。
   - 修复：`state::import_entries_with_outcome` 保留同 base_url 且同 id（或同模型）的本地 provider key；不同 base_url 绝不携带。更新原有两个测试预期，新增 `import_preserves_local_keys_only_for_same_endpoint`（同端点保留 / 改 id 保留 / 换端点不带走）。真机导入后 key 完整、report 润色恢复。
3. **导出默认路径异步返回覆盖用户已输入的自定义路径**
   - 现象：点击「导出全部」后 `default_export_path` 尚未返回时用户已开始输入，回调仍无条件写回默认 Downloads 路径并重绘，导致导出到错误位置。
   - 修复：`board.html` 回调增加 `if (!S.exportOpen || String(S.exportPath||'').trim()) return;`。E2E 回归：server 支持 `export_path_delay`，`typing a custom export path before the slow default resolves is NOT overwritten` + `export uses the user-typed path`（238/238）；真机实测保留自定义路径。
4. **真实模型的近似换皮变式漏检**
   - 现象：DeepSeek 变式把「在空棋盘上标出九个常见开局点…」改成「在黑盘上标出九个常见开局点，每个点写得清…」，字频相似度约 0.77 低于 0.78 阈值、答案键相同，被当作合法变式。
   - 修复：同答案键时叠加字符 bigram Dice 相似度阈值 0.58（`VARIANT_BIGRAM_THRESHOLD`），保留「不同答案/低相似度即合法变式」的既有用例；新增实机原对回归。仍重复时照旧强化重试 1 次后回退带标注本地兜底变式。
5. **report-v1 润色校验误杀「如实引用已有判定」**
   - 现象：真实模型润色写「第 1 轮判定为再练…」，命中 `validate_report_polish` 的禁用词「判定为再练」，整段润色被丢弃回退本地版（实机第 2 次 live 运行 40/42）。
   - 修复：禁用词只保留真正的改判/新判定断言（判定改为/改为过/改为再练/重新判定/改判为/你通过了/你已通过/本轮判为…）；允许如实引用已有轮次判定。回归：新增 factual citation 通过 + 改判断言拒绝用例；最终 live 与真机 report 均 `polished=true`。
6. **提示 80 字截断切在半句**
   - 现象：level-2 提示超 80 字时被硬切为「…注意打印应发生在每步完成之后，而不…」。
   - 修复：`clean_hint_text` 改为句末标点优先截断（无句末时在较靠后的逗号/顿号处截断加省略号，最后才硬截）；新增 `long_model_hint_cuts_at_sentence_not_mid_phrase` 单测。
7. **测试/验收隔离目录覆盖**：新增 `FORGE_DATA_DIR` / `SPARKY_DATA_DIR`（见第 1 节）。

## 5. 回归测试与命令

```sh
cd forge-app/src-tauri
cargo test --bin forge
# -> 94 passed; 0 failed; 2 ignored（deepseek_live_smoke / deepseek_live_validation）

# 真实 key（运行时由本机配置注入 FORGE_API_KEY，不落盘）
cargo test --bin forge deepseek_live_smoke -- --ignored --nocapture      # 1 passed, 3.25s
cargo test --bin forge deepseek_live_validation -- --ignored --nocapture # 1 passed, 42/42 checks, 29.41s

cd ..
node forge-app/e2e/run.js --no-window   # 238/238 passed
node forge-app/e2e/run.js               # app 运行中：245/245 passed（含真实 Win32 Layer 1）
```

真机 QA 脚本（CDP 连接真实 WebView2、隔离数据目录）与截图保存在本次临时目录，未提交；提交的验收资产为 `src/live_tests.rs`（ignored）与本记录 + 新增 E2E 回归用例。

## 6. 尚未验证 / 已知问题与内测优先 backlog

尚未验证：

- 仅覆盖两个领域（围棋、AI Agent）与少量轮次；未做长时间/多方向高频稳定性与并发操作压测。
- 真实模型只跑了 `deepseek-flash`（主/质量）与一次 `deepseek-v4-pro` 探测；未接入 OpenAI/Ollama 实机验证。
- 真实窗口交互通过 CDP + Win32 几何探针完成；Win32 全局鼠标合成点击打开 board 本次未生效（见第 3 节），托盘右键菜单、宠物拖动、窗口缩放拖拽、高 DPI/多显示器、键盘导航/无障碍未验证。
- 发布构建（`tauri build`/安装包/签名/CI）不在本轮范围，未验证。
- choice 控件：真实 AI Agent 两轮均生成 text；choice 本地 verifier 与优先判分通过真机构造控件 + 真实 LLM judge 验证，但真实模型在普通题目里很少主动选 choice。

内测优先 backlog（建议顺序）：

1. **P1 提示词与真实输出质量**：变式仍偶发近似换皮（`deepseek-flash`）；入门地图项偶发要求注册/下载软件等外部动作；judge 反馈偶发生硬/怪词；建议补提示词约束与真实模型回归样本集（保留本地兜底）。
2. **P1 错误展示打磨**：测试连接失败时把上游原始 JSON body 片段直接展示给用户（key 已被上游打码），建议只显示归类后的中文原因 + 简短状态码，避免长串英文 JSON 撑高菜单。
3. **P1 系统菜单状态新鲜度**：面板依赖 focus/visibility 重载；若面板已打开而其他窗口改了密钥/Provider，可能短暂显示旧状态，建议 show 时主动刷新。
4. **P2 质量模型默认与成本可见性**：onboarding 默认质量模型 `deepseek-v4-pro`（实测可用但延迟约 1.2s+），owner 配置用 `deepseek-flash`；建议在配置界面标注质量档延迟/费用差异，或提供一键同款。
5. **P2 复盘/报告文案**：模型润色校验仍是关键词启发式，后续如再误杀可考虑基于统计一致性校验；报告/日志复制与导出交互可再简化。
6. **P2 无障碍与窗口手势**：键盘可达性、焦点顺序、托盘菜单键盘操作、拖动/缩放边界体验在真机上补测。

## 7. 脱敏确认

- 新增/修改源码、测试、E2E 与本文档均无真实 key 明文；live 测试只从 `FORGE_API_KEY` 环境变量读取，失败路径也不打印请求头或密钥。
- 真机验收使用 `%TEMP%\sparky-qa-*` 隔离目录（复制旧 settings 仅用于迁移测试），结束时清除 QA 临时目录与临时导出文件；owner `%APPDATA%\com.forge.desktop\forge` 未被修改。
- 导出 zip、备份 zip、trace.jsonl、usage.json、日志 md、阶段复盘 md 均扫描确认不含 key；live 断言包含 `trace/usage/logs/settings-export never contain key`、`export zip redacts key`、`report file redacts key`。

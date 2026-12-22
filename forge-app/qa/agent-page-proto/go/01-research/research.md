# 围棋入门学习计划 · 调研笔记

- 调研时间：本轮通过 bash + curl 实测抓取（每条 `-m 20`，`head -c 2000` 截断）。
- 网络状态：**可用**（`network_used: true`，`fallback_to_model_knowledge: false`）。所有引用 URL 均为本次实际抓取到的页面。

## 来源 1：Wikipedia — Go (game)
URL: https://en.wikipedia.org/wiki/Go_(game)（通过 REST summary `https://en.wikipedia.org/api/rest_v1/page/summary/Go_(game)` 与 action=query extracts 抓取）
抓取说明：抓到完整 intro 与规则段落（JSON 纯文本）。

关键事实：
- 围棋（weiqi / baduk）是两人轮流在棋盘**交叉点**（points）上落子的抽象策略棋：黑先、白后，轮流下。
- 落子后**不能移动**，但被提的棋子会被拿走。
- **提子规则**：单颗或相连的一整块棋，当其所有**正交相邻点**都被对方棋子占据时，即被提掉（"captured when surrounded by the opponent's stones on all orthogonally adjacent points"）。
- **终局与计分**：双方都不想再下时结束；按围住的目/地 + 提子数 + 贴目（komi，补偿白棋后手）判定胜负；也可中盘认输（resignation）。
- **棋盘规格**：标准 19×19 = 361 个交叉点；初学者常用 **9×9** 或 13×13 棋盘。→ 本计划以 9 路棋盘为主要练习载体。

## 来源 2：Sensei's Library — Liberty（气）
URL: https://senseis.xmp.net/?Liberty
抓取说明：抓到页面正文前段（HTML 转文本）。

关键事实：
- 英文 "Liberty" 即中文**「气」(qi)**，字面意思为 "breath"（呼吸空间）：棋子需要"呼吸"，最后一个呼吸点被堵住，棋子即死。
- "number of liberties" 指一块棋所拥有的气（棋盘上的相邻空点）。
- 页面还区分了 internal/exclusive/eye/shared liberties（内气/独气/眼气/公气）等术语 —— 对完全新手无需展开，但"一块棋算总气、而不是单颗"这点直接来自"group of stones"的规则表述。

## 来源 3：Sensei's Library — Ko（打劫/劫规则）
URL: https://senseis.xmp.net/?Ko
抓取说明：抓到开头定义段与 "Ko and the ko rule" 段落片段。

关键事实：
- **劫（Ko）**：双方交替提掉对方**一颗**子会在同一局部反复**重现原局面**的情况；若无规则将可无限循环，无法终局。
- **劫规则**：提劫后，对方不能立即回提（须先在别处落子"找劫"后再回提）——页面原文 "Without a ko rule ... White could recapture ... reverting to the position"。
- 对新手只需要：识别劫形 + 知道"不能立刻回提"。

## 来源 4（尝试但失败）：British Go Association 规则页
URL 尝试：https://www.britgo.org/rules/ → 返回 **404**（标题 "Error: 404 | British Go Association"），未获取内容，**不采用**。

## 其他未抓取但基于模型知识的点（明确标注）
以下内容本次未从抓取页面直接获得，属于围棋通识（稳定、无争议），在 plan.json 中作为教学细节使用：
- 自杀禁着（suicide）：落子后自己的棋块无气且不提对方子 → 通常为禁着。
- 打吃（atari）：一块棋只剩 1 口气。
- 双真眼（two eyes）构成活棋：一块棋有两个互不相连的眼，对手无法同时填满两口气 → 活。单眼/无眼棋最终会被提。
- 9 路棋盘常见贴目约 5.5–7 目（中国规则黑贴 3¾ 子≈7.5 目；日韩规则 6.5 目）；本计划用"数地法"简化计分，不强调精确贴目。
- 计分实操：9×9 终局按"双方确认死子先提掉，再数空点+提子"的数目法；死子判定对新手较难，故计划中先用"确认的死活+数地"简化版。

## 对计划的映射
- 单元 1 直接用 9 路棋盘标气、数气（来源 2 + 来源 1 的提子定义）。
- 单元 2 提子、打吃与逃子（来源 1 + 来源 2）。
- 单元 3 禁着点：自杀与劫（来源 3 + 来源 1）。
- 单元 4 双真眼与基本死活（来源 1、2 推导 + 通识）。
- 单元 5 连接/切断与 9 路基本布局（来源 1 的 9×9 建议 + 通识）。
- 单元 6 9 路完整对局与终局计分（来源 1 的终局/计分/贴目）。

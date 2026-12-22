# Phase B 领域矩阵汇总（通用 ArtboardDoc + Validate/RenderCheck/Critic/Repair）

- 生成时间：2026-12-22T05:04:46.982Z
- 样本：8 个学习领域 + 1 个 owner 围棋固定夹具（共 9 条记录）；每条走真实 Rust 命令层 clarify→create_direction→get_round，并在真实 WebView2 渲染截图。
- 模型：真实 DeepSeek（生成 deepseek-flash，critic 质量档）；评审：deepseek-flash（temperature 0）。

## 头条数字

- **8 个领域中：judge overall_pass=true 4/8（50.0%）；overall_pass=false 4/8；至少命中一个失败标签 5/8；完全干净通过 3/8。**
- 控件分布（59 领域）：{"text":3,"regions":5}；强制关键词改棋盘 0 个；降级通用练习卡 0 条。
- Agent loop：validate=17 次，render_check=17 次，critic=18 次，repair=8 次；4 轮经修复后被接受；平均 attempts=1.89，repairs=0.89；平均 LLM 调用 5.44/轮，平均 tokens 20116.78/轮，平均轮耗时 13053ms。
- 渲染：render_check 通过 9/9，失败 0；look 含图 9/9；SVG 默认黑填充 path 0；布局溢出 0。
- 棋盘：1 个 board 控件，棋子类型共 2 种，渲染白子 12 / 黑子 9；提供双方切换按钮 0 个；可落子方切换满足 0。
- 其它通用原语：regions=5，canvas=0，speak=0，order=0，table=0，choice=0，text/code=3。

## 失败簇（按 judge primary_cluster / 多标签 issues，59 领域）

| 簇 | 主因数 | 多标签命中数 |
|---|---:|---:|
| none | 3 | 0 |
| content_wrong | 2 | 2 |
| other | 1 | 1 |
| control_mismatch | 1 | 2 |
| content_mismatch | 1 | 4 |

### 多标签 issues 计数（59 领域）

- content_mismatch: 4
- content_wrong: 2
- control_mismatch: 2
- answer_leakage: 2
- other: 1
- broken_layout: 1
- malformed_ui: 1
- trivial: 1

### 平均分（1-5，59 领域）

{"visual":3.5,"content":2.88,"control_fit":3.5,"leakage_triviality":3.63,"layout":4}

### 按类别

| 类别 | 领域数 | pass | fail | 任一失败标签 | 控件分布 |
|---|---:|---:|---:|---:|---|
| stem | 3 | 2 | 1 | 2 | {"text":2,"regions":1} |
| business | 1 | 1 | 0 | 0 | {"text":1} |
| humanities | 1 | 0 | 1 | 1 | {"regions":1} |
| arts | 3 | 1 | 2 | 2 | {"regions":3} |

## 全部领域明细

| id | 领域 | 类别 | 控件 | judge | 主簇 | issues | 理由（截断） | 截图 |
|---|---|---|---|---|---|---|---|---|
| junior-math | 初中数学 | stem | text | PASS | other | other | 四个数卡片清晰、无黑块，文本作答可完成；但callout中LaTeX未渲染成公式，显示为\frac{1}{a}原文，且题目偏简单。 | screenshots/junior-math.png |
| mechanics | 物理力学 | stem | regions | FAIL | content_wrong | content_wrong, content_mismatch | F₅从底面向上指入物块应为支持力却未入答案键，F₂、F₆背离物块是反作用力却入键，F₄与绳线重合无法区分，答案键与图形规则矛盾。 | screenshots/mechanics.png |
| algorithms | 算法与数据结构 | stem | text | PASS | none |  | SVG 正确呈现嵌套循环与翻倍循环代码，无黑块溢出；题目要求写大O，文本框可作答，答案键 O(n^2) 正确且未在题面泄露。 | screenshots/algorithms.png |
| negotiation | 谈判 | business | text | PASS | none |  | 案例SVG双栏清晰呈现甲乙立场与数据，文本框可作答；示例表与案例信息接近答案要点，略有提示性但非直接泄漏。 | screenshots/negotiation.png |
| philosophy | 哲学 | humanities | regions | FAIL | control_mismatch | control_mismatch, content_mismatch, answer_leakage, broken_layout, malformed_ui | r5与r4重叠且覆盖结论句，r6/r7落在前提正文成无意义干扰；提示逐字列出“如果…那么/但是/所以”且图例标“结论/连接词”，答案可对号入座；regions全… | screenshots/philosophy.png |
| piano-theory | 钢琴乐理 | arts | regions | FAIL | content_mismatch | content_mismatch, control_mismatch, trivial, answer_leakage | 键盘图与regions仅标“白键1–7”，无C起始音标注，无法确定哪个键是C；answer_key为全部7个白键，全选即对，题目不可解且琐碎。 | screenshots/piano-theory.png |
| color-theory | 色彩理论 | arts | regions | PASS | none |  | 色相环10色块与三原色示意一致，regions可多选3个，渲染无黑块溢出；但环上仅10色却标“12色相”，且三原色示意直接给出红黄蓝，略降低难度。 | screenshots/color-theory.png |
| film-language | 电影镜头语言 | arts | regions | FAIL | content_wrong | content_wrong, content_mismatch | 六格人形均为矩形+圆头无腿脚，按表格“全景=全身完整入画”无任何一格成立，答案键B/E无依据；C/E/F图形几乎相同，景别梯度不成立。 | screenshots/film-language.png |

owner 围棋固定夹具（go-owner-fixture）：PASS / none / 19路木纹棋盘、黑白棋子与星位正确，红圈标出3x3黑块，6个气点答案键与题面一致；mark模式可点选6点，渲染无黑块溢出。题面直接给出“共6个”略降低难度。

## Phase A → Phase B 对比（59 领域）

| 指标 | Phase A | Phase B |
|---|---:|---:|
| overall_pass | 15/59 | 4/8 |
| 平均视觉 visual | 2.19 | 3.5 |
| 平均内容 content | 3.07 | 2.88 |
| 平均控件 control_fit | 2.1 | 3.5 |
| 平均泄漏 leakage | 3.34 | 3.63 |
| 主簇 control_mismatch | 36 | 1 |
| 主簇 content_mismatch | 4 | 1 |
| 主簇 content_wrong | 4 | 2 |
| 主簇 rendering_broken | 1 | 0 |
| 主簇 visual_needed_but_text | 0 | 0 |
| 主簇 answer_leakage | 0 | 0 |
| 主簇 malformed_ui | 0 | 0 |
| 主簇 broken_layout | 0 | 0 |
| 主簇 look_task_mismatch | 0 | 0 |

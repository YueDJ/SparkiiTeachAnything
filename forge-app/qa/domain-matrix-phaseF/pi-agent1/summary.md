# Phase B 领域矩阵汇总（通用 ArtboardDoc + Validate/RenderCheck/Critic/Repair）

- 生成时间：2026-12-22T08:37:34.068Z
- 样本：8 个学习领域 + 1 个 owner 围棋固定夹具（共 9 条记录）；每条走真实 Rust 命令层 clarify→create_direction→get_round，并在真实 WebView2 渲染截图。
- 模型：真实 DeepSeek（生成 deepseek-flash，critic 质量档）；评审：deepseek-flash（temperature 0）。

## 头条数字

- **8 个领域中：judge overall_pass=true 4/8（50.0%）；overall_pass=false 4/8；至少命中一个失败标签 5/8；完全干净通过 3/8。**
- 控件分布（59 领域）：{"regions":5,"choice":1,"table":1,"match":1}；强制关键词改棋盘 0 个；降级通用练习卡 0 条。
- Agent loop：validate=9 次，render_check=9 次，critic=0 次，repair=0 次；0 轮经修复后被接受；平均 attempts=1，repairs=0；平均 LLM 调用 0/轮，平均 tokens 0/轮，平均轮耗时 19526.22ms。
- 渲染：render_check 通过 9/9，失败 0；look 含图 7/9；SVG 默认黑填充 path 0；布局溢出 0。
- 棋盘：1 个 board 控件，棋子类型共 3 种，渲染白子 0 / 黑子 4；提供双方切换按钮 0 个；可落子方切换满足 0。
- 其它通用原语：regions=5，canvas=0，speak=0，order=0，table=1，choice=1，text/code=0。

## 失败簇（按 judge primary_cluster / 多标签 issues，59 领域）

| 簇 | 主因数 | 多标签命中数 |
|---|---:|---:|
| none | 3 | 0 |
| content_mismatch | 2 | 4 |
| content_wrong | 2 | 2 |
| control_mismatch | 1 | 2 |

### 多标签 issues 计数（59 领域）

- content_mismatch: 4
- control_mismatch: 2
- trivial: 2
- content_wrong: 2
- other: 2

### 平均分（1-5，59 领域）

{"visual":3.38,"content":3.13,"control_fit":3.63,"leakage_triviality":3.88,"layout":4}

### 按类别

| 类别 | 领域数 | pass | fail | 任一失败标签 | 控件分布 |
|---|---:|---:|---:|---:|---|
| business | 1 | 1 | 0 | 0 | {"regions":1} |
| humanities | 1 | 0 | 1 | 1 | {"choice":1} |
| stem | 3 | 3 | 0 | 1 | {"table":1,"regions":2} |
| arts | 3 | 0 | 3 | 3 | {"match":1,"regions":2} |

## 全部领域明细

| id | 领域 | 类别 | 控件 | judge | 主簇 | issues | 理由（截断） | 截图 |
|---|---|---|---|---|---|---|---|---|
| negotiation | 谈判 | business | regions | PASS | none |  | 区域图清晰区分我方/对方条件与共同目标痛点，6个可点区域与多选3项交互匹配；提示句略降低难度但未直接给答案，渲染无溢出。 | screenshots/negotiation.png |
| philosophy | 哲学 | humanities | choice | FAIL | content_mismatch | content_mismatch, control_mismatch, trivial | 题面要求判断五句推论，但content只给三条前提，五句推论内容完全缺失，选项只有“推论1-5”空标签，无法作答；answer_key“推论3”无依据。 | screenshots/philosophy.png |
| algorithms | 算法与数据结构 | stem | table | PASS | none |  | 数组[5,2,8,3,1]第一趟交换确为(0,1)(2,3)(3,4)，答案键正确；表格3个输入框可作答，无泄漏、无渲染问题。 | screenshots/algorithms.png |
| film-language | 电影镜头语言 | arts | match | FAIL | content_wrong | content_wrong, other | 图4画的是中景人物（头肩+上身），却标为特写；图5大特写画成整张脸，图6俯拍只是横条无俯视感，示例图与答案键不符。 | screenshots/film-language.png |
| piano-theory | 钢琴乐理 | arts | regions | FAIL | content_wrong | content_wrong, content_mismatch, other | 高音谱表缺G谱号，且无下加一线；中央C应在下加一线，图中r1符头在第五线(cy190)而非下加一线，答案键r1错误；题面称带下加线但图无。 | screenshots/piano-theory.png |
| color-theory | 色彩理论 | arts | regions | FAIL | control_mismatch | control_mismatch, content_mismatch | 色相环12扇区但仅10个矩形热区，s1/s5/s9对应黄/红/蓝，热区与扇区错位且缺2个；题面要求圈出色相，控件只能点编号矩形，无法真正圈选。 | screenshots/color-theory.png |
| junior-math | 初中数学 | stem | regions | PASS | content_mismatch | content_mismatch, trivial | 数轴与5个可点区域正确，但goal要求解一元一次方程应用题，本题仅圈负数，目标与题目不匹配且过于简单；数轴重复渲染两次。 | screenshots/junior-math.png |
| mechanics | 物理力学 | stem | regions | PASS | none |  | 斜面、物块与三色力箭头绘制正确，5个可点区域与多选2项交互匹配；仅r5区域落在空白处、箭头无文字标注，略有歧义。 | screenshots/mechanics.png |

owner 围棋固定夹具（go-owner-fixture）：PASS / other / 9路棋盘黑白棋子与气点标记正确，答案键(3,5)(6,5)(5,3)(5,6)与盘面一致；但design.goal写19路与9路棋盘不符，且渲染观测board_rendered_white=0与4枚白子矛盾。

## Phase A → Phase B 对比（59 领域）

| 指标 | Phase A | Phase B |
|---|---:|---:|
| overall_pass | 15/59 | 4/8 |
| 平均视觉 visual | 2.19 | 3.38 |
| 平均内容 content | 3.07 | 3.13 |
| 平均控件 control_fit | 2.1 | 3.63 |
| 平均泄漏 leakage | 3.34 | 3.88 |
| 主簇 control_mismatch | 36 | 1 |
| 主簇 content_mismatch | 4 | 2 |
| 主簇 content_wrong | 4 | 2 |
| 主簇 rendering_broken | 1 | 0 |
| 主簇 visual_needed_but_text | 0 | 0 |
| 主簇 answer_leakage | 0 | 0 |
| 主簇 malformed_ui | 0 | 0 |
| 主簇 broken_layout | 0 | 0 |
| 主簇 look_task_mismatch | 0 | 0 |

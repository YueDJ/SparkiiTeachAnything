# Phase B 领域矩阵汇总（通用 ArtboardDoc + Validate/RenderCheck/Critic/Repair）

- 生成时间：2026-12-22T05:30:51.694Z
- 样本：8 个学习领域 + 1 个 owner 围棋固定夹具（共 9 条记录）；每条走真实 Rust 命令层 clarify→create_direction→get_round，并在真实 WebView2 渲染截图。
- 模型：真实 DeepSeek（生成 deepseek-flash，critic 质量档）；评审：deepseek-flash（temperature 0）。

## 头条数字

- **8 个领域中：judge overall_pass=true 2/8（25.0%）；overall_pass=false 6/8；至少命中一个失败标签 7/8；完全干净通过 1/8。**
- 控件分布（59 领域）：{"regions":6,"order":1,"match":1}；强制关键词改棋盘 0 个；降级通用练习卡 0 条。
- Agent loop：validate=29 次，render_check=29 次，critic=4 次，repair=0 次；0 轮经修复后被接受；平均 attempts=4.44，repairs=0；平均 LLM 调用 6.67/轮，平均 tokens 30037.67/轮，平均轮耗时 14634.22ms。
- 渲染：render_check 通过 9/9，失败 0；look 含图 9/9；SVG 默认黑填充 path 24；布局溢出 0。
- 棋盘：1 个 board 控件，棋子类型共 2 种，渲染白子 18 / 黑子 18；提供双方切换按钮 0 个；可落子方切换满足 0。
- 其它通用原语：regions=6，canvas=0，speak=0，order=1，table=0，choice=0，text/code=0。

## 失败簇（按 judge primary_cluster / 多标签 issues，59 领域）

| 簇 | 主因数 | 多标签命中数 |
|---|---:|---:|
| content_mismatch | 3 | 5 |
| answer_leakage | 1 | 1 |
| control_mismatch | 1 | 3 |
| none | 1 | 0 |
| other | 1 | 3 |
| content_wrong | 1 | 1 |

### 多标签 issues 计数（59 领域）

- content_mismatch: 5
- trivial: 3
- control_mismatch: 3
- other: 3
- answer_leakage: 1
- content_wrong: 1
- visual_needed_but_text: 1

### 平均分（1-5，59 领域）

{"visual":3.25,"content":2.88,"control_fit":3,"leakage_triviality":3.38,"layout":4}

### 按类别

| 类别 | 领域数 | pass | fail | 任一失败标签 | 控件分布 |
|---|---:|---:|---:|---:|---|
| stem | 3 | 0 | 3 | 3 | {"regions":2,"order":1} |
| business | 1 | 0 | 1 | 1 | {"regions":1} |
| humanities | 1 | 1 | 0 | 0 | {"regions":1} |
| arts | 3 | 1 | 2 | 3 | {"regions":2,"match":1} |

## 全部领域明细

| id | 领域 | 类别 | 控件 | judge | 主簇 | issues | 理由（截断） | 截图 |
|---|---|---|---|---|---|---|---|---|
| junior-math | 初中数学 | stem | regions | FAIL | content_mismatch | content_mismatch, trivial | 数轴与9个可点区域渲染正常，但callout直接说“0左侧是负数”且示意图标出负数/正数，题目近乎对号入座；goal写解一元一次方程应用题，与本题圈负数不符。 | screenshots/junior-math.png |
| mechanics | 物理力学 | stem | regions | FAIL | content_mismatch | content_mismatch, control_mismatch, other | 图中只有物块和斜面，没有任何力箭头；四个区域只是物块四角，无法“圈出重力与支持力”，答案r3/r4无物理依据，且validation报答案重复/泄漏未修复。 | screenshots/mechanics.png |
| algorithms | 算法与数据结构 | stem | order | FAIL | answer_leakage | answer_leakage, trivial, other | order 选项文本直接写出每步交换结果与数组状态，按顺序点击即可照抄，答案完全暴露；board 宽高校验报错但渲染正常。 | screenshots/algorithms.png |
| negotiation | 谈判 | business | regions | FAIL | control_mismatch | control_mismatch, content_mismatch | task要求“给每个筹码标出愿意让出的条件”，但interaction仅regions多选3项，无输入条件控件；且answer_key A/C/D与conten… | screenshots/negotiation.png |
| philosophy | 哲学 | humanities | regions | PASS | none |  | 四个选项框内已无判定性注释，B为唯一与P2冲突项，regions可点选且渲染无黑块；仅选项A与P1重复略显冗余。 | screenshots/philosophy.png |
| piano-theory | 钢琴乐理 | arts | regions | PASS | other | other | 谱表线/间与下加一线位置正确，r6对应下加一线即C4，8个可点区域可用；但缺高音谱号，且r6/r7/r8同y=212重叠，r7/r8无对应谱位，易误选。 | screenshots/piano-theory.png |
| color-theory | 色彩理论 | arts | regions | FAIL | content_wrong | content_wrong, content_mismatch | 色相环12扇区已填色，但答案键h12/h3/h8对应红/黄/蓝位置与图中色块不符（h3为黄、h8为蓝紫），且regions圆圈与扇区错位，用户按颜色选会被判错。 | screenshots/color-theory.png |
| film-language | 电影镜头语言 | arts | match | FAIL | content_mismatch | content_mismatch, control_mismatch, visual_needed_but_text, trivial | 题面要求给6个镜头分类，但content只有景别定义表和4格人物大小示意，没有A-F六个镜头画面；match左侧只有字母A-F，学生无从判断，且SVG仅4格与五… | screenshots/film-language.png |

owner 围棋固定夹具（go-owner-fixture）：FAIL / content_mismatch / 棋盘为19路且goal写19路，与9路目标不符；题问“气数为1的空点”，但answer_key(2,3)(3,2)(4,2)是黑棋块的气而非空点，且黑块实际气为(2,3)(3,2)(4,2)(5,3)(6,4)(7,5)(8,6)(9,7)(9,8)(9,9)等，答案错误。

## Phase A → Phase B 对比（59 领域）

| 指标 | Phase A | Phase B |
|---|---:|---:|
| overall_pass | 15/59 | 2/8 |
| 平均视觉 visual | 2.19 | 3.25 |
| 平均内容 content | 3.07 | 2.88 |
| 平均控件 control_fit | 2.1 | 3 |
| 平均泄漏 leakage | 3.34 | 3.38 |
| 主簇 control_mismatch | 36 | 1 |
| 主簇 content_mismatch | 4 | 3 |
| 主簇 content_wrong | 4 | 1 |
| 主簇 rendering_broken | 1 | 0 |
| 主簇 visual_needed_but_text | 0 | 0 |
| 主簇 answer_leakage | 0 | 1 |
| 主簇 malformed_ui | 0 | 0 |
| 主簇 broken_layout | 0 | 0 |
| 主簇 look_task_mismatch | 0 | 0 |

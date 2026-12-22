# Phase B 领域矩阵汇总（通用 ArtboardDoc + Validate/RenderCheck/Critic/Repair）

- 生成时间：2026-12-22T05:12:52.455Z
- 样本：8 个学习领域 + 1 个 owner 围棋固定夹具（共 9 条记录）；每条走真实 Rust 命令层 clarify→create_direction→get_round，并在真实 WebView2 渲染截图。
- 模型：真实 DeepSeek（生成 deepseek-flash，critic 质量档）；评审：deepseek-flash（temperature 0）。

## 头条数字

- **8 个领域中：judge overall_pass=true 5/8（62.5%）；overall_pass=false 3/8；至少命中一个失败标签 3/8；完全干净通过 5/8。**
- 控件分布（59 领域）：{"text":4,"canvas":1,"regions":2,"match":1}；强制关键词改棋盘 0 个；降级通用练习卡 1 条。
- Agent loop：validate=18 次，render_check=18 次，critic=16 次，repair=9 次；5 轮经修复后被接受；平均 attempts=2，repairs=1；平均 LLM 调用 5.33/轮，平均 tokens 19261.44/轮，平均轮耗时 12472ms。
- 渲染：render_check 通过 9/9，失败 0；look 含图 6/9；SVG 默认黑填充 path 0；布局溢出 0。
- 棋盘：1 个 board 控件，棋子类型共 2 种，渲染白子 25 / 黑子 9；提供双方切换按钮 0 个；可落子方切换满足 0。
- 其它通用原语：regions=2，canvas=1，speak=0，order=0，table=0，choice=0，text/code=4。

## 失败簇（按 judge primary_cluster / 多标签 issues，59 领域）

| 簇 | 主因数 | 多标签命中数 |
|---|---:|---:|
| none | 5 | 0 |
| content_wrong | 2 | 2 |
| content_mismatch | 1 | 3 |

### 多标签 issues 计数（59 领域）

- content_mismatch: 3
- visual_needed_but_text: 2
- control_mismatch: 2
- content_wrong: 2
- other: 1

### 平均分（1-5，59 领域）

{"visual":3.25,"content":3,"control_fit":3.5,"leakage_triviality":4.38,"layout":4.25}

### 按类别

| 类别 | 领域数 | pass | fail | 任一失败标签 | 控件分布 |
|---|---:|---:|---:|---:|---|
| stem | 3 | 3 | 0 | 0 | {"text":2,"canvas":1} |
| business | 1 | 1 | 0 | 0 | {"text":1} |
| humanities | 1 | 0 | 1 | 1 | {"text":1} |
| arts | 3 | 1 | 2 | 2 | {"regions":2,"match":1} |

## 全部领域明细

| id | 领域 | 类别 | 控件 | judge | 主簇 | issues | 理由（截断） | 截图 |
|---|---|---|---|---|---|---|---|---|
| junior-math | 初中数学 | stem | text | PASS | none |  | 方程题用文本作答合适，两条callout提示去分母与验算，无答案泄漏，渲染无溢出，答案键计算正确。 | screenshots/junior-math.png |
| mechanics | 物理力学 | stem | canvas | PASS | none |  | 场景正确画出粗糙地面、木块A与向右拉力F=20N，画板含箭头/文字工具可完成受力图；示例SVG无黑块，无答案泄漏，仅示例图略简。 | screenshots/mechanics.png |
| algorithms | 算法与数据结构 | stem | text | PASS | none |  | 代码追踪题用文本作答合适，代码与答案键一致（3、5、7、12，3次）；仅代码缩进在渲染中丢失，属小瑕疵。 | screenshots/algorithms.png |
| negotiation | 谈判 | business | text | PASS | none |  | 简报三议题数据完整、底线与目标一致，SVG 卡片与填写区渲染干净无黑块，文本框可作答；仅填写区为静态虚线而非真实输入框，略弱。 | screenshots/negotiation.png |
| philosophy | 哲学 | humanities | text(fallback) | FAIL | content_mismatch | content_mismatch, visual_needed_but_text, control_mismatch, other | 降级为通用练习卡，未给出任何三段论材料，题面要求“排成前提与结论”却只有空白文本框，无法作答；SVG因NaN被弃用。 | screenshots/philosophy.png |
| piano-theory | 钢琴乐理 | arts | regions | FAIL | content_wrong | content_wrong, content_mismatch | 谱线y=110/130/150/170/190，n1在y=210为中央C正确，但n4在y=140为第四间E非C，answer_key[n1,n4]错误；六音中仅… | screenshots/piano-theory.png |
| color-theory | 色彩理论 | arts | regions | FAIL | content_wrong | content_wrong, content_mismatch, control_mismatch, visual_needed_but_text | 色相环12个区域只有0°–330°角度标签，无任何颜色填充或色名，用户无法辨认红黄蓝；answer_key为h0/h2/h6（0°/60°/180°）间隔60/… | screenshots/color-theory.png |
| film-language | 电影镜头语言 | arts | match | PASS | none |  | SVG 图例与三张缩略图清晰，match 控件可完成分类；镜头3人物膝部以上入画，answer_key 标“中景”与图例一致，无泄漏，渲染无黑块。 | screenshots/film-language.png |

owner 围棋固定夹具（go-owner-fixture）：FAIL / content_wrong / 三块黑棋气数均为8，无1气块，题面无解；answer_key的(5,2)(12,12)与黑块不相邻且与棋子重叠，requiredCount=2矛盾。

## Phase A → Phase B 对比（59 领域）

| 指标 | Phase A | Phase B |
|---|---:|---:|
| overall_pass | 15/59 | 5/8 |
| 平均视觉 visual | 2.19 | 3.25 |
| 平均内容 content | 3.07 | 3 |
| 平均控件 control_fit | 2.1 | 3.5 |
| 平均泄漏 leakage | 3.34 | 4.38 |
| 主簇 control_mismatch | 36 | 0 |
| 主簇 content_mismatch | 4 | 1 |
| 主簇 content_wrong | 4 | 2 |
| 主簇 rendering_broken | 1 | 0 |
| 主簇 visual_needed_but_text | 0 | 0 |
| 主簇 answer_leakage | 0 | 0 |
| 主簇 malformed_ui | 0 | 0 |
| 主簇 broken_layout | 0 | 0 |
| 主簇 look_task_mismatch | 0 | 0 |

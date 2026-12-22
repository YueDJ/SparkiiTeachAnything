# Phase B 领域矩阵汇总（通用 ArtboardDoc + Validate/RenderCheck/Critic/Repair）

- 生成时间：2026-12-21T20:03:40.662Z
- 样本：59 个学习领域 + 1 个 owner 围棋固定夹具（共 60 条记录）；每条走真实 Rust 命令层 clarify→create_direction→get_round，并在真实 WebView2 渲染截图。
- 模型：真实 DeepSeek（生成 deepseek-flash，critic 质量档）；评审：deepseek-v4-pro（temperature 0）。

## 头条数字

- **59 个领域中：judge overall_pass=true 42/59（71.2%）；overall_pass=false 17/59；至少命中一个失败标签 18/59；完全干净通过 41/59。**
- 控件分布（59 领域）：{"board":7,"regions":25,"text":15,"speak":1,"table":4,"match":1,"code":3,"order":3}；强制关键词改棋盘 0 个；降级通用练习卡 1 条。
- Agent loop：validate=82 次，render_check=82 次，critic=63 次，repair=24 次；19 轮经修复后被接受；平均 attempts=1.4，repairs=0.4；平均 LLM 调用 4.17/轮，平均 tokens 13176.15/轮，平均轮耗时 12755.38ms。
- 渲染：render_check 通过 60/60，失败 0；look 含图 45/60；SVG 默认黑填充 path 0；布局溢出 0。
- 棋盘：8 个 board 控件，棋子类型共 27 种，渲染白子 58 / 黑子 25；提供双方切换按钮 1 个；可落子方切换满足 0。
- 其它通用原语：regions=25，canvas=0，speak=1，order=3，table=4，choice=0，text/code=18。

## 失败簇（按 judge primary_cluster / 多标签 issues，59 领域）

| 簇 | 主因数 | 多标签命中数 |
|---|---:|---:|
| none | 41 | 0 |
| content_mismatch | 10 | 13 |
| control_mismatch | 4 | 10 |
| answer_leakage | 4 | 7 |

### 多标签 issues 计数（59 领域）

- content_mismatch: 13
- control_mismatch: 10
- answer_leakage: 7
- visual_needed_but_text: 3
- trivial: 2
- content_wrong: 2

### 平均分（1-5，59 领域）

{"visual":3.81,"content":4.15,"control_fit":4.25,"leakage_triviality":4.22,"layout":4.69}

### 按类别

| 类别 | 领域数 | pass | fail | 任一失败标签 | 控件分布 |
|---|---:|---:|---:|---:|---|
| board | 6 | 6 | 0 | 0 | {"board":6} |
| language | 8 | 7 | 1 | 1 | {"regions":4,"text":3,"speak":1} |
| stem | 18 | 13 | 5 | 5 | {"board":1,"text":5,"regions":5,"table":3,"match":1,"code":3} |
| business | 6 | 4 | 2 | 3 | {"text":4,"regions":2} |
| humanities | 8 | 5 | 3 | 3 | {"regions":3,"text":3,"order":2} |
| arts | 8 | 3 | 5 | 5 | {"regions":7,"order":1} |
| life | 5 | 4 | 1 | 1 | {"regions":4,"table":1} |

## 全部领域明细

| id | 领域 | 类别 | 控件 | judge | 主簇 | issues | 理由（截断） | 截图 |
|---|---|---|---|---|---|---|---|---|
| go | 围棋 | board | board | PASS | none |  | 19路围棋棋盘、黑白棋子、星位、坐标均正确；mark模式可点击交叉点标出无气棋块，答案点与预置棋子不重叠，渲染无黑块或溢出。 | screenshots/go.png |
| xiangqi | 中国象棋 | board | board | PASS | none |  | 棋盘为9×10交叉点，河界标签位置正确，棋子颜色区分红黑，渲染无黑块或溢出，交互可点击标记18个河界交叉点，内容与任务一致。 | screenshots/xiangqi.png |
| chess | 国际象棋 | board | board | PASS | none |  | 8×8棋盘渲染为深浅交替格，无黑块或破损；任务要求点选32个深色格，交互为mark模式且可点击64格，答案键坐标正确，无泄漏。 | screenshots/chess.png |
| gomoku | 五子棋 | board | board | PASS | none |  | 15路木纹棋盘、交叉点落子、天元星位均正确，mark模式圈选与任务一致，无答案泄漏，渲染无黑块或溢出。 | screenshots/gomoku.png |
| checkers | 跳棋 | board | board | PASS | none |  | 10×10棋盘渲染为深浅交替格，深色格坐标与标准国际跳棋一致；mark模式可点击全部50个深色格，无答案泄漏或渲染问题。 | screenshots/checkers.png |
| shogi | 日本将棋 | board | board | PASS | none |  | 9×9将棋盘、双方棋子类型与颜色区分正确，初始阵型坐标与文字说明一致；交互支持选边和落子，渲染无黑块或溢出。 | screenshots/shogi.png |
| english-grammar | 英语语法 | language | regions | PASS | none |  | 英语词性圈选任务，regions 控件与题目匹配，26 个词均可点击，答案键正确且未在学生界面泄漏。callout 和表格提供有效提示，无渲染破损。 | screenshots/english-grammar.png |
| german-reading | 德语读写 | language | text | PASS | none |  | 规则卡SVG渲染正常，无黑块或溢出；六条规则与任务对应，文本框可完成写作；但reference_answer照抄规则卡示例词，与rubric'不照抄'矛盾，属轻… | screenshots/german-reading.png |
| japanese-kana | 日语五十音 | language | text | PASS | none |  | 五十音图SVG线框清晰无黑块，あ行留空配合文本输入框，内容正确且未泄露答案，控件与默写任务匹配。 | screenshots/japanese-kana.png |
| french-pronunciation | 法语发音 | language | regions | PASS | none |  | 音标图清晰展示5个鼻元音与5个普通元音，区域可点击且答案键正确，无泄漏或渲染问题。 | screenshots/french-pronunciation.png |
| spanish | 西班牙语 | language | text | PASS | none |  | SVG展示B/C/G/H/Ñ五个字母，颜色区分清晰，无默认黑块；文字输入控件与写出读音的任务匹配；答案键未在学生界面泄露。 | screenshots/spanish.png |
| chinese-writing | 中文写作 | language | regions | PASS | none |  | 范文与中心句知识正确，区域选择控件与圈出任务匹配，渲染干净无黑块或溢出，答案键未在学生界面泄露。 | screenshots/chinese-writing.png |
| korean-pronunciation | 韩语发音 | language | regions | PASS | none |  | 韩文字母表以24个可点击区域呈现，元音10个位置与答案键一致；callout和表格内容正确，无答案泄漏，渲染无黑块或溢出，控件匹配点选任务。 | screenshots/korean-pronunciation.png |
| english-speaking | 英语口语 | language | speak | FAIL | control_mismatch | control_mismatch, content_mismatch | 地图项为“点出单词中的目标音素”，但控件是speak朗读，无点击/选择目标音素的交互；task说6个单词实际只给4个，且material与task数量不一致。 | screenshots/english-speaking.png |
| junior-math | 初中数学 | stem | board | FAIL | control_mismatch | control_mismatch, content_mismatch, visual_needed_but_text | 数轴被画成15×3的围棋网格，刻度标签间距不统一（-3到-1为2格，-1到0为1格），-1.5和3.5无法落在正确刻度上；answer_key坐标(5,1)对应… | screenshots/junior-math.png |
| linear-algebra | 线性代数 | stem | text | PASS | none |  | 矩阵与向量用蓝方块/红圆点分色展示，数值与位置正确，无默认黑填充；文本输入可完成计算题，无答案泄漏。 | screenshots/linear-algebra.png |
| probability | 概率统计 | stem | regions | PASS | none |  | 三组分布卡片清晰展示正态、二项、指数分布，B组二项分布取值0,1,…,n为离散型，区域点击交互与答案键一致，无泄漏或渲染问题。 | screenshots/probability.png |
| mechanics | 物理力学 | stem | table | FAIL | content_mismatch | content_mismatch, control_mismatch | 题目要求填写“四个已知量”并写出位移表达式，但表格仅提供三个物理量（初速度、加速度、时间）的符号/单位/是否已知，缺少位移x的填写行，且无表达式输入控件，任务与… | screenshots/mechanics.png |
| electromagnetism | 电磁学 | stem | regions | FAIL | control_mismatch | control_mismatch | 任务要求点出方向箭头并判断吸引/排斥，但控件只有单选区域，无法提交“吸引/排斥”判断，缺少第二问的作答控件。 | screenshots/electromagnetism.png |
| chemistry-equation | 化学方程式 | stem | table | PASS | none |  | 表格填写元素符号的控件与任务匹配，内容正确，无答案泄漏，渲染正常。 | screenshots/chemistry-equation.png |
| electronic-circuit | 电子电路 | stem | regions | FAIL | content_mismatch | content_mismatch, control_mismatch | 地图项要求“圈出色环对应数字”，但task只让圈前三个色环，未要求写出数字；callout提示“对照上表写出数字”但无上表且交互为regions，无法写数字。 | screenshots/electronic-circuit.png |
| digital-logic | 数字逻辑 | stem | text | PASS | none |  | 真值表以markdown表格完整呈现，Y=1行与答案键一致；文本输入适合写出表达式，无泄漏或渲染问题。 | screenshots/digital-logic.png |
| signals-systems | 信号与系统 | stem | text | PASS | none |  | 内容正确，冲激响应定义式与零状态条件表述准确；SVG冲激示意无默认黑块，渲染干净；文本作答控件与写出定义式的任务匹配，无答案泄漏。 | screenshots/signals-systems.png |
| algorithms | 算法与数据结构 | stem | text(fallback) | FAIL | content_mismatch | content_mismatch, visual_needed_but_text, control_mismatch | 题目要求写出数组查找返回规则，但内容降级为通用练习卡，未提供任何数组查找的具体材料或代码上下文，只有泛泛的作答提示；text控件无法验证代码或返回规则，属于内容… | screenshots/algorithms.png |
| networking | 计算机网络 | stem | match | PASS | none |  | 五层协议栈SVG分层清晰、颜色区分合理，无默认黑色填充块；匹配控件与任务一致，答案键正确且未在学生可见内容中泄漏。 | screenshots/networking.png |
| operating-system | 操作系统 | stem | table | PASS | none |  | 内容提供了三个PTE十六进制原始值，表格填写控件与任务匹配，无答案泄漏，渲染正常。 | screenshots/operating-system.png |
| sql | 数据库SQL | stem | regions | PASS | none |  | 表设计图渲染干净，regions 可点击且与 task 一致；主键字段 order_id 未在图中标注 PRIMARY KEY，但 callout 提示了主键概… | screenshots/sql.png |
| python | Python | stem | code | PASS | none |  | Python类型判断用代码框合适，SVG变量示例清晰无黑块，内容与任务一致，无答案泄漏。 | screenshots/python.png |
| rust | Rust | stem | code | PASS | none |  | Rust 编程题用代码编辑器控件合适，内容正确且无答案泄漏，渲染干净无 SVG 黑块或布局问题。 | screenshots/rust.png |
| machine-learning | 机器学习 | stem | code | PASS | none |  | 内容正确，代码交互匹配任务，SVG展示CSV示例数据无黑块，渲染正常。 | screenshots/machine-learning.png |
| cryptography | 密码学 | stem | regions | PASS | none |  | 三张密码卡片视觉清晰，Caesar/Vigenère/AES分类正确，regions可点击圈选且答案键匹配，无渲染黑块或泄漏。 | screenshots/cryptography.png |
| calculus | 微积分 | stem | text | PASS | none |  | 数列极限定义、题目与答案一致，散点图正确展示收敛趋势，无默认黑填充或布局破损；文本框作答适合证明题，无答案泄漏。 | screenshots/calculus.png |
| sales-closing | 销售成交 | business | text | PASS | answer_leakage | answer_leakage | 学生可见的callout直接给出成交率公式，task要求说明如何计算成交率，答案被照抄；但内容正确、控件匹配、渲染干净。 | screenshots/sales-closing.png |
| negotiation | 谈判 | business | text | FAIL | content_mismatch | content_mismatch, answer_leakage, trivial | 题目要求读四句对方还价并分类，但内容只给出四类异议的定义，未提供A/B/C/D四句具体还价文本，学生无法完成分类任务；且callout直接列出四类定义，等于提前… | screenshots/negotiation.png |
| project-management | 项目管理 | business | text | PASS | none |  | 项目管理WBS拆解题用文本输入合适，callout和表格清晰，无渲染问题，内容正确且未泄漏答案。 | screenshots/project-management.png |
| accounting | 会计基础 | business | regions | PASS | none |  | 会计单据以卡片+可点击借方/贷方区域呈现，控件与任务匹配；借贷规则表与callout提供正确依据，无答案泄漏，渲染正常。 | screenshots/accounting.png |
| investing | 金融投资 | business | text | PASS | none |  | 内容准确，PE/PB误用示例与错因说明清晰，表格与callout视觉呈现适合金融领域，文本输入控件与写作任务匹配，无答案泄漏或渲染问题。 | screenshots/investing.png |
| economics | 经济学 | business | regions | FAIL | control_mismatch | control_mismatch, content_mismatch | 短缺区间应为Pc水平线上需求量与供给量之间的横向缺口，即r2与r3之间的区域，但答案键只选r3，且r2/r3矩形覆盖过宽，未精确对应缺口区间。 | screenshots/economics.png |
| psychology | 心理学 | humanities | regions | FAIL | content_mismatch | content_mismatch, control_mismatch | 答案键要求6处，但实际可操作指标不止6处：A段“来回踱步”“反复看手表”均未列入答案，B段“3分钟内离开座位2次”被拆成两个区域，C段“每次按键后微笑”与“平均… | screenshots/psychology.png |
| philosophy | 哲学 | humanities | text | FAIL | content_mismatch | content_mismatch | task要求阅读四段文字并判断，但content只提供定义和提示，未给出A/B/C/D四段文字，学生无法完成题目；answer_key却引用四段具体内容，前后不… | screenshots/philosophy.png |
| chinese-history | 中国历史 | humanities | order | PASS | none |  | 时间轴SVG清晰，五个彩色圆点对应槽位，无默认黑色填充块；排序控件与任务一致，答案键正确且未在学生界面泄漏。 | screenshots/chinese-history.png |
| contract-law | 法律合同 | humanities | regions | FAIL | content_mismatch | content_mismatch, control_mismatch, answer_leakage | task说共3处，但answer_key只列r1、r5两处；且callout/表格直接给出标的条款定义与判断标准，学生可照抄，构成答案泄漏。 | screenshots/contract-law.png |
| paper-writing | 论文写作 | humanities | text | PASS | none |  | 论文写作题用文本输入合适；SVG为结构示意无黑块，表格与提示内容一致，未直接泄露完整答案，仅提供要素框架。 | screenshots/paper-writing.png |
| critical-thinking | 批判性思维 | humanities | regions | PASS | none |  | 论证句以词块区域呈现，17个可点击regions与SVG文本对齐，交互正常；callout给出前提词/结论词定义，答案键对应“因为/所以/由于/因此”四处，无泄… | screenshots/critical-thinking.png |
| time-management | 时间管理 | humanities | order | PASS | none |  | 时间管理排序题，callout+table+order控件匹配，无渲染问题；但答案D/A/F的优先级依据不够唯一，B和F的排序存在主观性，内容严谨性略欠。 | screenshots/time-management.png |
| public-speaking | 演讲 | humanities | text | PASS | none |  | 演讲写作题用文本输入合适，callout 提示清晰，无答案泄漏，渲染正常。 | screenshots/public-speaking.png |
| piano-theory | 钢琴乐理 | arts | regions | FAIL | answer_leakage | answer_leakage | 学生可见的callout直接写明“中央C位于高音谱表下方第一条加线上”，而r7正是该位置，答案被直接泄露，学生无需读谱即可照抄。 | screenshots/piano-theory.png |
| guitar-chords | 吉他和弦 | arts | regions | PASS | none |  | 吉他指板图正确显示6弦×9品，区域可点击圈选，答案键为C大三和弦开放把位5个按点，无渲染黑块或答案泄漏。 | screenshots/guitar-chords.png |
| photography | 摄影构图 | arts | regions | PASS | none |  | 示例照片为风景场景，九宫格叠加正确，区域可点击且渲染无黑块；但主体/陪体/前景/背景的答案区域与画面元素对应关系不够精确，存在一定主观性。 | screenshots/photography.png |
| sketch-perspective | 素描透视 | arts | regions | FAIL | content_mismatch | content_mismatch, content_wrong | SVG中橙色线从底部两角连到顶部两角，形成交叉斜线，但两点透视的消失线应从物体边向两个灭点汇聚，当前线条方向混乱且顶部横线连接两灭点，不符合两点透视室内素描的几… | screenshots/sketch-perspective.png |
| color-theory | 色彩理论 | arts | regions | FAIL | answer_leakage | answer_leakage, content_wrong, visual_needed_but_text | callout 直接写出“三原色是红、黄、蓝，彼此相隔120°”，学生可照抄答案；且色相环未填充实际色相，只有角度刻度，视觉上不是标准色相环。 | screenshots/color-theory.png |
| music-theory | 音乐理论 | arts | regions | PASS | none |  | 五线谱与音符绘制正确，线音/间音定义准确，regions 可点击且答案键与线音位置一致，无泄漏或渲染问题。 | screenshots/music-theory.png |
| film-language | 电影镜头语言 | arts | order | FAIL | answer_leakage | answer_leakage | 学生可见的表格已按由远到近顺序列出全部景别及特征，与排序题答案完全一致，可直接照抄完成，构成答案泄漏。 | screenshots/film-language.png |
| calligraphy | 书法 | arts | regions | FAIL | content_mismatch | content_mismatch, answer_leakage, trivial | 米字格中未绘制“永”字，仅显示空白格和编号圆圈，学生无法判断起笔点位置；8个答案区域全部为正确答案，仅2个干扰项，且无字形参照，题目近乎无意义。 | screenshots/calligraphy.png |
| cooking | 烹饪 | life | regions | PASS | none |  | 蔬菜图示清晰，区域可点击且与答案键一致；提示语未直接泄露答案，渲染无黑块或溢出，整体可交付。 | screenshots/cooking.png |
| fitness | 健身 | life | regions | PASS | none |  | 六张动作卡片以火柴人图示呈现，无默认黑色填充块；热身定义与选项匹配，r1原地高抬腿和r3肩部绕环为正确答案；regions多选控件与任务要求一致，渲染干净无溢出… | screenshots/fitness.png |
| first-aid | 急救 | life | regions | PASS | none |  | 六张伤情卡片以SVG卡片形式呈现，内容正确且无答案泄漏；regions可点选，控件与任务匹配，渲染无黑块或溢出。 | screenshots/first-aid.png |
| excel | Excel | life | table | PASS | none |  | 表格控件与Excel数据表搭建任务匹配，表头已预填但记录区留空供填写，无答案泄漏；仅callout文字说明，视觉呈现朴素但可接受。 | screenshots/excel.png |
| gardening | 园艺 | life | regions | FAIL | content_mismatch | content_mismatch, control_mismatch | 题目要求圈出花盆底部排水孔，但SVG画的是俯视花盆，5个深色圆点全部位于盆内土壤区域，并非底部排水孔；且答案键只选2个，与可见5个孔不一致，学生无法判断。 | screenshots/gardening.png |

owner 围棋固定夹具（go-owner-fixture）：PASS / none / 19路围棋棋盘、黑白棋子、星位、坐标均正确；题目要求点出无气黑子，棋盘上4枚黑子被白子紧邻包围，答案与棋形一致；mark交互可点击交叉点，渲染无黑块或溢出。

## Phase A → Phase B 对比（59 领域）

| 指标 | Phase A | Phase B |
|---|---:|---:|
| overall_pass | 15/59 | 42/59 |
| 平均视觉 visual | 2.19 | 3.81 |
| 平均内容 content | 3.07 | 4.15 |
| 平均控件 control_fit | 2.1 | 4.25 |
| 平均泄漏 leakage | 3.34 | 4.22 |
| 主簇 control_mismatch | 36 | 4 |
| 主簇 content_mismatch | 4 | 10 |
| 主簇 content_wrong | 4 | 0 |
| 主簇 rendering_broken | 1 | 0 |
| 主簇 visual_needed_but_text | 0 | 0 |
| 主簇 answer_leakage | 0 | 4 |
| 主簇 malformed_ui | 0 | 0 |
| 主簇 broken_layout | 0 | 0 |
| 主簇 look_task_mismatch | 0 | 0 |

# Phase B 领域矩阵汇总（通用 ArtboardDoc + Validate/RenderCheck/Critic/Repair）

- 生成时间：2026-12-21T16:49:14.399Z
- 样本：59 个学习领域 + 1 个 owner 围棋固定夹具（共 60 条记录）；每条走真实 Rust 命令层 clarify→create_direction→get_round，并在真实 WebView2 渲染截图。
- 模型：真实 DeepSeek（生成 deepseek-flash，critic 质量档）；评审：deepseek-v4-pro（temperature 0）。

## 头条数字

- **59 个领域中：judge overall_pass=true 43/59（72.9%）；overall_pass=false 16/59；至少命中一个失败标签 16/59；完全干净通过 43/59。**
- 控件分布（59 领域）：{"board":5,"text":27,"regions":13,"speak":2,"order":1,"choice":1,"canvas":4,"table":4,"code":2}；强制关键词改棋盘 0 个；降级通用练习卡 3 条。
- Agent loop：validate=77 次，render_check=77 次，critic=60 次，repair=17 次；13 轮经修复后被接受；平均 attempts=1.28，repairs=0.28；平均 LLM 调用 3.28/轮，平均 tokens 9676.15/轮，平均轮耗时 8323.32ms。
- 渲染：render_check 通过 60/60，失败 0；look 含图 42/60；SVG 默认黑填充 path 0；布局溢出 0。
- 棋盘：6 个 board 控件，棋子类型共 33 种，渲染白子 8 / 黑子 15；提供双方切换按钮 2 个；可落子方切换满足 1。
- 其它通用原语：regions=13，canvas=4，speak=2，order=1，table=4，choice=1，text/code=29。

## 失败簇（按 judge primary_cluster / 多标签 issues，59 领域）

| 簇 | 主因数 | 多标签命中数 |
|---|---:|---:|
| none | 43 | 0 |
| control_mismatch | 7 | 10 |
| content_wrong | 4 | 4 |
| answer_leakage | 3 | 5 |
| visual_needed_but_text | 2 | 7 |

### 多标签 issues 计数（59 领域）

- control_mismatch: 10
- visual_needed_but_text: 7
- content_mismatch: 5
- answer_leakage: 5
- content_wrong: 4
- domain_bias: 1

### 平均分（1-5，59 领域）

{"visual":3.75,"content":4.19,"control_fit":3.91,"leakage_triviality":4.51,"layout":4.66}

### 按类别

| 类别 | 领域数 | pass | fail | 任一失败标签 | 控件分布 |
|---|---:|---:|---:|---:|---|
| board | 6 | 3 | 3 | 3 | {"board":4,"text":2} |
| language | 8 | 7 | 1 | 1 | {"regions":1,"text":4,"speak":2,"order":1} |
| stem | 18 | 13 | 5 | 5 | {"regions":7,"text":5,"choice":1,"canvas":1,"table":2,"code":2} |
| business | 6 | 5 | 1 | 1 | {"text":5,"canvas":1} |
| humanities | 8 | 6 | 2 | 2 | {"text":6,"table":1,"regions":1} |
| arts | 8 | 4 | 4 | 4 | {"regions":3,"board":1,"canvas":2,"text":2} |
| life | 5 | 5 | 0 | 0 | {"text":3,"regions":1,"table":1} |

## 全部领域明细

| id | 领域 | 类别 | 控件 | judge | 主簇 | issues | 理由（截断） | 截图 |
|---|---|---|---|---|---|---|---|---|
| go | 围棋 | board | board | PASS | none |  | 9×9围棋棋盘、黑白棋子、交叉点落子、星位与围空说明均正确；交互支持切换黑白方并落子，渲染无黑块或溢出，无答案泄漏。 | screenshots/go.png |
| xiangqi | 中国象棋 | board | board | PASS | none |  | 棋盘为9×10交点、木纹主题，红黑棋子颜色与汉字正确，九宫/河界已标注；兵位坐标与答案一致，交互可点击标记，无答案泄漏或渲染破损。 | screenshots/xiangqi.png |
| chess | 国际象棋 | board | board | PASS | none |  | 8×8棋盘、黑白棋子glyph与初始坐标均正确，白方在下黑方在上，可切换执子方并落子，渲染无黑块或溢出，无答案泄漏。 | screenshots/chess.png |
| gomoku | 五子棋 | board | text(fallback) | FAIL | control_mismatch | visual_needed_but_text, control_mismatch, content_mismatch | 题目要求在盘面图上标出全部交叉点坐标，但最终降级为纯文本输入，无棋盘可点击，无法完成标注任务；内容仅通用提示，未提供五子棋棋盘坐标知识。 | screenshots/gomoku.png |
| checkers | 跳棋 | board | board | FAIL | content_wrong | content_wrong, control_mismatch, domain_bias | 跳棋不是8×8国际跳棋棋盘，而是六角星形棋盘；黑方16枚起始位置坐标完全错误，且棋盘主题用checker格子，属于把跳棋画成国际跳棋。 | screenshots/checkers.png |
| shogi | 日本将棋 | board | text | FAIL | control_mismatch | control_mismatch, visual_needed_but_text | 题目要求写出棋子名称与位置，但交互仅为多行文本框，未提供可点击棋盘或坐标选择控件；棋盘已直接渲染全部答案，用户只需抄写，失去练习意义。 | screenshots/shogi.png |
| english-grammar | 英语语法 | language | regions | PASS | none |  | 句子成分标注用 regions 点击选择，主语 r3、谓语 r4 正确，渲染无黑块或溢出，无答案泄漏。 | screenshots/english-grammar.png |
| german-reading | 德语读写 | language | text | PASS | none |  | 德语变音字母抄写用文本输入合适，表格示例清晰，无渲染问题；但示例词与参考答案高度重合，存在轻微答案泄漏风险。 | screenshots/german-reading.png |
| japanese-kana | 日语五十音 | language | text | PASS | none |  | 日语五十音默写用callout+表格+文本框合适，无渲染问题，无答案泄漏，内容正确。 | screenshots/japanese-kana.png |
| french-pronunciation | 法语发音 | language | text | PASS | none |  | SVG表格清晰展示例词与拼写线索，IPA符号留空待填，无默认黑块或溢出；text输入适合写出符号与例词，无答案泄漏，内容与法语鼻化元音规则一致。 | screenshots/french-pronunciation.png |
| spanish | 西班牙语 | language | speak | PASS | none |  | 西语字母表与五个单词内容正确，表格和提示清晰，speak交互适合朗读任务，无答案泄漏或渲染问题。 | screenshots/spanish.png |
| chinese-writing | 中文写作 | language | text | PASS | none |  | 中文写作主旨与过渡句练习，内容正确一致；SVG结构草图无默认黑块，文本框可完成作答，无答案泄漏。 | screenshots/chinese-writing.png |
| korean-pronunciation | 韩语发音 | language | order | PASS | none |  | 韩文辅音顺序正确，order控件与点击排序任务匹配，无答案泄漏，渲染干净无SVG黑块或溢出。 | screenshots/korean-pronunciation.png |
| english-speaking | 英语口语 | language | speak | FAIL | control_mismatch | control_mismatch, visual_needed_but_text | 任务要求标出重读词，但交互只有speak朗读，SVG仅静态文字和横线，无词级点击/圈选区域，无法完成“标出”动作。 | screenshots/english-speaking.png |
| junior-math | 初中数学 | stem | regions | PASS | none |  | 六个式子判断一元一次方程，区域点击选择与答案键一致；callout和表格给出正确判定条件，无答案泄漏，渲染无黑块或溢出。 | screenshots/junior-math.png |
| linear-algebra | 线性代数 | stem | text | PASS | none |  | 行列式内容正确，SVG 无黑块且布局干净，文本框作答适合计算题，无答案泄漏。 | screenshots/linear-algebra.png |
| probability | 概率统计 | stem | regions | PASS | none |  | 样本空间用四个圆点表示，正反/反正两个有序结果正确对应r2、r3，无答案泄漏，区域点击交互匹配，渲染无黑块或溢出。 | screenshots/probability.png |
| mechanics | 物理力学 | stem | text | FAIL | answer_leakage | answer_leakage | content 的 markdown 直接写明“指针停在刻度 4 N 处”，题目要求写出两端拉力大小，答案已泄露；其余 SVG 渲染正常，文本控件可完成作答。 | screenshots/mechanics.png |
| electromagnetism | 电磁学 | stem | regions | PASS | none |  | 电荷图与区域选择匹配，答案未泄漏，渲染无黑块或溢出，仅地图项含“写出”但任务已改为选择，可交付。 | screenshots/electromagnetism.png |
| chemistry-equation | 化学方程式 | stem | regions | FAIL | content_wrong | content_wrong, answer_leakage | 题目要求“原子数相等的化学式”，但答案键选CO₂、O₂、H₂O₂、SO₂，它们元素种类不同，仅O原子数相等，与“各元素原子数完全相等”的核对方法矛盾；表格直接列… | screenshots/chemistry-equation.png |
| electronic-circuit | 电子电路 | stem | choice | PASS | none |  | 色环电阻SVG颜色与选项对应正确，表格和读数方法准确，选择题可完成判分，无答案泄漏或渲染问题。 | screenshots/electronic-circuit.png |
| digital-logic | 数字逻辑 | stem | text | PASS | none |  | 内容正确，SVG 卡片清晰展示 0000-0111，无默认黑块或溢出；文本输入与按序作答任务匹配，无答案泄漏。 | screenshots/digital-logic.png |
| signals-systems | 信号与系统 | stem | text | PASS | none |  | RC电路SVG线框清晰无默认黑块，内容与任务一致，文本作答适合写出表达式，无答案泄漏。 | screenshots/signals-systems.png |
| algorithms | 算法与数据结构 | stem | text | PASS | none |  | 内容正确，表格与文本控件匹配复杂度分析任务，无答案泄漏或渲染问题；但缺少实际循环代码展示，题目完整性略不足。 | screenshots/algorithms.png |
| networking | 计算机网络 | stem | regions | FAIL | control_mismatch | control_mismatch, content_mismatch | 任务要求拖8个协议标签，但场景只渲染4个层区域，没有8个可拖协议标签；answer_key只有层ID，无法判定具体协议归属，用户无法完成题目。 | screenshots/networking.png |
| operating-system | 操作系统 | stem | canvas | FAIL | answer_leakage | answer_leakage | content 的 markdown 参考要点直接列出全部 5 条转换及事件标签，等于给出答案；canvas 控件本身适合绘制状态图，渲染正常。 | screenshots/operating-system.png |
| sql | 数据库SQL | stem | table | PASS | none |  | ER图SVG线框正常无黑块，表格交互可填写字段与约束，内容与地图项一致，答案键未在题面泄露。 | screenshots/sql.png |
| python | Python | stem | code | PASS | none |  | Python编程题用代码输入控件合适，内容与地图项一致，无答案泄漏，渲染正常。 | screenshots/python.png |
| rust | Rust | stem | code | PASS | none |  | Rust 变量绑定与打印任务使用代码编辑器控件合适，内容正确一致，无答案泄漏，渲染干净无 SVG 黑块或溢出。 | screenshots/rust.png |
| machine-learning | 机器学习 | stem | regions | PASS | none |  | 样本表渲染干净，regions 可点击选择，无答案泄漏；但答案键 r02/r05/r09 为 0/0/1，比例 2:1，与内容强调的 1:1 分层抽样不完全一致… | screenshots/machine-learning.png |
| cryptography | 密码学 | stem | table | FAIL | content_wrong | content_wrong, control_mismatch | 答案键0xA0,0xFA,0xFE,0x17与文档自身规则矛盾：按文档规则对第0列0x2B,0x7E,0x15,0x16循环左移后与0x01异或再与第0列异或，… | screenshots/cryptography.png |
| calculus | 微积分 | stem | regions | PASS | none |  | 函数图、坐标轴、空心/实心点与左右分支颜色清晰，regions 可点选且答案键与图形一致；提示未直接泄露答案，渲染无黑块或溢出。 | screenshots/calculus.png |
| sales-closing | 销售成交 | business | text | PASS | none |  | 销售写作题用文本输入合适，SVG仅作SPIN框架和客户画像展示，无黑块或溢出，内容与答案键一致，无泄漏。 | screenshots/sales-closing.png |
| negotiation | 谈判 | business | canvas | PASS | none |  | 谈判写作题用画布+文字工具合适，工作表SVG无黑块，内容与地图项一致，无答案泄漏，渲染正常。 | screenshots/negotiation.png |
| project-management | 项目管理 | business | text(fallback) | FAIL | visual_needed_but_text | visual_needed_but_text, content_mismatch | 项目管理范围清单本可用表格/分类卡呈现，却降级为纯文本通用卡；内容仅给通用提示，未提供项目目标与范围边界的具体知识或示例，练习价值低。 | screenshots/project-management.png |
| accounting | 会计基础 | business | text | PASS | none |  | 会计要素识别题用文本输入和表格资料合适，内容正确，无答案泄漏，渲染正常。 | screenshots/accounting.png |
| investing | 金融投资 | business | text | PASS | none |  | 股票/债券风险卡SVG渲染干净，无默认黑色填充块；内容与地图项一致，无答案泄漏；文本输入控件适合写作类题目，整体可交付。 | screenshots/investing.png |
| economics | 经济学 | business | text | PASS | none |  | 供需图正确，D/S曲线方向、均衡点、坐标轴标注无误；文字题用多行文本框合适，无答案泄漏，渲染无黑块或溢出。 | screenshots/economics.png |
| psychology | 心理学 | humanities | text | PASS | none |  | 纯文本题，callout+markdown渲染干净，无SVG黑块或溢出；内容与地图项一致，操作性定义三条件正确；text控件适合写作题，无答案泄漏。 | screenshots/psychology.png |
| philosophy | 哲学 | humanities | text | PASS | none |  | 哲学写作题用文本输入合适，内容与地图项一致，无答案泄漏，渲染干净。 | screenshots/philosophy.png |
| chinese-history | 中国历史 | humanities | table | PASS | none |  | 表格控件适合填写朝代起止年份，内容与地图项一致，无答案泄漏，渲染正常。 | screenshots/chinese-history.png |
| contract-law | 法律合同 | humanities | text | FAIL | answer_leakage | answer_leakage | SVG 合同文本直接列出「标的物、价款、交付、验收、付款、违约」六条，与答案完全一致，用户照抄即可，题目失去考查意义。 | screenshots/contract-law.png |
| paper-writing | 论文写作 | humanities | text | PASS | none |  | 论文写作题配研究设计示意图和文本输入，控件匹配；内容一致，无答案泄漏；渲染干净无黑块或溢出。 | screenshots/paper-writing.png |
| critical-thinking | 批判性思维 | humanities | regions | PASS | none |  | 短文与区域标注控件匹配，主张句①、理由句②③、证据不足句⑤的答案键合理；渲染无黑块或溢出，交互可点击，无答案泄漏。 | screenshots/critical-thinking.png |
| time-management | 时间管理 | humanities | text(fallback) | FAIL | control_mismatch | control_mismatch, visual_needed_but_text, content_mismatch | 时间管理任务本应提供表格/日程控件让用户列出待办，实际降级为纯文本框，控件不匹配；内容提示通用化，未提供待办表格结构，无法完成“列出”操作。 | screenshots/time-management.png |
| public-speaking | 演讲 | humanities | text | PASS | none |  | 演讲写作题用文本输入合适，SVG结构图清晰无黑块，内容与地图项一致，无答案泄漏。 | screenshots/public-speaking.png |
| piano-theory | 钢琴乐理 | arts | regions | FAIL | control_mismatch | control_mismatch | regions的label仍为“区域1-9”而非音名，用户点击时看不到E4/F4等音名，无法完成“标出音名”的练习目标；虽覆盖五线四间，但交互反馈与题目要求不匹… | screenshots/piano-theory.png |
| guitar-chords | 吉他和弦 | arts | board | PASS | none |  | 六线图网格方向与吉他和弦图常规相反（竖线为弦、横线为品），但内容、控件和答案键一致，无泄漏或渲染破损。 | screenshots/guitar-chords.png |
| photography | 摄影构图 | arts | regions | PASS | none |  | 三分线取景框SVG正确，无默认黑色填充；regions交互可多选四个交点，答案键与任务一致，无泄漏，渲染干净。 | screenshots/photography.png |
| sketch-perspective | 素描透视 | arts | canvas | PASS | none |  | 一点透视立方体场景与SVG线框正确，无默认黑色填充块；canvas交互可画线补全背面棱，任务与地图项一致，未泄露答案。 | screenshots/sketch-perspective.png |
| color-theory | 色彩理论 | arts | text | FAIL | control_mismatch | control_mismatch, visual_needed_but_text | 题目要求默写十二色相环顺序，但交互仅为文本框，未提供可点击/拖拽的色相环区域或色块选择，无法真正检验空间顺序；SVG 仅为静态示意，未标注十二色相位置，视觉与交… | screenshots/color-theory.png |
| music-theory | 音乐理论 | arts | regions | FAIL | content_wrong | content_wrong, answer_leakage, control_mismatch | 键盘图只画了10个连续白键，缺少黑键分组，无法判断C大调音名位置；答案键k1-k7直接对应前7个白键，与真实键盘C-D-E-F-G-A-B的间隔规律不符，且答案… | screenshots/music-theory.png |
| film-language | 电影镜头语言 | arts | text | FAIL | visual_needed_but_text | visual_needed_but_text, content_mismatch | SVG五格人物取景范围完全相同，未体现特写/近景/中景/全景/远景的取景差异，与答案键和读图提示矛盾，视觉示意失效。 | screenshots/film-language.png |
| calligraphy | 书法 | arts | canvas | PASS | none |  | 书法领域使用田字格画布和笔工具合适，八种笔画SVG线框无默认黑块，渲染正常，无答案泄漏，任务与地图项一致。 | screenshots/calligraphy.png |
| cooking | 烹饪 | life | text | PASS | none |  | 烹饪写作题用文本输入和表格提示合适，内容与地图项一致，无答案泄漏，渲染正常。 | screenshots/cooking.png |
| fitness | 健身 | life | regions | PASS | none |  | 健身热身选择题用卡片式 regions 呈现，视觉清晰无黑块，交互可点选且答案未泄漏，内容与地图项一致。 | screenshots/fitness.png |
| first-aid | 急救 | life | text | PASS | none |  | 急救判断要点用文字作答合适，SVG现场示意图清晰无黑块，内容与地图项一致，无答案泄漏。 | screenshots/first-aid.png |
| excel | Excel | life | table | PASS | none |  | 表格控件与Excel数据类型填写任务匹配，内容正确且无答案泄漏，渲染正常。 | screenshots/excel.png |
| gardening | 园艺 | life | text | PASS | none |  | 土壤剖面SVG用圆点大小疏密区分砂土、壤土、黏土，视觉合理；文字题配文本输入控件匹配；无答案泄漏，渲染干净。 | screenshots/gardening.png |

owner 围棋固定夹具（go-owner-fixture）：FAIL / content_wrong / 黑棋整块实际气为(2,2),(5,2),(2,5),(5,5)四个角点，但棋盘上这些位置被白棋占据，气点应为(2,3),(5,3),(3,2),(4,2)等空交叉点；答案键坐标与棋子布局矛盾，且红圈已标出黑棋位置，答案泄漏。

## Phase A → Phase B 对比（59 领域）

| 指标 | Phase A | Phase B |
|---|---:|---:|
| overall_pass | 15/59 | 43/59 |
| 平均视觉 visual | 2.19 | 3.75 |
| 平均内容 content | 3.07 | 4.19 |
| 平均控件 control_fit | 2.1 | 3.91 |
| 平均泄漏 leakage | 3.34 | 4.51 |
| 主簇 control_mismatch | 36 | 7 |
| 主簇 content_mismatch | 4 | 0 |
| 主簇 content_wrong | 4 | 4 |
| 主簇 rendering_broken | 1 | 0 |
| 主簇 visual_needed_but_text | 0 | 2 |
| 主簇 answer_leakage | 0 | 3 |
| 主簇 malformed_ui | 0 | 0 |
| 主簇 broken_layout | 0 | 0 |
| 主簇 look_task_mismatch | 0 | 0 |

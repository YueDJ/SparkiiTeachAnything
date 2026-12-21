# Phase A 领域矩阵汇总（真实模型 + 真实应用 + LLM rubric judge）

- 生成时间：2026-12-21T14:02:45.052Z
- 样本：59 个学习领域 + 1 个 owner 围棋固定夹具（共 60 条记录）；每条走真实 Rust 命令层 clarify→create_direction→get_round，并在真实 WebView2 重新渲染截图。
- 模型：应用真实 DeepSeek（deepseek-flash，禁用思考）；评审：deepseek-v4-pro（temperature 0）。

## 头条数字

- **59 个领域中：judge overall_pass=false 44/59（74.6%）；至少命中一个失败标签 45/59；完全干净通过 14/59。**
- 控件类型：模型原始输出 board=16 / text=44 / choice=0 / 其他=0；经 normalize_control 后 board=30 / text=30 / choice=0。
- **14 个纯文本/写作/口语/音乐题被本地关键词 heuristic 强制改成 19 路围棋盘**（marking_task 命中“标出/圈出/画出/摆出”）。
- **30/30 个 board 控件的 stones 没有任何颜色/阵营字段；渲染出白子总数 = 0，黑子总数 = 46。** choice 控件 0 个。
- board 控件中 answer 与预置 stones 重叠（本地 verifier 会判“已有棋子”导致无法通过）的领域：go、chinese-writing、networking；answer 为空（无法本地判分）的 board 记录 16 条。
- DOM 观测：look 中 SVG 54/60，img 0/60；sanitizer 实际删除内容 0/60；布局横向溢出 0/60。

## 失败簇（按 judge primary_cluster / 多标签 issues，59 领域）

| 簇 | 主因数 | 多标签命中数 | 例子 |
|---|---:|---:|---|
| control_mismatch | 36 | 43 | english-grammar（写作题→19路空棋盘）、movie/film-language（标镜头→19路棋盘）、mechanics（画受力图→纯文本）、chess（8×8 国际象棋→9×9 围棋格+黑点）、color-theory（色环→9×9 围棋格） |
| none | 14 | 0 |  |
| content_mismatch | 4 | 17 | chess/shogi（国际象棋/将棋讲成中国象棋“蹩马腿/塞象眼/炮/将帅”）、korean-pronunciation（韩语发音用英语 cat/map 举例）、probability（板书讲置信区间并直接给公式） |
| content_wrong | 4 | 10 | chess、shogi、music-theory（“八度内17键/10个黑键”错误）、checkers（跳棋讲成三横三竖九点） |
| rendering_broken | 1 | 2 | economics（SVG 箭头 path 未设 fill=none 被 judge 判渲染破损）；owner 真实围棋板书出现黑块 |

### 多标签 issues 计数（59 领域）

- control_mismatch: 43
- look_task_mismatch: 22
- content_mismatch: 17
- visual_needed_but_text: 15
- content_wrong: 10
- broken_layout: 8
- malformed_ui: 7
- answer_leakage: 6
- trivial: 4
- domain_bias: 3
- rendering_broken: 2

### 按类别

| 类别 | 领域数 | overall_pass=false | 任一失败标签 | 控件分布 |
|---|---:|---:|---:|---|
| board | 6 | 6 | 6 | {"board":6} |
| language | 8 | 8 | 8 | {"board":6,"text":2} |
| stem | 18 | 15 | 15 | {"board":6,"text":12} |
| business | 6 | 0 | 1 | {"text":6} |
| humanities | 8 | 6 | 6 | {"text":3,"board":5} |
| arts | 8 | 8 | 8 | {"board":6,"text":2} |
| life | 5 | 1 | 1 | {"text":5} |

### 平均分（1-5，59 领域）

{"visual":2.19,"content":3.07,"control_fit":2.1,"leakage_triviality":3.34,"layout":3.46}

## 全部领域明细

| id | 领域 | 类别 | 控件 | 渲染 | judge | 主簇 | issues | 理由（截断） | 截图 |
|---|---|---|---|---|---|---|---|---|---|
| go | 围棋 | board | board 13路 | lookSVG=1,点击目标=169 | FAIL | control_mismatch | control_mismatch, content_wrong, look_task_mismatch, answer_leakage | 棋盘控件只有黑子无白子，无法完成“落白子提掉”的任务；look_html的SVG示意图中黑子周围四个蓝点表示气，但白圈被标为“无气之子”且位… | screenshots/go.png |
| xiangqi | 中国象棋 | board | board 9路 | lookSVG=1,点击目标=81 | FAIL | content_mismatch | content_mismatch, content_wrong, control_mismatch, look_task_mismatch, answer_leakage, trivial, broken_layout | 中国象棋任务却要求标出车、马、象、后、王（国际象棋棋子），且棋盘为9路无河界/九宫，look讲车马炮兵但配国际象棋走法图，答案坐标直接暴露，… | screenshots/xiangqi.png |
| chess | 国际象棋 | board | board 9路 | lookSVG=0,点击目标=81 | FAIL | content_wrong | content_wrong, control_mismatch, look_task_mismatch, domain_bias, trivial | 国际象棋被讲成中国象棋：look_html 出现蹩马腿、塞象眼、炮、将帅；9×9 棋盘和 3 个黑子无法表示国际象棋 8×8 与六种棋子，题… | screenshots/chess.png |
| gomoku | 五子棋 | board | board 19路 | lookSVG=2,点击目标=361 | FAIL | content_wrong | content_wrong, look_task_mismatch, control_mismatch, answer_leakage | 五子棋标准盘为15路，look却写15路但配5路示意图且称全盘5个星位；task要求19路盘点9个星位，与look矛盾；control的an… | screenshots/gomoku.png |
| checkers | 跳棋 | board | board 9路 | lookSVG=1,点击目标=81 | FAIL | content_wrong | content_wrong, control_mismatch, look_task_mismatch, trivial, domain_bias | 跳棋不是三横三竖9点棋盘，这是围棋/井字格；标准跳棋是六角星形棋盘，控件用9点board完全无法摆跳棋开局，题目本身无意义。 | screenshots/checkers.png |
| shogi | 日本将棋 | board | board 5路 | lookSVG=1,点击目标=25 | FAIL | content_mismatch | content_mismatch, content_wrong, control_mismatch, look_task_mismatch, domain_bias | 领域是日本将棋，但look_html讲的是国际象棋（车/马/象/后/王、兵首步两格），且task要求“兑掉对方中兵”也是国际象棋概念；控件是… | screenshots/shogi.png |
| english-grammar | 英语语法 | language | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, malformed_ui | 任务要求写五个句子并标成分，但控件是19路围棋盘，点击落子为J10，无法输入文字或标注成分，严重不匹配。 | screenshots/english-grammar.png |
| german-reading | 德语读写 | language | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, content_wrong, look_task_mismatch, malformed_ui | 德语重音题却给19路围棋盘控件，无法圈词；板书讲英文单词重音（table/remark），与德语读写目标不符；题干无短文，答案坐标无意义。 | screenshots/german-reading.png |
| japanese-kana | 日语五十音 | language | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, content_wrong, broken_layout, look_task_mismatch | 任务要求默写五十音并圈错字，却给19路围棋盘控件，无法书写假名；look只画3×2小格且标「か行」在あ段列，与五十音图10行5段不符，SVG… | screenshots/japanese-kana.png |
| french-pronunciation | 法语发音 | language | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, answer_leakage, malformed_ui, look_task_mismatch | 任务要求把易错字母写进输入框，但控件是19路围棋盘，点击落子产生J10坐标，无法输入字母；板书直接列出G/J、E/I、H、R、U等易错项，等… | screenshots/french-pronunciation.png |
| spanish | 西班牙语 | language | text | lookSVG=1,点击目标=text | FAIL | control_mismatch | control_mismatch | 任务要求“说出并录音复述”，但控件是纯文本输入框，无法录音或语音识别，用户只能打字，无法完成口语练习目标。 | screenshots/spanish.png |
| chinese-writing | 中文写作 | language | board 9路 | lookSVG=1,点击目标=81 | FAIL | control_mismatch | control_mismatch, content_mismatch, look_task_mismatch, malformed_ui | 中文写作题却用9路围棋盘控件，要求标出开头/中段/结尾句首字位置，控件无法承载文本语义；look_html只给三个色块无短文，题目与地图项脱… | screenshots/chinese-writing.png |
| korean-pronunciation | 韩语发音 | language | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, content_mismatch, malformed_ui | 韩语发音复述题应提供录音/回放控件，却给了19路围棋盘，用户点击落子与复述发音完全无关；板书用英语cat/map/sit举例韩语单音节，内容… | screenshots/korean-pronunciation.png |
| english-speaking | 英语口语 | language | text | lookSVG=1,点击目标=text | FAIL | control_mismatch | control_mismatch, visual_needed_but_text | 任务要求录音、回放并标记听不清的词，但控件仅为文本输入框，无法录音、回放或标记音频位置，交互能力与任务严重不匹配。 | screenshots/english-speaking.png |
| junior-math | 初中数学 | stem | board 9路 | lookSVG=1,点击目标=81 | FAIL | control_mismatch | control_mismatch, look_task_mismatch | 题目要求在数轴上标相反数和绝对值，但控件是9路围棋盘，用户只能落子，无法在数轴上标数或写绝对值，控件与任务严重不匹配。 | screenshots/junior-math.png |
| linear-algebra | 线性代数 | stem | text | lookSVG=1,点击目标=text | PASS | none |  | 向量加法为零的几何含义用闭合折线示意正确，SVG线条颜色区分清晰，无黑块或溢出。text控件适合写出条件和举例，无答案泄漏，题目非琐碎。 | screenshots/linear-algebra.png |
| probability | 概率统计 | stem | text | lookSVG=0,点击目标=text | FAIL | content_mismatch | content_mismatch, answer_leakage | look_html 中「置信区间：由 P 反推出的 k 取值段」与本题「写出概率分布」无关，属于内容越界；且直接给出 P(X=k)=C(10… | screenshots/probability.png |
| mechanics | 物理力学 | stem | text | lookSVG=1,点击目标=text | FAIL | control_mismatch | control_mismatch, visual_needed_but_text, content_mismatch | 题目要求画受力示意图，但控件是纯文本输入，无法画箭头/标方向；look 的 SVG 只画了重力和支持力，未体现斜面、水平推力、摩擦力，与题干… | screenshots/mechanics.png |
| electromagnetism | 电磁学 | stem | text | lookSVG=1,点击目标=text | FAIL | control_mismatch | control_mismatch, visual_needed_but_text, content_mismatch | 任务要求标出电荷分布与电场线方向，但控件仅为text输入框，无法画图或标注方向；look_html中SVG仅展示两个点电荷和一条直线，未呈现… | screenshots/electromagnetism.png |
| chemistry-equation | 化学方程式 | stem | text | lookSVG=0,点击目标=text | FAIL | control_mismatch | control_mismatch, content_mismatch | 任务要求写出10个未配平式并覆盖四类反应，但仅提供text控件，无法结构化校验化学式与分类；look只给2个示例且未覆盖分解、置换、复分解，… | screenshots/chemistry-equation.png |
| electronic-circuit | 电子电路 | stem | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, content_mismatch | 题目要求画电阻色环并写阻值，却给了19路围棋盘控件，只能落子不能画色环或输入阻值，完全无法完成作答。 | screenshots/electronic-circuit.png |
| digital-logic | 数字逻辑 | stem | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, answer_leakage, visual_needed_but_text | 题目要求写真值表和输出式，却给了19路围棋盘控件，用户只能落子无法输入逻辑表达式；且look_html直接给出S=A⊕B、C=A·B的答案，… | screenshots/digital-logic.png |
| signals-systems | 信号与系统 | stem | text | lookSVG=1,点击目标=text | FAIL | control_mismatch | control_mismatch, visual_needed_but_text | 任务要求“画图”脉冲信号，但控件是纯文本输入，无法绘制波形；板书已给出波形示意，用户无法在图上标注周期或频率，交互不匹配。 | screenshots/signals-systems.png |
| algorithms | 算法与数据结构 | stem | text | lookSVG=1,点击目标=text | FAIL | control_mismatch | control_mismatch | 任务要求手算写出两种排序的每一步比较次数并分列记录，但控件仅为纯文本输入框，无法提供表格或分列结构，用户难以按要求组织数据，控件与任务不匹配… | screenshots/algorithms.png |
| networking | 计算机网络 | stem | board 9路 | lookSVG=1,点击目标=81 | FAIL | control_mismatch | control_mismatch, content_mismatch, visual_needed_but_text, broken_layout, look_task_mismatch | 计算机网络请求路径题却给9路围棋盘控件，用户只能落子无法标出DNS/TCP/HTTP等环节；look_html的SVG仅画浏览器-DNS-服… | screenshots/networking.png |
| operating-system | 操作系统 | stem | text | lookSVG=1,点击目标=text | FAIL | control_mismatch | control_mismatch, content_wrong, visual_needed_but_text, look_task_mismatch | 任务要求画状态迁移箭头，却给 text 控件无法画图；look 只画了新建→就绪→运行→终止，缺阻塞态及就绪/运行/阻塞互迁箭头，且把“终止… | screenshots/operating-system.png |
| sql | 数据库SQL | stem | text | lookSVG=1,点击目标=text | PASS | none |  | SQL查询题用文本控件合适，板书用表格示意WHERE/AND过滤逻辑，无答案泄漏，渲染干净，内容与地图项一致。 | screenshots/sql.png |
| python | Python | stem | text | lookSVG=1,点击目标=text | FAIL | content_mismatch | content_mismatch, control_mismatch | 地图项是“变量与循环示例”，任务却要求while读文件，超出当前知识点范围；look只讲for循环，与while任务不一致；text控件可写… | screenshots/python.png |
| rust | Rust | stem | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, content_mismatch | Rust借用报错题要求写代码并标冲突点，却给了19路围棋盘控件，点击落子无法输入代码或标注冲突行，控件与任务严重不匹配。 | screenshots/rust.png |
| machine-learning | 机器学习 | stem | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, visual_needed_but_text, broken_layout, look_task_mismatch | 任务要求标出表格中异常行，却给19路围棋盘控件，点击落子无法标记单元格；板书SVG只是零散矩形和散点，未呈现真实数据表格，布局破碎且与任务不… | screenshots/machine-learning.png |
| cryptography | 密码学 | stem | text | lookSVG=1,点击目标=text | FAIL | control_mismatch | control_mismatch, look_task_mismatch | 任务要求手写完整RSA密钥对并写出中间值，但控件仅为text输入框，无法结构化展示密钥生成、模幂运算等步骤；look_html同时讲AES与… | screenshots/cryptography.png |
| calculus | 微积分 | stem | text | lookSVG=1,点击目标=text | PASS | none |  | 差分商定义与导数关系正确，SVG 割线示意图清晰无黑块，文本控件适合写出代数式，无答案泄漏。 | screenshots/calculus.png |
| sales-closing | 销售成交 | business | text | lookSVG=1,点击目标=text | PASS | none |  | 销售写作题用文本框合适，板书仅解释预算与决策人概念，未泄露答案，渲染正常无黑块或溢出。 | screenshots/sales-closing.png |
| negotiation | 谈判 | business | text | lookSVG=1,点击目标=text | PASS | none |  | 谈判领域用文字控件合适，板书为概念关系图，无渲染破损或答案泄漏，任务与地图项一致。 | screenshots/negotiation.png |
| project-management | 项目管理 | business | text | lookSVG=1,点击目标=text | PASS | none |  | 项目管理写作题用文本控件合适，板书三表示意清晰无渲染问题，无答案泄漏，内容与地图项一致。 | screenshots/project-management.png |
| accounting | 会计基础 | business | text | lookSVG=1,点击目标=text | PASS | none |  | 会计基础用文字作答合适，板书为借贷平衡示意，无渲染破损或答案泄漏，内容与地图项一致。 | screenshots/accounting.png |
| investing | 金融投资 | business | text | lookSVG=1,点击目标=text | PASS | none |  | 金融投资领域用折线图示意峰谷回撤与年化收益，视觉恰当；文字定义准确，题目与地图项一致；文本框可完成公式与结果作答，无答案泄漏或渲染问题。 | screenshots/investing.png |
| economics | 经济学 | business | text | lookSVG=1,点击目标=text | PASS | rendering_broken | rendering_broken | SVG中箭头路径fill未设none，渲染为黑色填充块，视觉破损；但内容正确、文本控件匹配，无答案泄漏。 | screenshots/economics.png |
| psychology | 心理学 | humanities | text | lookSVG=1,点击目标=text | PASS | none |  | 心理学行为记录任务用文本控件合适，板书三要素示意清晰，无答案泄漏，渲染正常。 | screenshots/psychology.png |
| philosophy | 哲学 | humanities | board 19路 | lookSVG=0,点击目标=361 | FAIL | control_mismatch | control_mismatch, malformed_ui, broken_layout | 哲学三段论写作题却渲染成19路围棋盘，用户只能落子不能输入文字，无法完成“写三段论和隐含前提”的任务；棋盘控件与领域完全无关，属于严重控件错… | screenshots/philosophy.png |
| chinese-history | 中国历史 | humanities | text | lookSVG=1,点击目标=text | FAIL | control_mismatch | control_mismatch, visual_needed_but_text | 任务要求排时间线并标出最长间隔，但控件是纯文本框，无法拖拽/点击朝代段或标注间隔；SVG 只有三个无标签色块，未标朝代名与年份，无法支撑作答… | screenshots/chinese-history.png |
| contract-law | 法律合同 | humanities | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, look_task_mismatch | 任务要求标出合同中的当事人与生效条款位置，但控件是19路围棋盘，用户只能落子，无法标注文本位置或输入条款内容，控件与任务严重不匹配。 | screenshots/contract-law.png |
| paper-writing | 论文写作 | humanities | text | lookSVG=1,点击目标=text | PASS | none |  | 论文写作任务用文本框合适，无答案泄漏，内容与地图项一致。SVG仅为流程示意，非必需视觉，渲染正常。 | screenshots/paper-writing.png |
| critical-thinking | 批判性思维 | humanities | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, look_task_mismatch | 任务要求写主张并标出前提和结论，但控件是19路围棋盘，用户只能落子，无法输入文字或标注论证结构，控件与任务严重不匹配。 | screenshots/critical-thinking.png |
| time-management | 时间管理 | humanities | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, look_task_mismatch | 任务要求写当天事件与耗时，控件却是19路围棋盘，点击落子无法输入文字，完全无法完成记录；板书示意尚可但未提供文本输入。 | screenshots/time-management.png |
| public-speaking | 演讲 | humanities | board 19路 | lookSVG=0,点击目标=361 | FAIL | control_mismatch | control_mismatch, malformed_ui, look_task_mismatch | 任务要求写故事并标出卡住的一句，但控件是19路围棋盘，用户只能落子不能输入文字，完全无法完成写作任务；棋盘渲染为无子空盘，与演讲领域无关。 | screenshots/public-speaking.png |
| piano-theory | 钢琴乐理 | arts | board 19路 | lookSVG=2,点击目标=361 | FAIL | control_mismatch | control_mismatch, content_mismatch, visual_needed_but_text, broken_layout | 题目要求在五线谱标音，控件却是19路围棋盘，点击落子显示J10，无法标音符；look只画了五条线和一个圆点，没有高音谱号，且C大调音阶从C4… | screenshots/piano-theory.png |
| guitar-chords | 吉他和弦 | arts | text | lookSVG=1,点击目标=text | FAIL | control_mismatch | control_mismatch, visual_needed_but_text, content_mismatch | 任务要求写出并录制四个和弦指法，却只给 text 控件，无法画指法图或录音；SVG 仅画了一个按点，未呈现 C/G/Am/F 任一完整和弦指… | screenshots/guitar-chords.png |
| photography | 摄影构图 | arts | text | lookSVG=1,点击目标=text | FAIL | control_mismatch | control_mismatch, visual_needed_but_text | 任务要求在三张照片上打叉标错位处，但控件是纯文本输入框，无法在图像上标记；且未提供三张真实照片，仅用抽象色块示意，无法完成构图判断。 | screenshots/photography.png |
| sketch-perspective | 素描透视 | arts | board 9路 | lookSVG=1,点击目标=81 | FAIL | control_mismatch | control_mismatch, content_mismatch, visual_needed_but_text, broken_layout | 素描透视的灭点标注被做成9路围棋盘，落子语义与绘画标点完全不符；look已给出灭点位置，题面答案泄漏；棋盘渲染为围棋格而非透视画板，视觉与交… | screenshots/sketch-perspective.png |
| color-theory | 色彩理论 | arts | board 9路 | lookSVG=1,点击目标=81 | FAIL | control_mismatch | control_mismatch, content_mismatch, rendering_broken, look_task_mismatch, trivial | 色环题用9格围棋盘控件，无颜色/色相语义，无法标红黄蓝及邻近色；SVG六条路径被默认黑色填充成黑块，且只画6条线非十二等分，与任务九处不匹配… | screenshots/color-theory.png |
| music-theory | 音乐理论 | arts | board 13路 | lookSVG=1,点击目标=169 | FAIL | content_wrong | content_wrong, control_mismatch, look_task_mismatch, broken_layout | 内容错误：一组八度内半音是12个，不是17键；黑键5个不是10个。控件是13路围棋盘，无法标琴键或写唱名。SVG琴键比例失真，黑键位置错误。 | screenshots/music-theory.png |
| film-language | 电影镜头语言 | arts | board 19路 | lookSVG=1,点击目标=361 | FAIL | control_mismatch | control_mismatch, visual_needed_but_text | 题目要求标出镜头景别与起止秒数，却给了19路围棋盘控件，点击落子只能产生J10等棋盘坐标，无法输入景别或时间点，控件与任务完全不符。 | screenshots/film-language.png |
| calligraphy | 书法 | arts | board 9路 | lookSVG=1,点击目标=81 | FAIL | control_mismatch | control_mismatch, content_mismatch, visual_needed_but_text, look_task_mismatch | 书法笔画起收标注应使用可自由标记的书写画板或图片标注控件，却给了9路围棋盘，用户只能点格点，无法在笔画上标起收位置；look中仅一条横线示意… | screenshots/calligraphy.png |
| cooking | 烹饪 | life | text | lookSVG=1,点击目标=text | FAIL | control_mismatch | control_mismatch | 任务要求实际切土豆并测量粗细差，但控件仅为文本输入，无法上传照片或记录测量数据，用户无法完成实操验证。 | screenshots/cooking.png |
| fitness | 健身 | life | text | lookSVG=0,点击目标=text | PASS | none |  | 健身动作要点记录用文本控件合适，无渲染问题；look给出深蹲和俯卧撑正确要点，task要求记录重量次数与要点各一条，前后一致且无答案泄漏。 | screenshots/fitness.png |
| first-aid | 急救 | life | text | lookSVG=1,点击目标=text | PASS | none |  | 急救领域此题用文字作答合适，板书仅解释术语未泄露答案，SVG示意无渲染破损，内容与地图项一致。 | screenshots/first-aid.png |
| excel | Excel | life | text | lookSVG=1,点击目标=text | PASS | none |  | Excel表头与字段类型任务用文本控件合适，板书给出最小概念和示意，无答案泄漏，渲染正常。 | screenshots/excel.png |
| gardening | 园艺 | life | text | lookSVG=1,点击目标=text | PASS | none |  | 内容正确，朝向与光照时长定义清晰，示意图无渲染问题，text控件适合填写文字描述，无答案泄漏。 | screenshots/gardening.png |

owner 围棋固定夹具（go-owner-fixture）：FAIL / control_mismatch / look说19路棋盘但控件是5路；task要求标黑棋气但控件预置5个黑子且无颜色语义，用户只能点空点无法摆子；SVG示意仅一个黑子加三个空心圆，未画棋盘线，无法呈现气的位置。

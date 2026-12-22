# Phase B 领域矩阵汇总（通用 ArtboardDoc + Validate/RenderCheck/Critic/Repair）

- 生成时间：2026-12-21T19:21:34.975Z
- 样本：59 个学习领域 + 1 个 owner 围棋固定夹具（共 60 条记录）；每条走真实 Rust 命令层 clarify→create_direction→get_round，并在真实 WebView2 渲染截图。
- 模型：真实 DeepSeek（生成 deepseek-flash，critic 质量档）；评审：deepseek-v4-pro（temperature 0）。

## 头条数字

- **59 个领域中：judge overall_pass=true 43/59（72.9%）；overall_pass=false 16/59；至少命中一个失败标签 18/59；完全干净通过 41/59。**
- 控件分布（59 领域）：{"board":6,"regions":29,"text":14,"speak":2,"table":2,"choice":1,"code":2,"order":2,"match":1}；强制关键词改棋盘 0 个；降级通用练习卡 2 条。
- Agent loop：validate=75 次，render_check=75 次，critic=62 次，repair=15 次；11 轮经修复后被接受；平均 attempts=1.25，repairs=0.25；平均 LLM 调用 4.08/轮，平均 tokens 12028.43/轮，平均轮耗时 11545.58ms。
- 渲染：render_check 通过 60/60，失败 0；look 含图 44/60；SVG 默认黑填充 path 1；布局溢出 1。
- 棋盘：7 个 board 控件，棋子类型共 19 种，渲染白子 20 / 黑子 14；提供双方切换按钮 0 个；可落子方切换满足 0。
- 其它通用原语：regions=29，canvas=0，speak=2，order=2，table=2，choice=1，text/code=16。

## 失败簇（按 judge primary_cluster / 多标签 issues，59 领域）

| 簇 | 主因数 | 多标签命中数 |
|---|---:|---:|
| none | 42 | 0 |
| content_mismatch | 8 | 12 |
| answer_leakage | 5 | 12 |
| control_mismatch | 3 | 7 |
| content_wrong | 1 | 3 |

### 多标签 issues 计数（59 领域）

- content_mismatch: 12
- answer_leakage: 12
- control_mismatch: 7
- visual_needed_but_text: 4
- content_wrong: 3
- look_task_mismatch: 2
- trivial: 2
- other: 1

### 平均分（1-5，59 领域）

{"visual":3.73,"content":3.95,"control_fit":4.24,"leakage_triviality":4.07,"layout":4.64}

### 按类别

| 类别 | 领域数 | pass | fail | 任一失败标签 | 控件分布 |
|---|---:|---:|---:|---:|---|
| board | 6 | 4 | 2 | 2 | {"board":6} |
| language | 8 | 7 | 1 | 1 | {"regions":3,"text":3,"speak":2} |
| stem | 18 | 13 | 5 | 6 | {"table":1,"text":7,"regions":6,"choice":1,"code":2,"order":1} |
| business | 6 | 6 | 0 | 0 | {"table":1,"text":2,"regions":3} |
| humanities | 8 | 6 | 2 | 2 | {"regions":7,"order":1} |
| arts | 8 | 5 | 3 | 4 | {"regions":7,"match":1} |
| life | 5 | 2 | 3 | 3 | {"text":2,"regions":3} |

## 全部领域明细

| id | 领域 | 类别 | 控件 | judge | 主簇 | issues | 理由（截断） | 截图 |
|---|---|---|---|---|---|---|---|---|
| go | 围棋 | board | board | PASS | none |  | 19路围棋棋盘、黑白棋子颜色正确，红圈标记黑子，交互为标记模式，答案键仅隐藏判分用，无泄漏。 | screenshots/go.png |
| xiangqi | 中国象棋 | board | board | FAIL | content_mismatch | content_mismatch, content_wrong, control_mismatch, look_task_mismatch | 题目要求标出九宫和河界，但task只要求点九宫16个交叉点，完全遗漏河界；且九宫每端应为9个交叉点，答案键每端只列8个（缺4,0和4,9），共16个而非18个，… | screenshots/xiangqi.png |
| chess | 国际象棋 | board | board | FAIL | content_mismatch | content_mismatch, answer_leakage | 地图项要求写5个词并标出最说不清的那个，但task变成国际象棋王翼易位落点，完全无关。callout直接说明王走两格、车落内侧，等于给出答案。 | screenshots/chess.png |
| gomoku | 五子棋 | board | board | PASS | none |  | 15路棋盘、黑白棋子、交叉点落子、mark交互均正确，渲染无黑块或溢出，无答案泄漏，任务与控件匹配。 | screenshots/gomoku.png |
| checkers | 跳棋 | board | board | PASS | none |  | 10×10棋盘渲染为深浅交替格，左上角浅色，符合国际跳棋规则；mark模式可点选全部深色格与底线格，控件与任务匹配，无答案泄漏或渲染问题。 | screenshots/checkers.png |
| shogi | 日本将棋 | board | board | PASS | none |  | 9×9木纹棋盘、将棋棋子字形与先手底线五枚棋子位置正确，交互可点击落子，无答案泄漏或渲染问题。 | screenshots/shogi.png |
| english-grammar | 英语语法 | language | regions | PASS | none |  | 五句英文句子清晰呈现，15个可点击区域覆盖主语、谓语动词及干扰项，控件与圈选任务匹配，无答案泄漏或渲染问题。 | screenshots/english-grammar.png |
| german-reading | 德语读写 | language | text | PASS | none |  | 德语字母默写用文本输入合适，callout 内容正确且未泄露完整答案，渲染干净无 SVG 问题。 | screenshots/german-reading.png |
| japanese-kana | 日语五十音 | language | text | FAIL | control_mismatch | visual_needed_but_text, control_mismatch, content_mismatch | 五十音默写应提供假名书写格或五十音表，实际只有文本框和提示callout，无任何假名视觉载体；task要求逐字标浊音但控件仅自由文本，无法逐字对应，且answe… | screenshots/japanese-kana.png |
| french-pronunciation | 法语发音 | language | speak | PASS | none |  | 法语字母表朗读任务，callout+表格提供正确音标，speak控件可完成朗读并启用提交，无渲染问题。表格直接给出全部字母音标属参考材料，非答案泄漏。 | screenshots/french-pronunciation.png |
| spanish | 西班牙语 | language | speak | PASS | none |  | 内容正确，表格与提示清晰，speak 控件可完成朗读任务，无渲染或泄漏问题。 | screenshots/spanish.png |
| chinese-writing | 中文写作 | language | regions | PASS | none |  | 句子成分识别用可点击词语区域呈现，主语“微风”、谓语“吹动”、宾语“涟漪”答案正确，无泄漏，渲染干净，控件与任务匹配。 | screenshots/chinese-writing.png |
| korean-pronunciation | 韩语发音 | language | text | PASS | none |  | 韩文元音默写用文本输入合适，callout与SVG示例清晰无黑块，内容正确且未泄漏答案，渲染正常。 | screenshots/korean-pronunciation.png |
| english-speaking | 英语口语 | language | regions | PASS | none |  | 句子重音圈选任务与regions控件匹配，15个词均可点击，渲染无黑块或溢出。提示和表格直接给出实词重读规则，使答案可推导，但未直接标注正确词，属轻微提示性泄漏… | screenshots/english-speaking.png |
| junior-math | 初中数学 | stem | table | PASS | none |  | 有理数四则运算表格题，内容正确、无答案泄漏，表格控件与任务匹配，渲染干净无SVG问题。 | screenshots/junior-math.png |
| linear-algebra | 线性代数 | stem | text | FAIL | content_mismatch | content_mismatch, answer_leakage | 题目要求计算给定矩阵A的行列式，但content只给出通用公式ad-bc，未提供具体矩阵A的数值；answer_key却直接给出3×4−5×2=2，学生界面无此… | screenshots/linear-algebra.png |
| probability | 概率统计 | stem | regions | PASS | none |  | 概率统计样本空间用方框区域表示四个基本事件，视觉清晰无黑块；任务要求点选至少一枚正面的事件，regions控件多选且答案键正确对应正正/正反/反正，无泄漏。 | screenshots/probability.png |
| mechanics | 物理力学 | stem | regions | PASS | none |  | 受力图清晰，物块、地面、拉力F及四个圈选区域渲染正常，无默认黑色填充块。静摩擦力方向判断正确（与F相反，即r1区域），控件为可点击regions，无答案泄漏。 | screenshots/mechanics.png |
| electromagnetism | 电磁学 | stem | choice | PASS | none |  | SVG 正确显示红正蓝负电荷及斥力/引力箭头，无默认黑块；选择题选项完整，答案未在学生界面泄漏；内容与题目一致。 | screenshots/electromagnetism.png |
| chemistry-equation | 化学方程式 | stem | text | PASS | none |  | 化学式书写题用文本输入合适，内容正确，无答案泄漏，渲染干净，无视觉或交互需求。 | screenshots/chemistry-equation.png |
| electronic-circuit | 电子电路 | stem | regions | PASS | none | other | 色环电阻绘制正确，色环颜色区分清晰，regions 可点击圈选，干扰项为电阻本体。但 validation_errors 提示所有区域均为答案，全选即对，缺少有… | screenshots/electronic-circuit.png |
| digital-logic | 数字逻辑 | stem | text | PASS | none |  | 逻辑门符号基本正确，与门/或门/非门图形可辨，无默认黑块或溢出；文本输入适合写表达式，无答案泄漏。 | screenshots/digital-logic.png |
| signals-systems | 信号与系统 | stem | regions | PASS | none |  | 信号图清晰区分连续曲线与离散采样点，区域选择控件与任务匹配，无答案泄漏或渲染问题。 | screenshots/signals-systems.png |
| algorithms | 算法与数据结构 | stem | code | PASS | none |  | 单链表插入的 SVG 示意图清晰展示节点与指针关系，无默认黑色填充块；代码区与任务匹配，内容正确且未泄露答案。 | screenshots/algorithms.png |
| networking | 计算机网络 | stem | order | PASS | none |  | SVG 五层协议栈横条清晰，无默认黑色填充；排序控件与任务一致，内容正确且未泄露答案。 | screenshots/networking.png |
| operating-system | 操作系统 | stem | text | FAIL | answer_leakage | answer_leakage, content_mismatch | callout 直接给出完整答案：父进程返回子进程 PID（正数），子进程返回 0；出错返回 -1，学生可照抄，题目失去考查意义。 | screenshots/operating-system.png |
| sql | 数据库SQL | stem | code | PASS | none |  | SQL代码题用代码编辑器合适，callout提供语法骨架与注意事项，无答案泄漏，渲染正常，内容与任务一致。 | screenshots/sql.png |
| python | Python | stem | text | FAIL | content_mismatch | content_mismatch, answer_leakage | 题目要求判断示例条件分支，但content中未提供任何Python代码示例（无score=72的代码块），学生无法作答；answer_key中的score=72… | screenshots/python.png |
| rust | Rust | stem | regions | FAIL | content_mismatch | content_mismatch, control_mismatch | 题目要求区分move与Copy，但答案键将r5-r10全部标为正确，未区分两类；且区域按整行圈选，无法精确圈出表达式落点，控件粒度与任务不匹配。 | screenshots/rust.png |
| machine-learning | 机器学习 | stem | regions | PASS | none |  | iris表格渲染清晰，列名与数据正确，regions控件可点击圈选目标列，无答案泄漏或渲染问题。 | screenshots/machine-learning.png |
| cryptography | 密码学 | stem | text | FAIL | content_mismatch | content_mismatch, answer_leakage, visual_needed_but_text | 题目要求用替换表加密0x4A，但content未提供完整替换表，只有0x00示例，用户无法查表；callout示例0x00→0x63虽非本题答案，但answer… | screenshots/cryptography.png |
| calculus | 微积分 | stem | text | PASS | none |  | 数列极限定义、数列表达式与SVG散点图一致，无答案泄漏；文本输入适合ε-N证明题，渲染无黑块或溢出。 | screenshots/calculus.png |
| sales-closing | 销售成交 | business | table | PASS | none |  | 销售探需练习使用表格填写控件合适，内容提供方向提示但未泄露具体答案，渲染正常无SVG黑块或溢出。 | screenshots/sales-closing.png |
| negotiation | 谈判 | business | text | PASS | none |  | 谈判目标表用文本输入合适，表格骨架清晰，BATNA与让步条款讲解正确，无答案泄漏，渲染正常。 | screenshots/negotiation.png |
| project-management | 项目管理 | business | regions | PASS | none |  | 项目管理领域用双栏对照SVG和可点击regions合适；表格中D6对应“—”已提示未覆盖，但未直接给出W6答案，需用户自行判断，无泄漏；渲染无黑块或溢出。 | screenshots/project-management.png |
| accounting | 会计基础 | business | regions | PASS | none |  | 会计要素识别题用八张卡片区域选择，视觉清晰无黑块，内容正确区分要素与科目，控件支持多选三个，无答案泄漏。 | screenshots/accounting.png |
| investing | 金融投资 | business | text | PASS | none |  | 纯文本写作题，内容正确且无泄漏，控件为多行文本输入，与任务匹配，渲染干净。 | screenshots/investing.png |
| economics | 经济学 | business | regions | PASS | none |  | 供求曲线图正确，S/D 颜色区分清晰，交点区域可点击，无渲染破损或答案泄漏。 | screenshots/economics.png |
| psychology | 心理学 | humanities | regions | FAIL | answer_leakage | answer_leakage | 学生可见的“读图提示”直接列出亮度、音高、疼痛、温度等答案词，并说明注意/记忆/决策非感觉，学生可照抄完成圈选，答案泄漏。 | screenshots/psychology.png |
| philosophy | 哲学 | humanities | regions | FAIL | answer_leakage | answer_leakage, content_mismatch | B选项下方直接标注“给出了可检验的判定条件”，而其他选项标注“未说明”，学生可照抄B，构成答案泄漏；且callout定义与选项标注使题目过于琐碎。 | screenshots/philosophy.png |
| chinese-history | 中国历史 | humanities | order | PASS | none |  | 时间轴SVG线框渲染正常，无默认黑块；朝代顺序正确，order控件与点击排序任务匹配，无答案泄漏，布局干净。 | screenshots/chinese-history.png |
| contract-law | 法律合同 | humanities | regions | PASS | none |  | 合同条款以SVG文本呈现，区域框选控件与圈出标的条款任务匹配，答案键正确且未在学生界面泄漏，渲染无黑块或溢出。 | screenshots/contract-law.png |
| paper-writing | 论文写作 | humanities | regions | PASS | none |  | 区域点击控件与圈选任务匹配，题目文字清晰，无答案泄漏，渲染正常；仅提示语略泛但未构成实质错误。 | screenshots/paper-writing.png |
| critical-thinking | 批判性思维 | humanities | regions | PASS | none |  | 短文与区域标注控件匹配，S1/S4/S5 答案键正确且未在学生界面泄漏；渲染无黑块或溢出，交互可点击。 | screenshots/critical-thinking.png |
| time-management | 时间管理 | humanities | regions | PASS | none |  | 时间块卡片清晰展示计划/实际时长与超载状态，区域选择控件与任务一致，无答案泄漏或渲染问题。 | screenshots/time-management.png |
| public-speaking | 演讲 | humanities | regions | PASS | none |  | 示例稿与圈选区域匹配，重读词答案合理且未在学生界面泄漏；regions 可点击选择，渲染无黑块或溢出，整体可交付。 | screenshots/public-speaking.png |
| piano-theory | 钢琴乐理 | arts | regions | PASS | none |  | 五线谱线间位置正确，高音C（C5）位于第3线与第4线之间，区域可点击且无答案泄漏，渲染无黑块或溢出。 | screenshots/piano-theory.png |
| guitar-chords | 吉他和弦 | arts | regions | FAIL | content_wrong | content_wrong, answer_leakage, control_mismatch, look_task_mismatch | C和弦按法应为2弦1品、4弦2品、5弦3品，图中却标为1弦1品、2弦2品、3弦3品，且顶部数字直接泄露答案；区域标签与弦序错位。 | screenshots/guitar-chords.png |
| photography | 摄影构图 | arts | regions | PASS | none |  | SVG场景为风景照片风格，主体人物居中且红色突出，区域r2正确覆盖主体；regions选择控件与圈出任务匹配，无答案泄漏或渲染问题。 | screenshots/photography.png |
| sketch-perspective | 素描透视 | arts | regions | PASS | none |  | 盒子线稿透视正确，水平棱定义准确，regions 可点击且渲染无黑块，无答案泄漏。 | screenshots/sketch-perspective.png |
| color-theory | 色彩理论 | arts | regions | FAIL | control_mismatch | control_mismatch, answer_leakage, content_wrong | 色相环SVG的12个扇形路径绘制错误，多个扇区角度和位置不连续（如红橙、黄绿等），导致色块与标签错位；regions矩形区域与扇形色块不对应，r01/r03/r… | screenshots/color-theory.png |
| music-theory | 音乐理论 | arts | regions | PASS | answer_leakage | answer_leakage | 读谱提示直接给出C4位置及线间音名，学生可照抄完成C大调音阶定位，答案泄漏；但五线谱视觉与点击区域基本正确。 | screenshots/music-theory.png |
| film-language | 电影镜头语言 | arts | match | FAIL | content_mismatch | content_mismatch, control_mismatch, answer_leakage, trivial | 题目要求给6个镜头示例分类，但只提供A-F字母标签，无任何实际镜头画面或描述，学生无法判断景别；SVG示意图直接标注了远景/全景等答案，且表格已给出每个景别的定… | screenshots/film-language.png |
| calligraphy | 书法 | arts | regions | PASS | none |  | 书法起笔辨认用淡圈标出起笔处，regions 可点击圈选，露锋/藏锋定义与示意一致，无答案泄漏或渲染黑块，整体可交付。 | screenshots/calligraphy.png |
| cooking | 烹饪 | life | text(fallback) | FAIL | control_mismatch | visual_needed_but_text, control_mismatch, content_mismatch | 题目要求圈出菜谱中生熟交叉操作，但实际只给通用文本输入框，无菜谱内容、无圈选区域，用户无法完成圈选动作，属于视觉与控件双重降级。 | screenshots/cooking.png |
| fitness | 健身 | life | regions | PASS | none |  | 俯视站位图清晰展示A并脚直向前、B略宽于髋脚尖外展、C过宽脚尖外展，与深蹲标准站距和脚尖方向一致；区域选择控件匹配题目，无渲染破损或答案泄漏。 | screenshots/fitness.png |
| first-aid | 急救 | life | text(fallback) | FAIL | content_mismatch | content_mismatch, visual_needed_but_text, trivial | 题目要求列出CPR按压频率与深度数值，但内容未提供任何参考数据或图表，仅给通用写作提示，学生无法从材料中获取或核对答案；answer_key的reference… | screenshots/first-aid.png |
| excel | Excel | life | regions | PASS | none |  | 表格渲染清晰，区域可点击，答案键指向含“待确认”的r5c3，callout提示SUM忽略文本，内容与控件匹配，无泄漏或渲染问题。 | screenshots/excel.png |
| gardening | 园艺 | life | regions | FAIL | answer_leakage | answer_leakage | 学生可见的callout直接提示“盆底中央及两侧可见深色小圆孔”，与答案键r4/r5/r6完全对应，用户可照抄，构成答案泄漏。 | screenshots/gardening.png |

owner 围棋固定夹具（go-owner-fixture）：FAIL / content_mismatch / 题目要求点出黑棋大龙仅剩的2个气，但棋盘上黑棋8子被白棋完全包围，实际气数为0，且答案键只标了(9,9)一个点，与“2个气”矛盾；交互要求标记气点但棋盘上无气可标。

## Phase A → Phase B 对比（59 领域）

| 指标 | Phase A | Phase B |
|---|---:|---:|
| overall_pass | 15/59 | 43/59 |
| 平均视觉 visual | 2.19 | 3.73 |
| 平均内容 content | 3.07 | 3.95 |
| 平均控件 control_fit | 2.1 | 4.24 |
| 平均泄漏 leakage | 3.34 | 4.07 |
| 主簇 control_mismatch | 36 | 3 |
| 主簇 content_mismatch | 4 | 8 |
| 主簇 content_wrong | 4 | 1 |
| 主簇 rendering_broken | 1 | 0 |
| 主簇 visual_needed_but_text | 0 | 0 |
| 主簇 answer_leakage | 0 | 5 |
| 主簇 malformed_ui | 0 | 0 |
| 主簇 broken_layout | 0 | 0 |
| 主簇 look_task_mismatch | 0 | 0 |

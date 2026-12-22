# Phase B 失败画廊（剩余失败与已修复证据）

## go-owner-fixture — 围棋对弈（board）

- judge：**PASS** · primary=none · issues= · scores v=5/c=5/cf=5
- 理由：19路围棋棋盘、黑白棋子、星位、坐标均正确；题目要求点出无气黑子，棋盘上4枚黑子被白子紧邻包围，答案与棋形一致；mark交互可点击交叉点，渲染无黑块或溢出。
- 地图项：摆出棋盘气数并数出气
- task：在19路棋盘上点出全部没有气的黑子（共4枚），每点一枚即标出。
- 交互：board；content=["callout","callout","board"]
- board：19x19，pieces=54，pieceTypes=black:#1B2026/white:#F5F7F8
- answer_key：`{"points":[{"x":3,"y":3},{"x":8,"y":3},{"x":13,"y":3},{"x":16,"y":16}]}`
- 渲染：render_check=true，黑子=11，白子=43，点击目标=361，look SVG=1，溢出=false
- 截图：`screenshots/go-owner-fixture.png`，点击后：`screenshots/go-owner-fixture--clicked.png`

## go — 围棋（board）

- judge：**PASS** · primary=none · issues= · scores v=5/c=5/cf=5
- 理由：19路围棋棋盘、黑白棋子、星位、坐标均正确；mark模式可点击交叉点标出无气棋块，答案点与预置棋子不重叠，渲染无黑块或溢出。
- 地图项：在19路棋盘标出气为零的棋块
- task：在19路棋盘上点出所有气为零的棋块，每块点一个代表交叉点。
- 交互：board；content=["markdown","callout","board"]
- board：19x19，pieces=28，pieceTypes=black:#1B2026/white:#F5F7F8
- answer_key：`{"points":[{"x":2,"y":1},{"x":8,"y":7},{"x":14,"y":13},{"x":5,"y":14}]}`
- 渲染：render_check=true，黑子=13，白子=15，点击目标=361，look SVG=1，溢出=false
- 截图：`screenshots/go.png`，点击后：`screenshots/go--clicked.png`

## chess — 国际象棋（board）

- judge：**PASS** · primary=none · issues= · scores v=5/c=5/cf=5
- 理由：8×8棋盘渲染为深浅交替格，无黑块或破损；任务要求点选32个深色格，交互为mark模式且可点击64格，答案键坐标正确，无泄漏。
- 地图项：在棋盘上标出全部深色格
- task：在 8×8 棋盘上点出全部深色格，共 32 格。
- 交互：board；content=["callout","board","callout"]
- board：8x8，pieces=0，pieceTypes=
- answer_key：`{"points":[{"x":0,"y":0},{"x":2,"y":0},{"x":4,"y":0},{"x":6,"y":0},{"x":1,"y":1},{"x":3,"y":1},{"x":5,"y":1},{"x":7,"y":1},{"x":0,"y":2},{"x":2,"y":2},{"x":4,"y":2},{"x":6,"y":2},{"x":1,"y":3},{"x":3,"y":3},{"x":5,"y":3},{"x":7,"y":3},{"x":0,"y":4},{"x":2,"y":`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=64，look SVG=1，溢出=false
- 截图：`screenshots/chess.png`，点击后：`screenshots/chess--clicked.png`

## xiangqi — 中国象棋（board）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=4
- 理由：棋盘为9×10交叉点，河界标签位置正确，棋子颜色区分红黑，渲染无黑块或溢出，交互可点击标记18个河界交叉点，内容与任务一致。
- 地图项：在棋盘图上标出中国象棋的楚河和汉界
- task：在棋盘上点出楚河汉界所在的整条横带：把河界两侧的 18 个交叉点全部标出来。
- 交互：board；content=["markdown","callout","board"]
- board：9x10，pieces=2，pieceTypes=red_ju:#C94C43/black_ju:#1B2026
- answer_key：`{"points":[{"x":0,"y":4},{"x":1,"y":4},{"x":2,"y":4},{"x":3,"y":4},{"x":4,"y":4},{"x":5,"y":4},{"x":6,"y":4},{"x":7,"y":4},{"x":8,"y":4},{"x":0,"y":5},{"x":1,"y":5},{"x":2,"y":5},{"x":3,"y":5},{"x":4,"y":5},{"x":5,"y":5},{"x":6,"y":5},{"x":7,"y":5},{"x":8,"y":`
- 渲染：render_check=true，黑子=1，白子=0，点击目标=90，look SVG=1，溢出=false
- 截图：`screenshots/xiangqi.png`，点击后：`screenshots/xiangqi--clicked.png`

## checkers — 跳棋（board）

- judge：**PASS** · primary=none · issues= · scores v=5/c=5/cf=5
- 理由：10×10棋盘渲染为深浅交替格，深色格坐标与标准国际跳棋一致；mark模式可点击全部50个深色格，无答案泄漏或渲染问题。
- 地图项：圈出标准10×10棋盘上的全部深色格
- task：在标准10×10国际跳棋棋盘上，点出全部深色格。
- 交互：board；content=["callout","board"]
- board：10x10，pieces=0，pieceTypes=dark:#3B2A1A/light:#F2E6D0
- answer_key：`{"points":[{"x":0,"y":0},{"x":2,"y":0},{"x":4,"y":0},{"x":6,"y":0},{"x":8,"y":0},{"x":1,"y":1},{"x":3,"y":1},{"x":5,"y":1},{"x":7,"y":1},{"x":9,"y":1},{"x":0,"y":2},{"x":2,"y":2},{"x":4,"y":2},{"x":6,"y":2},{"x":8,"y":2},{"x":1,"y":3},{"x":3,"y":3},{"x":5,"y":`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=100，look SVG=1，溢出=false
- 截图：`screenshots/checkers.png`，点击后：`screenshots/checkers--clicked.png`

## piano-theory — 钢琴乐理（arts）

- judge：**FAIL** · primary=answer_leakage · issues=answer_leakage · scores v=4/c=5/cf=4
- 理由：学生可见的callout直接写明“中央C位于高音谱表下方第一条加线上”，而r7正是该位置，答案被直接泄露，学生无需读谱即可照抄。
- 地图项：在高音谱表上标出中央C的位置
- task：在高音谱表上点出中央C（C4）的位置。
- 交互：regions；content=["regions","markdown","callout","svg"]
- answer_key：`{"regions":["r7"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/piano-theory.png`

## color-theory — 色彩理论（arts）

- judge：**FAIL** · primary=answer_leakage · issues=answer_leakage, content_wrong, visual_needed_but_text · scores v=2/c=2/cf=4
- 理由：callout 直接写出“三原色是红、黄、蓝，彼此相隔120°”，学生可照抄答案；且色相环未填充实际色相，只有角度刻度，视觉上不是标准色相环。
- 地图项：在标准色相环标出三原色
- task：在标准色相环上点出红、黄、蓝三原色所在的三个色相区。
- 交互：regions；content=["regions","callout","svg"]
- answer_key：`{"regions":["h0","h120","h240"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/color-theory.png`

## music-theory — 音乐理论（arts）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=4
- 理由：五线谱与音符绘制正确，线音/间音定义准确，regions 可点击且答案键与线音位置一致，无泄漏或渲染问题。
- 地图项：圈出五线谱上高音谱号的全部线音
- task：在高音谱号五线谱上，圈出全部线音（五条线上的音）。
- 交互：regions；content=["regions","callout","svg"]
- answer_key：`{"regions":["n1","n3","n5","n7"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/music-theory.png`

## electronic-circuit — 电子电路（stem）

- judge：**FAIL** · primary=content_mismatch · issues=content_mismatch, control_mismatch · scores v=4/c=3/cf=4
- 理由：地图项要求“圈出色环对应数字”，但task只让圈前三个色环，未要求写出数字；callout提示“对照上表写出数字”但无上表且交互为regions，无法写数字。
- 地图项：圈出电阻色环的每一圈对应数字
- task：在图中圈出四环电阻的前三个色环。
- 交互：regions；content=["regions","markdown","callout"]
- answer_key：`{"regions":["band1","band2","band3"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/electronic-circuit.png`

## photography — 摄影构图（arts）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=4
- 理由：示例照片为风景场景，九宫格叠加正确，区域可点击且渲染无黑块；但主体/陪体/前景/背景的答案区域与画面元素对应关系不够精确，存在一定主观性。
- 地图项：在示例照片上标出主体、陪体、前景、背景
- task：在示例照片上依次点出主体、陪体、前景、背景各一处。
- 交互：regions；content=["regions","markdown","callout","svg"]
- answer_key：`{"regions":["r5","r4","r8","r2"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/photography.png`

## english-grammar — 英语语法（language）

- judge：**PASS** · primary=none · issues= · scores v=4/c=5/cf=5
- 理由：英语词性圈选任务，regions 控件与题目匹配，26 个词均可点击，答案键正确且未在学生界面泄漏。callout 和表格提供有效提示，无渲染破损。
- 地图项：圈出句中所有名词
- task：圈出下面句子中所有名词（共9个），只圈名词，不圈其他词。
- 交互：regions；content=["regions","callout","table"]
- answer_key：`{"regions":["r2","r5","r8","r10","r12","r15","r18","r23","r26"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/english-grammar.png`

## japanese-kana — 日语五十音（language）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=4
- 理由：五十音图SVG线框清晰无黑块，あ行留空配合文本输入框，内容正确且未泄露答案，控件与默写任务匹配。
- 地图项：在平假名表中抄出あ行五个字
- task：按あ行顺序，在横线上默写平假名あ行五个字，并读对全部清音。
- 交互：text；content=["callout","svg"]
- answer_key：`{"key_points":["五个假名依次为 あ、い、う、え、お","顺序为あ段→い段→う段→え段→お段","五个音均为清音，分别读 a、i、u、e、o"],"reference_answer":"あ い う え お","rubric":["五个平假名全部写出且顺序正确","字形为平假名而非片假名或罗马字","朗读时五个清音发音清楚、无浊音化"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/japanese-kana.png`

## chinese-history — 中国历史（humanities）

- judge：**PASS** · primary=none · issues= · scores v=4/c=5/cf=5
- 理由：时间轴SVG清晰，五个彩色圆点对应槽位，无默认黑色填充块；排序控件与任务一致，答案键正确且未在学生界面泄漏。
- 地图项：按时间先后排列夏、商、周、秦、汉五个朝代名
- task：按时间先后点击排列夏、商、周、秦、汉五个朝代名。
- 交互：order；content=["callout","svg"]
- answer_key：`{"order":["夏","商","周","秦","汉"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/chinese-history.png`

## calligraphy — 书法（arts）

- judge：**FAIL** · primary=content_mismatch · issues=content_mismatch, answer_leakage, trivial · scores v=2/c=2/cf=3
- 理由：米字格中未绘制“永”字，仅显示空白格和编号圆圈，学生无法判断起笔点位置；8个答案区域全部为正确答案，仅2个干扰项，且无字形参照，题目近乎无意义。
- 地图项：圈出米字格中的起笔点
- task：在米字格中圈出“永”字八笔各自的起笔点，共八处。
- 交互：regions；content=["regions","callout","svg"]
- answer_key：`{"regions":["p1","p2","p3","p4","p5","p6","p7","p8"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/calligraphy.png`


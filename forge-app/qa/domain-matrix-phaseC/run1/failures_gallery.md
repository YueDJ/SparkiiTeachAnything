# Phase B 失败画廊（剩余失败与已修复证据）

## go-owner-fixture — 围棋对弈（board）

- judge：**FAIL** · primary=content_mismatch · issues=content_mismatch, control_mismatch · scores v=5/c=2/cf=2
- 理由：题目要求点出黑棋大龙仅剩的2个气，但棋盘上黑棋8子被白棋完全包围，实际气数为0，且答案键只标了(9,9)一个点，与“2个气”矛盾；交互要求标记气点但棋盘上无气可标。
- 地图项：摆出棋盘气数并数出气
- task：在19路棋盘上点出黑棋大龙仅剩的2个气，并数出气数。
- 交互：board；content=["callout","callout","board"]
- board：19x19，pieces=20，pieceTypes=black:#1B2026/white:#F5F7F8
- answer_key：`{"points":[{"x":9,"y":9}]}`
- 渲染：render_check=true，黑子=8，白子=12，点击目标=361，look SVG=1，溢出=false
- 截图：`screenshots/go-owner-fixture.png`，点击后：`screenshots/go-owner-fixture--clicked.png`

## go — 围棋（board）

- judge：**PASS** · primary=none · issues= · scores v=5/c=5/cf=5
- 理由：19路围棋棋盘、黑白棋子颜色正确，红圈标记黑子，交互为标记模式，答案键仅隐藏判分用，无泄漏。
- 地图项：在棋盘图上圈出指定黑子的气
- task：在棋盘上圈出被红圈标出的那颗黑子的全部气（相邻空交叉点）。
- 交互：board；content=["callout","board"]
- board：19x19，pieces=4，pieceTypes=black:#1B2026/white:#F5F7F8
- answer_key：`{"points":[{"x":9,"y":10}]}`
- 渲染：render_check=true，黑子=1，白子=3，点击目标=361，look SVG=1，溢出=false
- 截图：`screenshots/go.png`，点击后：`screenshots/go--clicked.png`

## chess — 国际象棋（board）

- judge：**FAIL** · primary=content_mismatch · issues=content_mismatch, answer_leakage · scores v=5/c=2/cf=5
- 理由：地图项要求写5个词并标出最说不清的那个，但task变成国际象棋王翼易位落点，完全无关。callout直接说明王走两格、车落内侧，等于给出答案。
- 地图项：写出这个方向里你能说清的 5 个词，标出最说不清的那个
- task：在棋盘上点出白方王翼易位后白王和白车应到达的两个格子。
- 交互：board；content=["board","callout","markdown"]
- board：8x8，pieces=3，pieceTypes=wk:#F5F7F8/wr:#F5F7F8/bk:#1B2026
- answer_key：`{"points":[{"x":6,"y":7},{"x":5,"y":7}]}`
- 渲染：render_check=true，黑子=1，白子=2，点击目标=64，look SVG=1，溢出=false
- 截图：`screenshots/chess.png`，点击后：`screenshots/chess--clicked.png`

## xiangqi — 中国象棋（board）

- judge：**FAIL** · primary=content_mismatch · issues=content_mismatch, content_wrong, control_mismatch, look_task_mismatch · scores v=2/c=2/cf=2
- 理由：题目要求标出九宫和河界，但task只要求点九宫16个交叉点，完全遗漏河界；且九宫每端应为9个交叉点，答案键每端只列8个（缺4,0和4,9），共16个而非18个，内容与答案均错误。
- 地图项：在棋盘上标出九宫和河界
- task：在棋盘上点出九宫内的全部交叉点，共16个。
- 交互：board；content=["markdown","callout","board"]
- board：9x10，pieces=2，pieceTypes=red_king:#C94C43/black_king:#1B2026
- answer_key：`{"points":[{"x":3,"y":0},{"x":5,"y":0},{"x":3,"y":1},{"x":4,"y":1},{"x":5,"y":1},{"x":3,"y":2},{"x":4,"y":2},{"x":5,"y":2},{"x":3,"y":7},{"x":4,"y":7},{"x":5,"y":7},{"x":3,"y":8},{"x":4,"y":8},{"x":5,"y":8},{"x":3,"y":9},{"x":5,"y":9}]}`
- 渲染：render_check=true，黑子=1，白子=0，点击目标=90，look SVG=1，溢出=false
- 截图：`screenshots/xiangqi.png`，点击后：`screenshots/xiangqi--clicked.png`

## checkers — 跳棋（board）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=4
- 理由：10×10棋盘渲染为深浅交替格，左上角浅色，符合国际跳棋规则；mark模式可点选全部深色格与底线格，控件与任务匹配，无答案泄漏或渲染问题。
- 地图项：在棋盘上标出深色格与两侧底线
- task：在10×10国际跳棋棋盘上，点出全部深色格与双方底线格。
- 交互：board；content=["markdown","callout","board"]
- board：10x10，pieces=0，pieceTypes=
- answer_key：`{"points":[{"x":1,"y":0},{"x":3,"y":0},{"x":5,"y":0},{"x":7,"y":0},{"x":9,"y":0},{"x":0,"y":1},{"x":2,"y":1},{"x":4,"y":1},{"x":6,"y":1},{"x":8,"y":1},{"x":1,"y":2},{"x":3,"y":2},{"x":5,"y":2},{"x":7,"y":2},{"x":9,"y":2},{"x":0,"y":3},{"x":2,"y":3},{"x":4,"y":`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=100，look SVG=1，溢出=false
- 截图：`screenshots/checkers.png`，点击后：`screenshots/checkers--clicked.png`

## piano-theory — 钢琴乐理（arts）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=4
- 理由：五线谱线间位置正确，高音C（C5）位于第3线与第4线之间，区域可点击且无答案泄漏，渲染无黑块或溢出。
- 地图项：在高音谱表标出高音C所在的线间位置
- task：在高音谱表上点出高音C（C5）所在的线间位置。
- 交互：regions；content=["regions","callout","svg"]
- answer_key：`{"regions":["space_3_4"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/piano-theory.png`

## color-theory — 色彩理论（arts）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, answer_leakage, content_wrong · scores v=2/c=3/cf=2
- 理由：色相环SVG的12个扇形路径绘制错误，多个扇区角度和位置不连续（如红橙、黄绿等），导致色块与标签错位；regions矩形区域与扇形色块不对应，r01/r03/r07的矩形框无法准确圈选红黄蓝三原色；task直接写明'红、黄、蓝'泄露答案。
- 地图项：在色相环上圈出三原色
- task：在色相环上圈出三原色（红、黄、蓝）对应的三个色块。
- 交互：regions；content=["regions","markdown","callout","svg"]
- answer_key：`{"regions":["r01","r03","r07"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/color-theory.png`

## music-theory — 音乐理论（arts）

- judge：**PASS** · primary=answer_leakage · issues=answer_leakage · scores v=4/c=4/cf=4
- 理由：读谱提示直接给出C4位置及线间音名，学生可照抄完成C大调音阶定位，答案泄漏；但五线谱视觉与点击区域基本正确。
- 地图项：标出C大调音阶在谱表上的七个音
- task：在高音谱表上点出C大调音阶的七个音（C4到B4），每个音只点一次。
- 交互：regions；content=["regions","callout","svg"]
- answer_key：`{"regions":["r1","r2","r3","r4","r5","r6","r7"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/music-theory.png`

## electronic-circuit — 电子电路（stem）

- judge：**PASS** · primary=none · issues=other · scores v=4/c=4/cf=4
- 理由：色环电阻绘制正确，色环颜色区分清晰，regions 可点击圈选，干扰项为电阻本体。但 validation_errors 提示所有区域均为答案，全选即对，缺少有效干扰区域，影响区分度。
- 地图项：圈出四个色环电阻的色环位置
- task：在图中圈出四个色环电阻各自的色环位置（每个电阻圈出全部色环，不要圈电阻本体）。
- 交互：regions；content=["regions","callout","svg"]
- answer_key：`{"regions":["r1_band1","r1_band2","r1_band3","r1_band4","r2_band1","r2_band2","r2_band3","r2_band4","r3_band1","r3_band2","r3_band3","r3_band4","r4_band1","r4_band2","r4_band3","r4_band4"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/electronic-circuit.png`

## photography — 摄影构图（arts）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=5
- 理由：SVG场景为风景照片风格，主体人物居中且红色突出，区域r2正确覆盖主体；regions选择控件与圈出任务匹配，无答案泄漏或渲染问题。
- 地图项：圈出一张照片中最显眼的主体位置
- task：在下方照片中，圈出最显眼的主体位置。
- 交互：regions；content=["regions","markdown","callout","svg"]
- answer_key：`{"regions":["r2"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/photography.png`

## english-grammar — 英语语法（language）

- judge：**PASS** · primary=none · issues= · scores v=4/c=5/cf=5
- 理由：五句英文句子清晰呈现，15个可点击区域覆盖主语、谓语动词及干扰项，控件与圈选任务匹配，无答案泄漏或渲染问题。
- 地图项：圈出句中的主语和谓语动词
- task：在下方五个句子中，圈出每句的主语和谓语动词。
- 交互：regions；content=["regions","callout","table"]
- answer_key：`{"regions":["s1_subject","s1_verb","s2_subject","s2_verb","s3_subject","s3_verb","s4_subject","s4_verb","s5_subject","s5_verb"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/english-grammar.png`

## japanese-kana — 日语五十音（language）

- judge：**FAIL** · primary=control_mismatch · issues=visual_needed_but_text, control_mismatch, content_mismatch · scores v=2/c=3/cf=2
- 理由：五十音默写应提供假名书写格或五十音表，实际只有文本框和提示callout，无任何假名视觉载体；task要求逐字标浊音但控件仅自由文本，无法逐字对应，且answer_key只列か/さ/た三行，与“按行写五个假名”的完整五十音范围不一致。
- 地图项：按行写出平假名清音的五个假名
- task：按行写出平假名清音的五个假名，并在每个假名后标出对应的浊音。
- 交互：text；content=["callout"]
- answer_key：`{"key_points":["か行：か き く け こ → が ぎ ぐ げ ご","さ行：さ し す せ そ → ざ じ ず ぜ ぞ","た行：た ち つ て と → だ ぢ づ で ど"],"reference_answer":"か行：か き く け こ → が ぎ ぐ げ ご\nさ行：さ し す せ そ → ざ じ ず ぜ ぞ\nた行：た ち つ て と → だ ぢ づ で ど","rubric":["每行清音五个假名齐全且顺序正确","每行浊音与清音一一对应","假名书写清晰，行别标注正确"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=0，溢出=false
- 截图：`screenshots/japanese-kana.png`

## chinese-history — 中国历史（humanities）

- judge：**PASS** · primary=none · issues= · scores v=4/c=5/cf=5
- 理由：时间轴SVG线框渲染正常，无默认黑块；朝代顺序正确，order控件与点击排序任务匹配，无答案泄漏，布局干净。
- 地图项：在时间轴上按先后排列中国主要朝代
- task：把下方打乱的十个朝代名按时间先后依次点击排列，完成一条从夏到清的时间轴。
- 交互：order；content=["callout","markdown","svg"]
- answer_key：`{"order":["夏","商","周","秦","汉","唐","宋","元","明","清"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/chinese-history.png`

## calligraphy — 书法（arts）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=5
- 理由：书法起笔辨认用淡圈标出起笔处，regions 可点击圈选，露锋/藏锋定义与示意一致，无答案泄漏或渲染黑块，整体可交付。
- 地图项：圈出示范中的露锋起笔
- task：在示范图中圈出所有露锋起笔的笔画起笔处。
- 交互：regions；content=["regions","callout","svg","markdown"]
- answer_key：`{"regions":["r1","r3","r6"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/calligraphy.png`


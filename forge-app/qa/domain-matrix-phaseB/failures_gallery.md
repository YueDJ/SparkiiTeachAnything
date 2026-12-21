# Phase B 失败画廊（剩余失败与已修复证据）

## go-owner-fixture — 围棋对弈（board）

- judge：**FAIL** · primary=content_wrong · issues=content_wrong, answer_leakage, control_mismatch · scores v=2/c=2/cf=2
- 理由：黑棋整块实际气为(2,2),(5,2),(2,5),(5,5)四个角点，但棋盘上这些位置被白棋占据，气点应为(2,3),(5,3),(3,2),(4,2)等空交叉点；答案键坐标与棋子布局矛盾，且红圈已标出黑棋位置，答案泄漏。
- 地图项：摆出棋盘气数并数出气
- task：在棋盘上点出黑棋整块的所有气，共 4 处。
- 交互：board；content=["callout","board","markdown"]
- board：9x9，pieces=12，pieceTypes=black:#1B2026/white:#F5F7F8
- answer_key：`{"points":[{"x":2,"y":2},{"x":5,"y":2},{"x":2,"y":5},{"x":5,"y":5}]}`
- 渲染：render_check=true，黑子=4，白子=8，点击目标=81，look SVG=1，溢出=false
- 截图：`screenshots/go-owner-fixture.png`，点击后：`screenshots/go-owner-fixture--clicked.png`

## go — 围棋（board）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=4
- 理由：9×9围棋棋盘、黑白棋子、交叉点落子、星位与围空说明均正确；交互支持切换黑白方并落子，渲染无黑块或溢出，无答案泄漏。
- 地图项：在棋盘上正确摆出围棋棋具
- task：在 9×9 棋盘上摆出 5 颗黑子和 5 颗白子，并让黑白双方各围出 1 个空点。
- 交互：board；content=["callout","board","callout"]
- board：9x9，pieces=0，pieceTypes=black:#1B2026/white:#F5F7F8
- answer_key：`{"points":[{"side":"black","x":1,"y":1},{"side":"black","x":2,"y":1},{"side":"black","x":3,"y":1},{"side":"black","x":2,"y":0},{"side":"black","x":2,"y":2},{"side":"white","x":5,"y":5},{"side":"white","x":6,"y":5},{"side":"white","x":7,"y":5},{"side":"white","`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=81，look SVG=1，溢出=false
- 截图：`screenshots/go.png`，点击后：`screenshots/go--clicked.png`

## chess — 国际象棋（board）

- judge：**PASS** · primary=none · issues= · scores v=5/c=5/cf=5
- 理由：8×8棋盘、黑白棋子glyph与初始坐标均正确，白方在下黑方在上，可切换执子方并落子，渲染无黑块或溢出，无答案泄漏。
- 地图项：在棋盘上摆出国际象棋标准初始局面
- task：在空棋盘上摆出国际象棋标准初始局面：白方在下方、黑方在上方，共32枚棋子。
- 交互：board；content=["markdown","callout","board"]
- board：8x8，pieces=0，pieceTypes=wK:#F5F7F8/wQ:#F5F7F8/wR:#F5F7F8/wB:#F5F7F8/wN:#F5F7F8/wP:#F5F7F8/bK:#1B2026/bQ:#1B2026/bR:#1B2026/bB:#1B2026/bN:#1B2026/bP:#1B2026
- answer_key：`{"points":[{"side":"black","type":"bR","x":0,"y":0},{"side":"black","type":"bN","x":1,"y":0},{"side":"black","type":"bB","x":2,"y":0},{"side":"black","type":"bQ","x":3,"y":0},{"side":"black","type":"bK","x":4,"y":0},{"side":"black","type":"bB","x":5,"y":0},{"s`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=64，look SVG=1，溢出=false
- 截图：`screenshots/chess.png`，点击后：`screenshots/chess--clicked.png`

## xiangqi — 中国象棋（board）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=4
- 理由：棋盘为9×10交点、木纹主题，红黑棋子颜色与汉字正确，九宫/河界已标注；兵位坐标与答案一致，交互可点击标记，无答案泄漏或渲染破损。
- 地图项：在棋盘图上标出九宫、河界与兵位
- task：在棋盘上点出全部 10 个兵位（红兵 5 个、黑卒 5 个），点完提交。
- 交互：board；content=["markdown","callout","board"]
- board：9x10，pieces=22，pieceTypes=red_rook:#C94C43/red_horse:#C94C43/red_elephant:#C94C43/red_advisor:#C94C43/red_king:#C94C43/red_cannon:#C94C43/red_pawn:#C94C43/black_rook:#1B2026/black_horse:#1B2026/black_elephant:#1B2026/black_advisor:#1B2026/black_king:#1B2026/black_cannon:#1B2026/black_pawn:#1B2026
- answer_key：`{"points":[{"x":0,"y":3},{"x":2,"y":3},{"x":4,"y":3},{"x":6,"y":3},{"x":8,"y":3},{"x":0,"y":6},{"x":2,"y":6},{"x":4,"y":6},{"x":6,"y":6},{"x":8,"y":6}]}`
- 渲染：render_check=true，黑子=11，白子=0，点击目标=90，look SVG=1，溢出=false
- 截图：`screenshots/xiangqi.png`，点击后：`screenshots/xiangqi--clicked.png`

## checkers — 跳棋（board）

- judge：**FAIL** · primary=content_wrong · issues=content_wrong, control_mismatch, domain_bias · scores v=2/c=2/cf=3
- 理由：跳棋不是8×8国际跳棋棋盘，而是六角星形棋盘；黑方16枚起始位置坐标完全错误，且棋盘主题用checker格子，属于把跳棋画成国际跳棋。
- 地图项：在棋盘图上标出16枚棋子的起始位置
- task：在8×8跳棋棋盘上，用黑子标出黑方16枚棋子的起始位置。
- 交互：board；content=["markdown","board","callout"]
- board：8x8，pieces=0，pieceTypes=black:#1B2026/white:#F5F7F8
- answer_key：`{"points":[{"side":"black","x":1,"y":0},{"side":"black","x":3,"y":0},{"side":"black","x":5,"y":0},{"side":"black","x":7,"y":0},{"side":"black","x":0,"y":1},{"side":"black","x":2,"y":1},{"side":"black","x":4,"y":1},{"side":"black","x":6,"y":1},{"side":"black","`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=64，look SVG=1，溢出=false
- 截图：`screenshots/checkers.png`，点击后：`screenshots/checkers--clicked.png`

## piano-theory — 钢琴乐理（arts）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch · scores v=4/c=4/cf=3
- 理由：regions的label仍为“区域1-9”而非音名，用户点击时看不到E4/F4等音名，无法完成“标出音名”的练习目标；虽覆盖五线四间，但交互反馈与题目要求不匹配。
- 地图项：在五线谱上标出高音谱表各线各间音名
- task：在高音谱表上依次点出五条线和四个间对应的音名位置（从下到上：E4、F4、G4、A4、B4、C5、D5、E5、F5）。
- 交互：regions；content=["regions","callout","svg"]
- answer_key：`{"regions":["line1","space1","line2","space2","line3","space3","line4","space4","line5"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/piano-theory.png`

## color-theory — 色彩理论（arts）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, visual_needed_but_text · scores v=3/c=4/cf=3
- 理由：题目要求默写十二色相环顺序，但交互仅为文本框，未提供可点击/拖拽的色相环区域或色块选择，无法真正检验空间顺序；SVG 仅为静态示意，未标注十二色相位置，视觉与交互不匹配。
- 地图项：默写十二色相环各色名称及顺序
- task：按顺时针顺序，从红开始默写十二色相环的十二个色相名称。
- 交互：text；content=["callout","table","svg"]
- answer_key：`{"key_points":["红","红橙","橙","黄橙","黄","黄绿","绿","蓝绿","蓝","蓝紫","紫","红紫"],"reference_answer":"红、红橙、橙、黄橙、黄、黄绿、绿、蓝绿、蓝、蓝紫、紫、红紫","rubric":["共写出十二个色相名称","顺序从红开始并沿顺时针排列","三原色、三间色、六复色名称准确"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/color-theory.png`

## music-theory — 音乐理论（arts）

- judge：**FAIL** · primary=content_wrong · issues=content_wrong, answer_leakage, control_mismatch · scores v=2/c=2/cf=3
- 理由：键盘图只画了10个连续白键，缺少黑键分组，无法判断C大调音名位置；答案键k1-k7直接对应前7个白键，与真实键盘C-D-E-F-G-A-B的间隔规律不符，且答案键泄露了正确位置。
- 地图项：在白键盘图里标出C大调的音名位置
- task：在下方白键盘图中，点出C大调音阶的七个音名位置（含C、D、E、F、G、A、B各一处）。
- 交互：regions；content=["regions","callout","markdown"]
- answer_key：`{"regions":["k1","k2","k3","k4","k5","k6","k7"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/music-theory.png`

## electronic-circuit — 电子电路（stem）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=4
- 理由：色环电阻SVG颜色与选项对应正确，表格和读数方法准确，选择题可完成判分，无答案泄漏或渲染问题。
- 地图项：读出电阻色环的标称阻值与误差
- task：根据图中四只电阻的色环，选出与色环完全对应的一组标称阻值与误差。
- 交互：choice；content=["markdown","table","callout","svg"]
- answer_key：`{"choice":"R1=1kΩ±5%，R2=22Ω±5%，R3=33kΩ±10%，R4=10kΩ±10%"}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/electronic-circuit.png`

## photography — 摄影构图（arts）

- judge：**PASS** · primary=none · issues= · scores v=5/c=5/cf=5
- 理由：三分线取景框SVG正确，无默认黑色填充；regions交互可多选四个交点，答案键与任务一致，无泄漏，渲染干净。
- 地图项：用三分线标出画面主体位置
- task：在下方取景框示意图中，用三分线标出主体应放置的四个交点位置。
- 交互：regions；content=["regions","markdown","callout","svg"]
- answer_key：`{"regions":["p1","p2","p3","p4"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/photography.png`

## english-grammar — 英语语法（language）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=4
- 理由：句子成分标注用 regions 点击选择，主语 r3、谓语 r4 正确，渲染无黑块或溢出，无答案泄漏。
- 地图项：标出给定句子里的主语和谓语
- task：在下方句子中，点出主语和谓语各一处。
- 交互：regions；content=["regions","callout","table"]
- answer_key：`{"regions":["r3","r4"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/english-grammar.png`

## japanese-kana — 日语五十音（language）

- judge：**PASS** · primary=none · issues= · scores v=4/c=5/cf=4
- 理由：日语五十音默写用callout+表格+文本框合适，无渲染问题，无答案泄漏，内容正确。
- 地图项：写出五段元音对应的平假名
- task：按 a・i・u・e・o 的顺序，写出五个元音对应的平假名。
- 交互：text；content=["callout","table"]
- answer_key：`{"key_points":["あ","い","う","え","お"],"reference_answer":"あ い う え お","rubric":["五个平假名齐全且顺序为 a・i・u・e・o","每个平假名书写正确，无片假名或罗马字混入"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=0，溢出=false
- 截图：`screenshots/japanese-kana.png`

## chinese-history — 中国历史（humanities）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=4
- 理由：表格控件适合填写朝代起止年份，内容与地图项一致，无答案泄漏，渲染正常。
- 地图项：写出秦至清各朝代起止年份
- task：按朝代先后，在表格中填写秦至清各朝代的起止年份。
- 交互：table；content=["callout","table"]
- answer_key：`{"cells":[{"c":1,"r":0,"value":"前221"},{"c":2,"r":0,"value":"前207"},{"c":1,"r":1,"value":"前202"},{"c":2,"r":1,"value":"220"},{"c":1,"r":2,"value":"220"},{"c":2,"r":2,"value":"280"},{"c":1,"r":3,"value":"266"},{"c":2,"r":3,"value":"420"},{"c":1,"r":4,"value":"4`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=0，溢出=false
- 截图：`screenshots/chinese-history.png`

## calligraphy — 书法（arts）

- judge：**PASS** · primary=none · issues= · scores v=4/c=4/cf=4
- 理由：书法领域使用田字格画布和笔工具合适，八种笔画SVG线框无默认黑块，渲染正常，无答案泄漏，任务与地图项一致。
- 地图项：写出楷书八种基本笔画的名称
- task：对照字帖，在画板上独立临写一页楷书，并写出八种基本笔画的名称。
- 交互：canvas；content=["markdown","svg"]
- answer_key：`{"rubric":["能独立临写一页楷书，笔画形态基本符合字帖。","笔顺合理，结构匀称。","能正确写出八种基本笔画名称：点、横、竖、撇、捺、提、折、钩。"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/calligraphy.png`


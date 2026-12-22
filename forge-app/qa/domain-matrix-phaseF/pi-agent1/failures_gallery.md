# Phase B 失败画廊（剩余失败与已修复证据）

## go-owner-fixture — 围棋对弈（board）

- judge：**PASS** · primary=other · issues=other · scores v=4/c=4/cf=4
- 理由：9路棋盘黑白棋子与气点标记正确，答案键(3,5)(6,5)(5,3)(5,6)与盘面一致；但design.goal写19路与9路棋盘不符，且渲染观测board_rendered_white=0与4枚白子矛盾。
- 地图项：摆出棋盘气数并数出气
- task：在棋盘上标出黑棋这一块的全部气点（每个气点点击一次）
- 交互：board；content=["callout","board","markdown"]
- board：9x9，pieces=8，pieceTypes=black:#1B2026/white:#F4F1E6/mark:#2F7FD8
- answer_key：`{"points":[{"side":"black","x":3,"y":5},{"side":"black","x":6,"y":5},{"side":"black","x":5,"y":3},{"side":"black","x":5,"y":6}]}`
- 渲染：render_check=true，黑子=4，白子=0，点击目标=81，look SVG=1，溢出=false
- 截图：`screenshots/go-owner-fixture.png`，点击后：`screenshots/go-owner-fixture--clicked.png`

## piano-theory — 钢琴乐理（arts）

- judge：**FAIL** · primary=content_wrong · issues=content_wrong, content_mismatch, other · scores v=2/c=2/cf=3
- 理由：高音谱表缺G谱号，且无下加一线；中央C应在下加一线，图中r1符头在第五线(cy190)而非下加一线，答案键r1错误；题面称带下加线但图无。
- 地图项：在高音谱表上圈出中央C的位置
- task：在高音谱表上圈出中央C（C4）所在的符头位置
- 交互：regions；content=["regions","callout","markdown"]
- answer_key：`{"regions":["r1"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/piano-theory.png`

## color-theory — 色彩理论（arts）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, content_mismatch · scores v=4/c=3/cf=3
- 理由：色相环12扇区但仅10个矩形热区，s1/s5/s9对应黄/红/蓝，热区与扇区错位且缺2个；题面要求圈出色相，控件只能点编号矩形，无法真正圈选。
- 地图项：在色相环上圈出红黄蓝三个色相
- task：在色相环上圈出红、黄、蓝三个色相
- 交互：regions；content=["regions","markdown","callout"]
- answer_key：`{"regions":["s1","s5","s9"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/color-theory.png`


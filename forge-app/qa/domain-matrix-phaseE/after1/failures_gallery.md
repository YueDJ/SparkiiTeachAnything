# Phase B 失败画廊（剩余失败与已修复证据）

## go-owner-fixture — 围棋对弈（board）

- judge：**FAIL** · primary=content_mismatch · issues=content_mismatch, content_wrong, look_task_mismatch · scores v=4/c=2/cf=3
- 理由：棋盘为19路且goal写19路，与9路目标不符；题问“气数为1的空点”，但answer_key(2,3)(3,2)(4,2)是黑棋块的气而非空点，且黑块实际气为(2,3)(3,2)(4,2)(5,3)(6,4)(7,5)(8,6)(9,7)(9,8)(9,9)等，答案错误。
- 地图项：摆出棋盘气数并数出气
- task：在棋盘上点出所有气数为 1 的空点（共 3 个）。
- 交互：board；content=["markdown","callout","board"]
- board：19x19，pieces=36，pieceTypes=black:#1B2026/white:#F5F7F8
- answer_key：`{"points":[{"x":2,"y":3},{"x":3,"y":2},{"x":4,"y":2}]}`
- 渲染：render_check=true，黑子=18，白子=18，点击目标=361，look SVG=1，溢出=false
- 截图：`screenshots/go-owner-fixture.png`，点击后：`screenshots/go-owner-fixture--clicked.png`

## piano-theory — 钢琴乐理（arts）

- judge：**PASS** · primary=other · issues=other · scores v=3/c=4/cf=4
- 理由：谱表线/间与下加一线位置正确，r6对应下加一线即C4，8个可点区域可用；但缺高音谱号，且r6/r7/r8同y=212重叠，r7/r8无对应谱位，易误选。
- 地图项：在高音谱表上圈出中央C的位置
- task：在高音谱表上圈出中央C（C4）的位置。
- 交互：regions；content=["regions","markdown","callout","svg","table"]
- answer_key：`{"regions":["r6"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/piano-theory.png`

## color-theory — 色彩理论（arts）

- judge：**FAIL** · primary=content_wrong · issues=content_wrong, content_mismatch · scores v=4/c=2/cf=3
- 理由：色相环12扇区已填色，但答案键h12/h3/h8对应红/黄/蓝位置与图中色块不符（h3为黄、h8为蓝紫），且regions圆圈与扇区错位，用户按颜色选会被判错。
- 地图项：在色相环上圈出红黄蓝三个色相
- task：在色相环上圈出红、黄、蓝三个色相。
- 交互：regions；content=["regions","markdown","callout","svg"]
- answer_key：`{"regions":["h12","h3","h8"]}`
- 渲染：render_check=true，黑子=0，白子=0，点击目标=0，look SVG=2，溢出=false
- 截图：`screenshots/color-theory.png`


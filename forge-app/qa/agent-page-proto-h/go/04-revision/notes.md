教学思路：回应学习者「没听懂，换个例子」，把原来的白棋三子横排局面换成更直观的“单子被围”——9 路棋盘中央一颗白子 (4,4)，黑棋占住上 (4,3)、左 (3,4)、右 (5,4)，唯一剩下的气是下方 (4,5)。棋盘上方新增一句话规则 + 小图示（白子四个相邻空点即 4 气，被占住的不算），并明确“气被占满 = 被提走”。

交互：点击空交叉点选中（可重选），点“提交答案”通过 window.sparky.submit 提交 board 载荷；页内 #page-feedback 渲染判分反馈并回发 feedback_rendered；通过后显示一条“相连棋块共享气”的延伸提示（不新增整页内容）。保留统一 learner-feedback 输入/发送通道与确认文案。

正确性自查：白子 (4,4) 的四个相邻点为 (4,3)黑、(3,4)黑、(5,4)黑、(4,5)空 → 气数 = 1，唯一气 (4,5)；黑落 (4,5) 后白子气为 0，被提走，且黑子自身有气（(4,6)、(3,5)、(5,5) 等），非自杀。答案键、verifier.spec、qa_driver.correct 均为 (4,5)；qa_driver.wrong 点 (2,4) 是初始存在的空点，与白子不相邻，必判错；correct 从错误状态可点击替换。页面未在提交前标注答案点。

来源：Wikipedia · Rules of Go（https://en.wikipedia.org/wiki/Rules_of_Go）；Sensei's Library · Liberty（https://senseis.xmp.net/?Liberty）。
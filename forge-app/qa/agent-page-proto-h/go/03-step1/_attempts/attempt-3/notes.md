教学思路：先用一句话给出“气=上下左右相邻空点，整块共享；气为0即被提走”，再在 9 路棋盘上摆出白棋三子横排（C5/D5/E5）被黑棋三面围住的局面，让学习者点击白棋的最后一气，落子即提子。

局面与答案核对（0-based 坐标，x 向右、y 向下）：
- 白块：C5(2,5)、D5(3,5)、E5(4,5)。
- 黑棋：C4(2,4)、D4(3,4)、E4(4,4)（上方）；B5(1,5)（左）；F5(5,5)（右）；C6(2,6)、E6(4,6)（下方两侧）。
- 白块相邻空点逐一枚举：C5 的上下左右为 (2,4)黑、(2,6)黑、(1,5)黑、(3,5)白；D5 为 (3,4)黑、(3,6)空、(2,5)白、(4,5)白；E5 为 (4,4)黑、(4,6)黑、(3,5)白、(5,5)黑。→ 白块唯一气 = D6(3,6)，共 1 气。
- 黑棋落 D6(3,6) 后白块气为 0，被提走；该点本身与黑棋 C6/E6/D5 相邻，落子后黑棋有气，非自杀。答案键 (3,6) 与 verifier.spec 完全一致，且该点不在任何棋子列表中，初始 DOM 中存在可点击的 [data-pt="3,6"]。

qa_driver 修复：上一轮 wrong 选了 (3,6)（即答案点）与 (3,5)（被白子占据，无点击目标）。现改为 wrong = [data-pt="3,3"]（D4 下方，确定空着且远离棋块，初始 DOM 存在），correct = [data-pt="3,6"]（答案点，初始 DOM 存在，可从错误状态改选后重新提交）。

交互：点击空点高亮选中，可反复改选；提交调用 sparky.submit({type:'board', value:{points:[{x,y,side:'black'}]}})；#page-feedback 渲染 Grader 反馈并回发 feedback_rendered；#learner-feedback-input/#learner-feedback-send 发送 learner_feedback 并显示页内确认；支持 hint/reset 消息。

来源：Wikipedia · Rules of Go（https://en.wikipedia.org/wiki/Rules_of_Go）；Sensei's Library · Liberty（https://senseis.xmp.net/?Liberty）。
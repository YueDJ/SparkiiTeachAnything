教学思路：承接上一步“单子被围”的直观例子，用白子(4,4)被黑子(4,3)(3,4)(5,4)三面围住、唯一空点(4,5)的局面，让学习者点击空点提交，系统按“落子后己方棋块是否有气、是否提掉对方”判定。错误时只描述局面关系与规则，不直接给出坐标。

交互：9 路棋盘空点可点击选择，提交后通过 sparky.submit 发送 board payload；页内 #page-feedback 渲染 Grader 反馈；#learner-feedback-input/#learner-feedback-send 发送 learner_feedback 并显示确认；支持 hint/reset 消息。

正确性检查：白子(4,4)四邻为(4,3)黑、(3,4)黑、(5,4)黑、(4,5)空，唯一气为(4,5)；黑落(4,5)后白子0气被提，黑子自身有气（提子后(4,4)变空），合法；黑落(4,3)等已占点不可点；其余空点与白子不相邻，落子后黑子有气，合法但非本题答案。答案键与 verifier.spec 一致，均为 (4,5) black。

来源：Wikipedia · Rules of Go；Wikipedia · Go (game)。
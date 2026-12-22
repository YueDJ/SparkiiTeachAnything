教学思路：用一张公式卡（U=IR、I=U/R、R=U/I）和一张极简单位换算表替代理论铺陈，练习只做一道“先统一单位、再套公式”的数值题，直接回应学习者“太简单，想直接算”的反馈。

交互：输入框 + 提交按钮，提交后通过 window.sparky.submit 发送 numeric 载荷；不锁定输入，可反复修改重交。页内 #page-feedback 渲染 Grader 反馈（pass/retry/partial 样式 + 归因 + 下一步），并回发 feedback_rendered 事件。页内统一反馈通道 #learner-feedback-input / #learner-feedback-send 发送 learner_feedback 并显示确认。

正确性核对：U=6V，R=2kΩ=2000Ω，I=U/R=6/2000=0.003A（3mA），与 answer_key 0.003、tolerance 0.0001 一致；错误示例 0.012 对应未换算单位（6/500）或误用，与正确答案不同。电路图为单一闭合回路，电源长短线、电阻矩形均为标准符号，导线端点与元件真实连接，无悬空、无短路。未引入串并联总电阻公式（留到 u3/u4）。

适配：manifest.adaptation 记录 from_step=s1、逐条引用首次选 A 被判 wrong_choice、hints_used=1、页内反馈“太简单，想直接算一道串并联”等信号，并说明本页为何改为直接数值计算。

来源：Wikipedia · Ohm's law；Wikipedia · Electric current。
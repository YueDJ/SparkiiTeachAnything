教学思路：延续上一页“先判断/先统一单位→再套公式→分步反馈”的结构，本页不铺欧姆定律理论，只给公式卡（U=IR、I=U/R、R=U/I）与极简单位换算表（mA→A、kΩ→Ω、mV→V），练习为一道直接数值计算：U=6V、R=2kΩ 求 I（A）。

交互：输入框 + 提交/重选按钮；提交后不锁定，可改答案再次提交；#page-feedback 渲染 Grader 的 pass/retry/partial 反馈与归因、下一步；#learner-feedback-input/#learner-feedback-send 发送页内反馈并显示确认；支持 host 的 hint/reset。

正确性核对：2kΩ = 2000Ω；I = U/R = 6V ÷ 2000Ω = 0.003A（=3mA），与 verifier.spec.expected=0.003、tolerance=0.0001 一致；answer_key 为对象 {value:0.003, unit:"A"}，与 spec 一致。电路图为单一闭合回路：电源（长短线）在左侧竖边、电阻矩形在上边，导线端点与元件端点坐标真实相接，无悬空、无短路；图中未标注答案。

本轮修复：manifest.answer_key 改为对象；qa_driver 的 wrong/submit/correct 均改为非空动作数组；CSS 实际使用 var(--sp-bg/--sp-surface/--sp-text/--sp-muted/--sp-line/--sp-accent/--sp-radius/--sp-ok) 等设计令牌（含回退值）。

来源：Wikipedia · Ohm's law；Wikipedia · Electric current。
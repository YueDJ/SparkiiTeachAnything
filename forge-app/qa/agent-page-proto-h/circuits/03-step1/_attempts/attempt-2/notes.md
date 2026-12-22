本轮为局部修订：把 qa_driver 的 wrong/submit/correct 改为非空动作数组（click #opt-A / #submit-btn / #opt-B），并在 CSS 中实际使用 --sp-bg、--sp-surface、--sp-text、--sp-line、--sp-accent、--sp-muted、--sp-radius 等宿主 token（均带原值兜底），其余布局、稳定 id、page-feedback 与 learner-feedback 通道保持不变。

正确性核对：图中电源在左侧干路，开关 S 在顶部干路，中间竖线把上下两条导线连成两个节点；L1 与 L2 各自两端分别接在“上节点”和“下节点”之间，S 闭合后形成两条独立电流路径 → 并联，answer_key 为 B，与 verifier.spec.expected 一致。qa_driver 的 wrong 选 A（串联，错误），correct 选 B（并联，正确），提交后不锁定选择，可改选再提交。

来源：Wikipedia · Series and parallel circuits；Wikipedia · Electric current。
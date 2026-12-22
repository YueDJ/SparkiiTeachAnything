本次为局部修订：保留原电路图（S 在干路、L1 与 L2 两端分别接同一对节点，为并联）、原选择交互与 verifier（choice，答案键 B）及 qa_driver 选择器不变，仅把练习升级为“先判断连接方式、再算总电阻与干路电流”的两段式任务，回应学习者“太简单，想直接算一道串并联”的反馈。

计算核对：并联 R总 = 1/(1/10 + 1/15) = 1/(1/6) = 6Ω；I总 = U/R总 = 6V/6Ω = 1A；I1 = 6/10 = 0.6A，I2 = 6/15 = 0.4A，0.6+0.4 = 1A 与干路一致。页面在提交时给出计算自检（区分 R总 与 I总 哪一项需重算），不泄露答案键；连接判断仍由 host 判分并在 #page-feedback 渲染，答错时区分“连接判断错”与“计算错”。

交互：选项可反复改选，输入框始终可编辑，提交后不锁定；保留 #page-feedback、#learner-feedback-input / #learner-feedback-send 统一通道与 hint/reset 处理。图示拓扑与标注一致，无悬空导线、无电源短路。

来源：Wikipedia · Series and parallel circuits；Wikipedia · Electric current。
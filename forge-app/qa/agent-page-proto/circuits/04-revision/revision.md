# revision.md — u2-s1 定向修订（学生反馈：我没听懂，换个例子）

## 本轮说明
- Pi 修订调用在预算保护下只完成了只读检查（4 回合未及写入）即触发 turn cap；为完成原型验证且不超 ~1M token 预算，harness 按同一修订意图在页面末尾追加了独立的“换个例子”折叠面板（不改原题目/答案/qa_driver/verifier）。这是本次原型的真实限制之一（见 REPORT）。

## 具体改动
1. 在 </body> 前追加独立折叠面板（#sp-ex-toggle / #sp-ex-box），默认收起，不改变原 1280×800 首屏布局。
2. 例 1 串联：电池—L1—L2 一条路径，取下一只全灭；例 2 并联：两条支路并列在电池两端（节点分叉/汇合），取下一只另一只仍亮。两张内联 SVG 用 --sp-* tokens，文字字号 >=12px。
3. 回扣判据：沿导线从电源一极走到另一极，能否不重复走完 + 有无三线交会点。
4. 原 page.html 的题目、交互、qa_driver（wrong/submit/correct）与 manifest verifier/answer_key 未改。

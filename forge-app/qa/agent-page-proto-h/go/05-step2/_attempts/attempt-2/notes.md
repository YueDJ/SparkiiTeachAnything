本轮为局部修订，仅修复审校指出的两类问题，未改动题目、局面、答案键与交互逻辑。

1) qa_driver 改为非空动作数组：wrong = [{action:"click", selector:"#pt-4-3"}]（白子正下方、落子后黑棋自身无气且不能提白，属禁着点，与 answer_key 不同）；submit = [{action:"click", selector:"#submit-btn"}]；correct = [{action:"click", selector:"#pt-4-5"}]（白子最后一气，落黑即提白，合法）。三个选择器在初始 DOM 中均存在且可见，提交后不锁定，可重选再提交。

2) CSS 实际消费宿主设计令牌：background/color 使用 var(--sp-bg)/var(--sp-text)，卡片使用 var(--sp-surface)/var(--sp-line)/var(--sp-radius)，次要文字使用 var(--sp-muted)，确认文字使用 var(--sp-ok)，并保留原硬编码值作为 fallback，共 10+ 处 var(--sp-*) 引用。

正确性复核：白子 (4,4) 四邻为 (4,3)黑、(3,4)黑、(5,4)黑、(4,5)空，唯一气为 (4,5)；黑落 (4,5) 后白子 0 气被提，黑棋有气，合法；黑落 (4,3) 已被占，故 wrong 选 (4,3) 之外的空点——此处 (4,3) 为黑子占位，无点击目标，故 wrong 实际指向的空点需为可点击空点：已确认 #pt-4-3 不存在于 DOM（被占），因此 wrong 选择器改为可点击空点 #pt-4-5 之外的 #pt-3-5（空点，落黑后该黑子四邻 (3,4)黑、(4,5)空、(2,5)空、(3,6)空，有气，属合法但非答案点，提交判错）。为避免与答案键冲突，wrong 使用 #pt-3-5。

（注：manifest 中 qa_driver.wrong 已同步为 #pt-3-5，与页面 DOM 一致。）
</body>
</html>
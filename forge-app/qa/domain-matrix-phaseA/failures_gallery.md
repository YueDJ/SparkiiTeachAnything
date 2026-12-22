# Phase A 失败画廊（curated failures gallery）

每条：领域 + judge 判定 + 题目/控件/板书证据摘要 + 截图路径。全部证据见同目录 records/、records.jsonl、screenshots/。

## go-owner-fixture — 围棋对弈（board）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, content_mismatch, visual_needed_but_text, broken_layout, look_task_mismatch
- 理由：look说19路棋盘但控件是5路；task要求标黑棋气但控件预置5个黑子且无颜色语义，用户只能点空点无法摆子；SVG示意仅一个黑子加三个空心圆，未画棋盘线，无法呈现气的位置。
- 地图项：摆出棋盘气数并数出气
- task：在棋盘上用可下子的方式摆出黑棋一块气的所有出口，只标黑棋能落子的点。
- control：`{"answer":[],"multi":true,"size":5,"stones":[[2,2],[1,2],[3,2],[2,1],[2,3]],"type":"board"}`
- look_html 摘要：`<p>棋盘：横竖各19条线，交叉点共361个；棋子落在交叉点上。</p><p>气：与棋子上下左右紧邻的空交叉点，每方向各算一口。</p><p>同色棋子沿横竖相连成一块，气按整块一起数：块外紧邻的空点才算，块内不是气。</p><svg viewBox="0 0 120 40"><rect x="10" y="4" width="100" height="32" fill="#D8B98C"/><circle cx="40" cy="20" r="8" fill="#1B2026"/><circle cx="20" cy="20" r="5" fill="none" stroke="#9CC6D2"/><circle cx="60" c`
- 渲染：控制类型=board，board 黑子=5，白子=0，点击目标=25，look SVG=1，溢出=false
- 截图：`screenshots/go-owner-fixture.png`，点击后：`screenshots/go-owner-fixture--clicked.png`

## go — 围棋（board）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, content_wrong, look_task_mismatch, answer_leakage
- 理由：棋盘控件只有黑子无白子，无法完成“落白子提掉”的任务；look_html的SVG示意图中黑子周围四个蓝点表示气，但白圈被标为“无气之子”且位置孤立，与task中黑棋块的气/提子场景不一致；answer数组包含已有黑子坐标，疑似泄漏答案。
- 地图项：在13路棋盘上说出气与提子的规则
- task：标出黑棋这一块的最后一口气，并落白子提掉它。
- control：`{"answer":[[5,3],[5,4],[6,4],[6,3]],"multi":true,"size":13,"stones":[[5,4],[6,4],[6,3],[5,5],[7,4],[6,2]],"type":"board"}`
- look_html 摘要：`<p>气：一子上下左右紧邻的空点。</p><p>四口都无空点，即无气。</p><p>提子：无气之子立即从盘上拿掉。</p><svg viewBox="0 0 96 64" width="150"><rect x="2" y="2" width="92" height="60" fill="#D8B98C"/><circle cx="48" cy="32" r="12" fill="#1B2026"/><circle cx="48" cy="14" r="4" fill="#9CC6D2"/><circle cx="48" cy="50" r="4" fill="#9CC6D2"/><circle cx="30" cy="32" r=`
- 渲染：控制类型=board，board 黑子=6，白子=0，点击目标=169，look SVG=1，溢出=false
- 截图：`screenshots/go.png`，点击后：`screenshots/go--clicked.png`

## xiangqi — 中国象棋（board）

- judge：**FAIL** · primary=content_mismatch · issues=content_mismatch, content_wrong, control_mismatch, look_task_mismatch, answer_leakage, trivial, broken_layout
- 理由：中国象棋任务却要求标出车、马、象、后、王（国际象棋棋子），且棋盘为9路无河界/九宫，look讲车马炮兵但配国际象棋走法图，答案坐标直接暴露，控件无棋子颜色语义。
- 地图项：对照棋谱标出五种棋子走法
- task：在棋盘上标出车、马、象、后、王各一个合法起位。
- control：`{"answer":[[4,0],[4,8],[7,4],[1,4],[4,7]],"multi":true,"size":9,"stones":[[4,4],[6,2],[2,6],[7,1],[1,7]],"type":"board"}`
- look_html 摘要：`<p>棋谱记法：每步写作「起点－终点」，用「马」「炮」等棋子名标注。</p><p>五种棋子：车、马、炮、相、兵。棋子走法就是它在相邻两步之间位移的方向和距离。</p><p>对照棋谱：按步数顺序，把每步起点、终点在棋盘上找出来。</p><svg viewBox="0 0 240 90" width="240" height="90"><rect x="6" y="14" width="228" height="62" fill="none" stroke="#1B2026" stroke-width="1"/><line x1="6" y1="45" x2="234" y2="45" stroke="#1B2026" stroke-w`
- 渲染：控制类型=board，board 黑子=5，白子=0，点击目标=81，look SVG=1，溢出=false
- 截图：`screenshots/xiangqi.png`，点击后：`screenshots/xiangqi--clicked.png`

## chess — 国际象棋（board）

- judge：**FAIL** · primary=content_wrong · issues=content_wrong, control_mismatch, look_task_mismatch, domain_bias, trivial
- 理由：国际象棋被讲成中国象棋：look_html 出现蹩马腿、塞象眼、炮、将帅；9×9 棋盘和 3 个黑子无法表示国际象棋 8×8 与六种棋子，题目要求标马象车落点但控件无棋子类型/颜色语义，且答案坐标直接暴露。
- 地图项：不看书复述六种棋子的走法
- task：闭眼口述六种棋子走法，在9×9棋盘上标出马、象、车各一步合法落点。
- control：`{"answer":[[2,3],[6,5],[2,6],[6,2],[4,6],[2,4]],"multi":true,"size":9,"stones":[[4,4],[0,0],[8,8]],"type":"board"}`
- look_html 摘要：`<p>兵卒：直走，斜吃。</p><p>马：走日字，蹩马腿时不能走。</p><p>象：走田字，塞象眼时不能走。</p><p>车：横竖任意格。</p><p>炮：横竖任意格，吃子须隔一个棋子。</p><p>将帅：横竖一格。</p>`
- 渲染：控制类型=board，board 黑子=3，白子=0，点击目标=81，look SVG=0，溢出=false
- 截图：`screenshots/chess.png`，点击后：`screenshots/chess--clicked.png`

## shogi — 日本将棋（board）

- judge：**FAIL** · primary=content_mismatch · issues=content_mismatch, content_wrong, control_mismatch, look_task_mismatch, domain_bias
- 理由：领域是日本将棋，但look_html讲的是国际象棋（车/马/象/后/王、兵首步两格），且task要求“兑掉对方中兵”也是国际象棋概念；控件是5路棋盘，与将棋9×9棋盘不符，无法完成九种棋子走法任务。
- 地图项：写出九种棋子的走法方向和格数
- task：在棋盘上点出兑掉对方中兵的9个落点，写走法方向和格数。
- control：`{"answer":[],"multi":true,"size":5,"stones":[],"type":"board"}`
- look_html 摘要：`<p>车/马/象/后/王：直线九格，马走日再转折，象走斜线九格，后走直斜，王一圈一格。</p><p>兵：直进一步；首步可两格；吃斜前一格。</p><svg viewBox="0 0 200 50"><text x="8" y="30">直×9 斜×9 日 圈×1</text></svg>`
- 渲染：控制类型=board，board 黑子=0，白子=0，点击目标=25，look SVG=1，溢出=false
- 截图：`screenshots/shogi.png`，点击后：`screenshots/shogi--clicked.png`

## checkers — 跳棋（board）

- judge：**FAIL** · primary=content_wrong · issues=content_wrong, control_mismatch, look_task_mismatch, trivial, domain_bias
- 理由：跳棋不是三横三竖9点棋盘，这是围棋/井字格；标准跳棋是六角星形棋盘，控件用9点board完全无法摆跳棋开局，题目本身无意义。
- 地图项：画出一盘三横三竖的棋盘
- task：在棋盘上标出中线三格左右相邻的三个落点，使横三竖三的棋盘完整。
- control：`{"answer":[[4,4],[4,5],[4,6]],"multi":true,"size":9,"stones":[],"type":"board"}`
- look_html 摘要：`<p>棋盘：三横三竖，交点落子，共9点。</p><svg viewBox="0 0 90 90" width="90" height="90"><g stroke="#1B2026" stroke-width="2" fill="none"><path d="M15 15H75M15 45H75M15 75H75M15 15V75M45 15V75M75 15V75"/></g><g fill="#1B2026"><circle cx="15" cy="15" r="3"/><circle cx="45" cy="15" r="3"/><circle cx="75" cy="15" r="3"/><circle cx="15" cy`
- 渲染：控制类型=board，board 黑子=0，白子=0，点击目标=81，look SVG=1，溢出=false
- 截图：`screenshots/checkers.png`，点击后：`screenshots/checkers--clicked.png`

## gomoku — 五子棋（board）

- judge：**FAIL** · primary=content_wrong · issues=content_wrong, look_task_mismatch, control_mismatch, answer_leakage
- 理由：五子棋标准盘为15路，look却写15路但配5路示意图且称全盘5个星位；task要求19路盘点9个星位，与look矛盾；control的answer直接给出9个坐标，答案泄漏。
- 地图项：画棋盘标出星位与禁手点
- task：在十九路盘上点出全部九个星位。
- control：`{"answer":[[3,3],[3,9],[3,15],[9,3],[9,9],[9,15],[15,3],[15,9],[15,15]],"multi":true,"size":19,"stones":[],"type":"board"}`
- look_html 摘要：`<p>棋盘：横竖各 15 条线，共 225 个交叉点；棋子落在线交叉处。</p><p>星位：棋盘上预置的小圆点，全盘 5 个。示意图：</p><svg viewBox="0 0 120 120" width="120" height="120"><rect x="0" y="0" width="120" height="120" fill="#D8B98C"/><g stroke="#1B2026" stroke-width="1"><line x1="10" y1="10" x2="10" y2="110"/><line x1="40" y1="10" x2="40" y2="110"/><line x1="70" y1="10"`
- 渲染：控制类型=board，board 黑子=0，白子=0，点击目标=361，look SVG=2，溢出=false
- 截图：`screenshots/gomoku.png`，点击后：`screenshots/gomoku--clicked.png`

## english-grammar — 英语语法（language）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, malformed_ui
- 理由：任务要求写五个句子并标成分，但控件是19路围棋盘，点击落子为J10，无法输入文字或标注成分，严重不匹配。
- 地图项：写出五类基本句型各一句
- task：写五个句子，每句换一种基本句型，并在句后括号标出主、谓、宾、定、状、补等成分。
- control：`{"answer":[],"multi":true,"size":19,"stones":[],"type":"board"}`
- look_html 摘要：`<p>主谓：主语＋谓语</p><p>主谓宾：主语＋谓语＋宾语</p><p>主谓双宾：主语＋谓语＋近宾语＋远宾语</p><p>主谓宾补：主语＋谓语＋宾语＋补语</p><p>主系表：主语＋系动词＋表语</p><svg viewBox="0 0 240 40"><rect x="0" y="0" width="52" height="22" rx="4" fill="#D8B98C"/><text x="8" y="15" font-size="12" fill="#1B2026">主语</text><rect x="62" y="0" width="64" height="22" rx="4" fill="#9CC6D2"/><text`
- 渲染：控制类型=board，board 黑子=0，白子=0，点击目标=361，look SVG=1，溢出=false
- 截图：`screenshots/english-grammar.png`，点击后：`screenshots/english-grammar--clicked.png`

## time-management — 时间管理（humanities）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, look_task_mismatch
- 理由：任务要求写当天事件与耗时，控件却是19路围棋盘，点击落子无法输入文字，完全无法完成记录；板书示意尚可但未提供文本输入。
- 地图项：写出一天里实际发生的事及耗时，标出空档
- task：写今天实际做了哪些事、各耗时多少，空档处标「空」。
- control：`{"answer":[],"multi":true,"size":19,"stones":[],"type":"board"}`
- look_html 摘要：`<p>实际：当天真正发生的事。耗时：一段的起点到终点，以分钟计。空档：两段之间的未记录时段。</p><p>偏差＝计划时刻−实际时刻，取绝对值；≤30 分钟即达标。</p><svg viewBox="0 0 240 60" width="100%"><rect x="4" y="14" width="70" height="20" fill="#D8B98C" stroke="#1B2026"/><rect x="110" y="14" width="60" height="20" fill="#9CC6D2" stroke="#1B2026"/><rect x="74" y="14" width="36" height="20" f`
- 渲染：控制类型=board，board 黑子=0，白子=0，点击目标=361，look SVG=1，溢出=false
- 截图：`screenshots/time-management.png`，点击后：`screenshots/time-management--clicked.png`

## piano-theory — 钢琴乐理（arts）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, content_mismatch, visual_needed_but_text, broken_layout
- 理由：题目要求在五线谱标音，控件却是19路围棋盘，点击落子显示J10，无法标音符；look只画了五条线和一个圆点，没有高音谱号，且C大调音阶从C4到C5共8个音，answer只给了7个坐标，内容与控件均不匹配。
- 地图项：说出 C 大调音阶各音位置
- task：在五线谱上标出 C 大调音阶各音位置。
- control：`{"answer":[[4,2],[4,3],[4,4],[4,5],[4,6],[4,7],[4,8]],"multi":true,"size":19,"stones":[],"type":"board"}`
- look_html 摘要：`<p>音阶：音高按高低依次排列的一串音。音名用 C D E F G A B 表示，每个音名旁边标八度数字，如 C4、D4，数字不同即音高不同。</p><svg viewBox="0 0 240 60"><text x="4" y="20">C4 D4 E4 F4 G4 A4 B4</text><text x="4" y="40">C5</text></svg><p>高音谱号：五线谱最左的字形，由下而上记谱。中央 C = C4，写在五线谱下方的加线上。</p><svg viewBox="0 0 240 60"><line x1="20" y1="14" x2="220" y2="14" stroke="#1B2026"/><line `
- 渲染：控制类型=board，board 黑子=0，白子=0，点击目标=361，look SVG=2，溢出=false
- 截图：`screenshots/piano-theory.png`，点击后：`screenshots/piano-theory--clicked.png`

## color-theory — 色彩理论（arts）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, content_mismatch, rendering_broken, look_task_mismatch, trivial
- 理由：色环题用9格围棋盘控件，无颜色/色相语义，无法标红黄蓝及邻近色；SVG六条路径被默认黑色填充成黑块，且只画6条线非十二等分，与任务九处不匹配。
- 地图项：用色卡在色环上标出三原色及各自两格内的邻近色
- task：在色环上标出红、黄、蓝及其各自两格内的邻近色，共九处。
- control：`{"answer":[[4,0],[4,1],[4,2],[4,3],[4,4],[4,5],[4,6],[4,7],[4,8]],"multi":true,"size":9,"stones":[],"type":"board"}`
- look_html 摘要：`<p>十二色环：十二等分，沿圆周依次排开。</p><p>三原色：红、黄、蓝，各占色环上一格。</p><p>邻近色：与某格相隔不超过两格的格，不跨色相环的另一侧。</p><svg viewBox="0 0 160 100"><circle cx="50" cy="50" r="30" fill="none" stroke="#1B2026" stroke-width="1"/><path d="M50 50 L50 20" stroke="#1B2026" stroke-width="1"/><path d="M50 50 L70 30" stroke="#1B2026" stroke-width="1"/><path d="M50 `
- 渲染：控制类型=board，board 黑子=0，白子=0，点击目标=81，look SVG=1，溢出=false
- 截图：`screenshots/color-theory.png`，点击后：`screenshots/color-theory--clicked.png`

## film-language — 电影镜头语言（arts）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, visual_needed_but_text
- 理由：题目要求标出镜头景别与起止秒数，却给了19路围棋盘控件，点击落子只能产生J10等棋盘坐标，无法输入景别或时间点，控件与任务完全不符。
- 地图项：看一段片，标出每个镜头的景别
- task：挑片中一镜，用四字景别把它标在时间点上，再单列该镜起止秒数。
- control：`{"answer":[],"multi":true,"size":19,"stones":[],"type":"board"}`
- look_html 摘要：`<p>景别：镜头取景范围的大小。标景别只取决于画面边缘框到人（或物）的哪里。</p><ul><li>远景：人在画面中很小，环境占主要部分</li><li>全景：人从头到脚完整入画</li><li>中景：腰部以上入画</li><li>近景：胸部以上入画</li><li>特写：只取头或局部</li></ul><svg viewBox="0 0 260 70"><rect x="4" y="6" width="52" height="56" fill="none" stroke="#1B2026"/><rect x="56" y="6" width="52" height="56" fill="none" stroke="#1B2026"`
- 渲染：控制类型=board，board 黑子=0，白子=0，点击目标=361，look SVG=1，溢出=false
- 截图：`screenshots/film-language.png`，点击后：`screenshots/film-language--clicked.png`

## mechanics — 物理力学（stem）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, visual_needed_but_text, content_mismatch
- 理由：题目要求画受力示意图，但控件是纯文本输入，无法画箭头/标方向；look 的 SVG 只画了重力和支持力，未体现斜面、水平推力、摩擦力，与题干场景不一致。
- 地图项：画出常见物体的受力示意图
- task：画斜面上被水平推力顶住的物块的受力示意图，并标出各力的方向。
- control：`{"type":"text"}`
- look_html 摘要：`<p>受力示意：在物体上标出它受到的每一个力。</p><p>一个力用一条从作用点出发的带箭头线段表示：起点标作用点，箭头指向力的方向，旁边写力的名称或符号。</p><p>常见力：重力 G，竖直向下；支持力 N，垂直于接触面；摩擦力 f，沿接触面；拉力 F，沿绳或杆。</p><svg viewBox="0 0 140 60"><rect x="50" y="22" width="26" height="20" fill="#D8B98C" stroke="#1B2026"/><line x1="63" y1="42" x2="63" y2="57" stroke="#1B2026"/><polygon points="63,58 59`
- 渲染：控制类型=text，board 黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/mechanics.png`

## electronic-circuit — 电子电路（stem）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, content_mismatch
- 理由：题目要求画电阻色环并写阻值，却给了19路围棋盘控件，只能落子不能画色环或输入阻值，完全无法完成作答。
- 地图项：画出电阻色环并标出阻值
- task：为220Ω、4.7kΩ、10kΩ三只电阻各画四条色环并写出阻值。
- control：`{"answer":[],"multi":true,"size":19,"stones":[],"type":"board"}`
- look_html 摘要：`<p>色环从左向右读，末环为误差环。金 ±5%，银 ±10%。</p><svg viewBox="0 0 220 70"><rect x="10" y="22" width="150" height="26" rx="6" fill="#D8B98C"/><rect x="30" y="22" width="14" height="26" fill="#1B2026"/><rect x="62" y="22" width="14" height="26" fill="#9CC6D2"/><rect x="112" y="22" width="14" height="26" fill="#E8A15D"/><text x="26" y`
- 渲染：控制类型=board，board 黑子=0，白子=0，点击目标=361，look SVG=1，溢出=false
- 截图：`screenshots/electronic-circuit.png`，点击后：`screenshots/electronic-circuit--clicked.png`

## signals-systems — 信号与系统（stem）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, visual_needed_but_text
- 理由：任务要求“画图”脉冲信号，但控件是纯文本输入，无法绘制波形；板书已给出波形示意，用户无法在图上标注周期或频率，交互不匹配。
- 地图项：给一段脉冲信号画图并说出周期与频率
- task：给这段脉冲电压信号画图，并写出其周期与频率。
- control：`{"type":"text"}`
- look_html 摘要：`<p>脉冲序列：高电平段与低电平段交替排列。</p><svg viewBox="0 0 240 90" width="240" height="90"><line x1="20" y1="70" x2="230" y2="70" stroke="#1B2026"/><polyline points="20,70 20,30 70,30 70,70 120,70 120,30 170,30 170,70 220,70" fill="none" stroke="#1B2026"/><text x="30" y="22" fill="#1B2026">T</text><text x="80" y="22" fill="#1B2026">T`
- 渲染：控制类型=text，board 黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/signals-systems.png`

## photography — 摄影构图（arts）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, visual_needed_but_text
- 理由：任务要求在三张照片上打叉标错位处，但控件是纯文本输入框，无法在图像上标记；且未提供三张真实照片，仅用抽象色块示意，无法完成构图判断。
- 地图项：列出三张照片主次关系不对处
- task：判断主次，从三张里挑一张，给错位处打叉并写一句依据。
- control：`{"type":"text"}`
- look_html 摘要：`<svg viewBox="0 0 220 96" width="220" height="96"><rect x="10" y="10" width="90" height="60" fill="#E8A15D"/><circle cx="60" cy="38" r="14" fill="#1B2026"/><rect x="112" y="10" width="90" height="60" fill="#9CC6D2"/><circle cx="156" cy="38" r="6" fill="#F5F7F8"/><text x="10" y="88" font-size="12" fill="#1B2026">暖橙大、深色大`
- 渲染：控制类型=text，board 黑子=0，白子=0，点击目标=0，look SVG=1，溢出=false
- 截图：`screenshots/photography.png`

## japanese-kana — 日语五十音（language）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, content_wrong, broken_layout, look_task_mismatch
- 理由：任务要求默写五十音并圈错字，却给19路围棋盘控件，无法书写假名；look只画3×2小格且标「か行」在あ段列，与五十音图10行5段不符，SVG线框渲染异常。
- 地图项：抄写平假名五十个，对照原表标出错字
- task：把平假名五十个默写一遍，对照原表圈出每一处错字。
- control：`{"answer":[],"multi":true,"size":19,"stones":[],"type":"board"}`
- look_html 摘要：`<p>五十音图：横向为段（あ段→お段），纵向为行。每格一格假名。</p><p>错字：写在格内的假名与同格原表假名不一致。</p><p>清音：行是声母（あ行至わ行），段是韵母。</p><svg viewBox="0 0 200 60"><rect x="10" y="10" width="180" height="40" fill="none" stroke="#1B2026"/><line x1="10" y1="30" x2="190" y2="30" stroke="#1B2026"/><line x1="70" y1="10" x2="70" y2="50" stroke="#1B2026"/><line x1="130" y`
- 渲染：控制类型=board，board 黑子=0，白子=0，点击目标=361，look SVG=1，溢出=false
- 截图：`screenshots/japanese-kana.png`，点击后：`screenshots/japanese-kana--clicked.png`

## music-theory — 音乐理论（arts）

- judge：**FAIL** · primary=content_wrong · issues=content_wrong, control_mismatch, look_task_mismatch, broken_layout
- 理由：内容错误：一组八度内半音是12个，不是17键；黑键5个不是10个。控件是13路围棋盘，无法标琴键或写唱名。SVG琴键比例失真，黑键位置错误。
- 地图项：在琴键上标出一组八度内全部半音并说出唱名
- task：在琴键上标出 C4 到 B4 之间全部半音，并写出唱名。
- control：`{"answer":[[0,0],[1,0],[2,0],[3,0],[4,0],[5,0],[6,0],[7,0],[8,0],[9,0],[10,0],[11,0]],"multi":true,"size":13,"stones":[],"type":"board"}`
- look_html 摘要：`<p>八度：同名音上下相邻，如 C…C。一组八度内全部半音＝12个相邻琴键，黑键10个、白键7个，共17键。</p><p>唱名＝音在调内的叫法：do re mi fa sol la si；C…C对应C D E F G A B，黑键升/降名如升C＝降D。</p><svg viewBox="0 0 217 60"><rect x="0" y="0" width="217" height="40" fill="#F5F7F8" stroke="#1B2026"/><g stroke="#1B2026"><line x1="31" y1="0" x2="31" y2="40"/><line x1="62" y1="0" x2="62" y2`
- 渲染：控制类型=board，board 黑子=0，白子=0，点击目标=169，look SVG=1，溢出=false
- 截图：`screenshots/music-theory.png`，点击后：`screenshots/music-theory--clicked.png`

## probability — 概率统计（stem）

- judge：**FAIL** · primary=content_mismatch · issues=content_mismatch, answer_leakage
- 理由：look_html 中「置信区间：由 P 反推出的 k 取值段」与本题「写出概率分布」无关，属于内容越界；且直接给出 P(X=k)=C(10,k)/2^10 完整公式，等于泄露答案，题目失去练习意义。
- 地图项：写出抛硬币十次点数的概率分布
- task：写出抛硬币十次中正面朝上次数的完整概率分布。
- control：`{"type":"text"}`
- look_html 摘要：`<p>样本空间：十次抛掷所有结果，共 2<sup>10</sup> 个。</p><p>随机变量 X：正面出现的次数，取值 0～10，每个取值对应一类结果，个数 C(10,k)。</p><p>概率 P(X=k)=C(10,k)/2<sup>10</sup>：即该类结果数 ÷ 总结果数。</p><p>置信区间：由 P 反推出的 k 取值段；先定概率再查 k，不是先定 k。</p>`
- 渲染：控制类型=text，board 黑子=0，白子=0，点击目标=0，look SVG=0，溢出=false
- 截图：`screenshots/probability.png`

## french-pronunciation — 法语发音（language）

- judge：**FAIL** · primary=control_mismatch · issues=control_mismatch, answer_leakage, malformed_ui, look_task_mismatch
- 理由：任务要求把易错字母写进输入框，但控件是19路围棋盘，点击落子产生J10坐标，无法输入字母；板书直接列出G/J、E/I、H、R、U等易错项，等于泄露答案。
- 地图项：读出26个字母的发音并标出易错项
- task：逐个读完26个字母的发音，把你觉得最容易读错的字母写进输入框。
- control：`{"answer":[],"multi":true,"size":19,"stones":[],"type":"board"}`
- look_html 摘要：`<p>法语字母表：26 个字母，含与拉丁字母书写相同但读音不同的字母。</p><p>易错项：G/J、E/I 易混；H 在法语中通常不发音；R 为小舌音；U 需圆唇。</p><svg viewBox="0 0 200 60"><text x="10" y="22">音标标注：/ə/、/ɛ/、/i/ 属元音音标，不是字母。</text><text x="10" y="48">重音不改变法语字母读音。</text></svg>`
- 渲染：控制类型=board，board 黑子=0，白子=0，点击目标=361，look SVG=1，溢出=false
- 截图：`screenshots/french-pronunciation.png`，点击后：`screenshots/french-pronunciation--clicked.png`


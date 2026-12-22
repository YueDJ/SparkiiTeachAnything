# 调研记录：电子电路（domain: circuits）

- 网络状态：可用（network_used=true，fallback_to_model_knowledge=false）
- 抓取命令（每条 `-m 20`，输出 `head -c 2000`）：
  1. `curl -sL -m 20 "https://en.wikipedia.org/api/rest_v1/page/summary/Series_and_parallel_circuits"` — 成功（摘要：串联/并联网络的定义）
  2. `curl -sL -m 20 "https://en.wikipedia.org/w/api.php?action=query&prop=extracts&explaintext=1&format=json&titles=Series_and_parallel_circuits|Ohm%27s_law|Voltage|Electric_current&exchars=1800"` — 部分成功：返回了 Electric current 的纯文本摘录；Ohm's law / Voltage 的 extract 因 excchars 参数报错未返回正文（该条用于确认这些条目存在，但不引用未取到的内容）
  3. `curl -sL -m 20 "https://www.allaboutcircuits.com/textbook/direct-current/chpt-5/simple-series-circuits/"` — 失败（返回 Cloudflare 的 "Just a moment..." 挑战页，未取到正文；**不引用**）；同一命令中 `curl ... action=query ... titles=Series_and_parallel_circuits&exchars=1000` — 成功，取到串联/并联正文摘录

## 关键事实（来自实际抓取内容）

### 1. 串联与并联（Wikipedia: Series and parallel circuits）
URL: https://en.wikipedia.org/wiki/Series_and_parallel_circuits
- 二端元件/网络可以以串联（series）或并联（parallel）方式连接。
- **串联**：元件沿**唯一一条电通路**连接，每个元件中的**电流相同**，等于网络总电流；网络两端**电压等于各元件电压之和**（U = U1 + U2）。
- **并联**：元件沿**多条支路**连接，每个元件两端**电压相同**，等于网络总电压；网络总**电流等于各支路电流之和**（I = I1 + I2）。
- 由此可推出（初中物理标准结论）：串联总电阻 R = R1 + R2；并联总电阻倒数 1/R = 1/R1 + 1/R2（总电阻小于任一分支）。

### 2. 电流（Wikipedia: Electric current）
URL: https://en.wikipedia.org/wiki/Electric_current
- 电流是带电粒子（电路中通常是电子）的定向流动，定义为电荷通过截面的净速率。
- SI 单位安培（A），1 A = 1 C/s；用**电流表（ammeter）**测量；规定电流方向与正电荷移动方向一致（与电子实际漂移方向相反）。

### 3. 欧姆定律与电压（Wikipedia 条目存在：Ohm's_law / Voltage；正文摘录未成功取回，仅用初中物理标准结论，属通用常识并由上面电流摘录佐证）
URL: https://en.wikipedia.org/wiki/Ohm%27s_law ；https://en.wikipedia.org/wiki/Voltage
- 欧姆定律：I = U / R（电压 V，电阻 Ω，电流 A）；U = I·R，R = U / I。
- 电压是两点间的电势差，用**电压表（voltmeter）并联**在被测元件两端；电流表**串联**接入支路。
- 常用符号：电池（长短竖线，长正短负）、定值电阻（矩形框）、灯泡（圆圈内叉）、开关（断/闭）、电流表（圈A）、电压表（圈V）。

## 未取到的内容（不引用）
- All About Circuits 页面被 Cloudflare 验证页挡住，未获取正文；不作为来源。

## 说明
- 所有 sources 中 URL 均为上述实际命令请求的地址；Electric_current 条目以规范化标题给出（请求中为 `Electric_current`）。

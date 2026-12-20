#!/usr/bin/env python3
"""forge：一个入口，一个循环，一个文件。

用法：
    python forge.py 想练什么      写下方向，并给一张草稿地图（第一次用）
    python forge.py web          打开「学习的地方」：浏览器里的一张网页
    python forge.py              在终端里练一轮（备用）
    python forge.py map          重画地图
    python forge.py log          看看记了什么

地图就写在 forge.md 里，能读能改能划掉：[ ] 没练过，[·] 练过，[x] 过了。
可选：设置 FORGE_API_KEY（以及 FORGE_BASE_URL / FORGE_MODEL），点评会请大模型帮忙。
不设置也能用：点评由你自己写一句，一样记一笔。
"""
import os
import sys
import json
import http.server
import webbrowser
import urllib.request
from datetime import datetime

if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8")

FILE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "forge.md")
MARK = "## 地图（草稿，随时改）"
KEY = os.environ.get("FORGE_API_KEY", "")
URL = os.environ.get("FORGE_BASE_URL", "https://api.openai.com/v1").rstrip("/") + "/chat/completions"
MODEL = os.environ.get("FORGE_MODEL", "gpt-4o-mini")

PAGE = """<!DOCTYPE html>
<html lang="zh-CN"><head><meta charset="utf-8"><title>forge · 学习的地方</title>
<style>
:root{--bg:#0E1116;--p:#151A22;--p2:#1B222C;--l:#2A323D;--f:#E8EDF3;--m:#8B98A8;--a:#E8A15D;--t:#5FC6B0}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--f);font-family:"Microsoft YaHei","PingFang SC",sans-serif}
.wrap{max-width:1080px;margin:0 auto;padding:28px 26px 60px}
.top{display:flex;align-items:baseline;gap:14px;border-bottom:1px solid var(--l);padding-bottom:16px;margin-bottom:26px}
.brand{font-size:13px;letter-spacing:.22em;color:var(--a)}
#goal{font-size:17px;font-weight:600}
.hint{margin-left:auto;font-size:11px;color:var(--m)}
.grid{display:grid;grid-template-columns:1.5fr 1fr;gap:22px}
.lbl{font-size:10px;letter-spacing:.12em;color:var(--m);margin-bottom:10px}
.task{background:var(--p);border:1px solid var(--l);border-left:2px solid var(--a);border-radius:10px;padding:20px;font-size:17px;line-height:1.8;min-height:92px}
textarea,input{width:100%;background:var(--p2);border:1px solid var(--l);border-radius:8px;color:var(--f);font-family:inherit;font-size:13px;line-height:1.8;padding:12px;outline:none}
textarea{height:110px;resize:vertical}
input{height:44px}
textarea:focus,input:focus{border-color:var(--a)}
button{margin-top:14px;background:transparent;border:1px solid var(--l);color:var(--f);border-radius:8px;padding:10px 20px;font-size:13px;cursor:pointer;font-family:inherit}
button:hover{border-color:var(--a);color:var(--a)}
.fb{margin-top:18px;background:var(--p);border:1px solid #2C5A51;border-left:2px solid var(--t);border-radius:10px;padding:16px;font-size:13px;line-height:1.9}
.side{background:var(--p);border:1px solid var(--l);border-radius:12px;padding:18px}
#map div{font-size:12px;line-height:1.7;padding:6px 0;border-bottom:1px solid var(--l);color:var(--m)}
#map div.cur{color:var(--f)}
#map i{font-style:normal;color:var(--a);margin-right:8px}
#log div{font-size:11px;line-height:1.7;color:var(--m);padding:5px 0;border-bottom:1px dashed var(--l)}
.foot{margin-top:26px;font-size:11px;color:var(--m);line-height:1.8}
@media(max-width:800px){.grid{grid-template-columns:1fr}}
</style></head><body><div class="wrap">
<div class="top"><span class="brand">FORGE</span><span id="goal"></span><span class="hint">关掉标签页就走 · 状态只在 forge.md</span></div>
<div class="grid">
<div class="main">
<div class="lbl">今天练这个（地图上的一项）</div>
<div class="task" id="task"></div>
<div class="lbl" style="margin-top:22px">先自己做</div>
<textarea id="did" placeholder="写出／说出你做的东西……"></textarea>
<div class="lbl" style="margin-top:16px" id="selflbl">自己看一眼，哪里不对？</div>
<input id="self" placeholder="写一句，交给它记一笔">
<button id="btn">我写完了</button>
<div class="fb" id="fb" hidden></div>
</div>
<div class="side">
<div class="lbl">地图 · 草稿（改 forge.md 即可）</div><div id="map"></div>
<div class="lbl" style="margin-top:22px">最近几笔</div><div id="log"></div>
</div></div>
<div class="foot">一轮只有四步：给你一件事做 → 你先做 → 说哪里不对 → 记一笔。没有别的东西。</div>
</div>
<script>
function esc(s){return (s||'').replace(/[&<>]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;'}[c]))}
function load(){fetch('/state').then(r=>r.json()).then(s=>{
  document.getElementById('goal').textContent=s.goal||'还没写方向';
  document.getElementById('task').textContent=s.task||'地图都过了，运行 python forge.py map 重画一张';
  const sym={' ':'○','·':'◐','x':'●'};
  document.getElementById('map').innerHTML=s.items.map((it,i)=>'<div class="'+(i===s.pick?'cur':'')+'"><i>'+(sym[it.s]||'○')+'</i>'+esc(it.t)+'</div>').join('');
  document.getElementById('log').innerHTML=(s.recent||[]).map(x=>'<div>'+esc(x)+'</div>').join('')||'<div>还没有记录</div>';
  document.getElementById('selflbl').textContent=s.haskey?'自己看一眼，哪里不对？（选填，模型会给点评）':'自己看一眼，哪里不对？（写一句）';
})}
document.getElementById('btn').onclick=()=>{
  const did=document.getElementById('did').value.trim();
  if(!did){document.getElementById('did').focus();return}
  fetch('/round',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({did:did,self:document.getElementById('self').value.trim()})})
  .then(r=>r.json()).then(r=>{
    if(!r.ok){return}
    const fb=document.getElementById('fb');fb.hidden=false;
    fb.innerHTML='<b>'+(r.passed?'这一项过了':'这一项练过')+'</b><br>'+esc(r.feedback)+'<br><span style="color:var(--m)">地图还剩 '+r.left+' 项没练</span>';
    document.getElementById('did').value='';document.getElementById('self').value='';
    load();
  });
};
load();
</script></body></html>"""


def read():
    if not os.path.exists(FILE):
        return ""
    with open(FILE, encoding="utf-8") as f:
        return f.read()


def goal(text):
    for line in text.splitlines():
        if line.startswith("目标："):
            return line[3:].strip()
    return ""


def parts(text):
    lines = text.splitlines()
    if MARK not in lines:
        return text.rstrip(), [], ""
    s = lines.index(MARK)
    e = s + 1
    while e < len(lines) and not lines[e].startswith("## "):
        e += 1
    return ("\n".join(lines[:s + 1]).rstrip(),
            [l for l in lines[s + 1:e] if l.startswith("- [")],
            "\n".join(lines[e:]).strip("\n"))


def save(head, items, tail):
    with open(FILE, "w", encoding="utf-8") as f:
        f.write(head + "\n" + "\n".join(items) + "\n")
        if tail:
            f.write("\n" + tail + "\n")


def ask(prompt):
    if not KEY:
        return ""
    body = json.dumps({"model": MODEL, "messages": [{"role": "user", "content": prompt}]}).encode()
    req = urllib.request.Request(URL, data=body, headers={
        "Content-Type": "application/json", "Authorization": "Bearer " + KEY})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return json.load(r)["choices"][0]["message"]["content"].strip()
    except Exception as e:
        print("（这次没连上模型，改用本地方式：" + str(e)[:80] + "）")
        return ""


def read_lines(hint):
    print(hint)
    lines = []
    while True:
        try:
            s = input()
        except EOFError:
            break
        if not s.strip():
            break
        lines.append(s)
    return "\n".join(lines).strip()


def make_map(g):
    out = ask(
        "有人只给了方向「%s」，不知道这个领域具体有哪些东西。\n"
        "请列 6 到 8 件他能动手做的具体小事，由易到难，覆盖这个方向的主要方面。\n"
        "每件一行，写成一件可做的任务（动词开头），不要写成知识点或章节名，"
        "不要编号、不要解释、不要客套。这只是草稿，他会自己改。" % g)
    items = []
    for l in out.splitlines():
        l = l.strip().lstrip("-•*0123456789.、 ").strip()
        if 3 < len(l) < 120:
            items.append("- [ ] " + l)
    if not items:
        items = [
            "- [ ] 写出这个方向里你能说清的 5 个词，标出最说不清的那个",
            "- [ ] 找一件这个方向的真实作品或案例，写它好在哪、差在哪",
            "- [ ] 就这个方向做一次最小的真实产出（一段话、一步棋、一个示意）",
        ]
    return items[:8]


def show_map(items):
    print("\n这个方向可以先练这些（草稿，随时改 forge.md）：")
    for i, it in enumerate(items, 1):
        print("  %d. %s" % (i, it[6:]))


def pick_item(items):
    p = next((i for i, it in enumerate(items) if it.startswith("- [ ]")), None)
    if p is None:
        p = next((i for i, it in enumerate(items) if it.startswith("- [·]")), None)
    return p


def state():
    text = read()
    head, items, tail = parts(text)
    p = pick_item(items)
    recent = [l.strip() for l in tail.splitlines()
              if l.startswith("- 练的：") or l.startswith("- 哪里不对：")][-6:]
    return {"goal": goal(text), "items": [{"s": it[3], "t": it[6:]} for it in items],
            "task": items[p][6:] if p is not None else "", "pick": p,
            "recent": recent, "haskey": bool(KEY)}


def do_round(data):
    did = (data.get("did") or "").strip()
    if not did:
        return {"ok": False}
    text = read()
    head, items, tail = parts(text)
    p = pick_item(items)
    if p is None:
        return {"ok": False, "feedback": "地图都过了"}
    task = items[p][6:]
    feedback = ""
    passed = False
    if KEY:
        feedback = ask(
            "他想练「%s」。这次练的是：%s\n他做的：\n%s\n\n"
            "请只说：哪里不对（具体到他写的某一处）、下次注意什么（一句）。"
            "不要替他改写，不要给完整答案，不要夸奖。\n"
            "最后单独一行只写「过」或「再练」。" % (goal(text), task, did))
        passed = feedback.endswith("过") and not feedback.endswith("再练")
        if feedback and feedback.splitlines()[-1].strip() in ("过", "再练"):
            feedback = "\n".join(feedback.splitlines()[:-1]).strip()
    if not feedback:
        feedback = (data.get("self") or "").strip() or "（这次没写点评）"
    items[p] = "- [%s] %s" % ("x" if passed else "·", task)
    save(head, items, tail)
    with open(FILE, "a", encoding="utf-8") as f:
        f.write("\n## %s\n- 练的：%s\n- 我做的：%s\n- 哪里不对：%s\n"
                % (datetime.now().strftime("%Y-%m-%d %H:%M"), task.replace("\n", " "),
                   did.replace("\n", " / "), feedback.replace("\n", " / ")))
    return {"ok": True, "feedback": feedback, "passed": passed,
            "left": sum(1 for it in items if it.startswith("- [ ]"))}


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def reply(self, ctype, body):
        b = body.encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(b)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(b)

    def do_GET(self):
        if self.path.startswith("/state"):
            self.reply("application/json; charset=utf-8", json.dumps(state(), ensure_ascii=False))
        else:
            self.reply("text/html; charset=utf-8", PAGE)

    def do_POST(self):
        n = int(self.headers.get("Content-Length", 0))
        data = json.loads(self.rfile.read(n) or b"{}")
        self.reply("application/json; charset=utf-8", json.dumps(do_round(data), ensure_ascii=False))


def serve():
    port = 8765
    while True:
        try:
            srv = http.server.HTTPServer(("127.0.0.1", port), Handler)
            break
        except OSError:
            port += 1
    url = "http://127.0.0.1:%d/" % port
    print("学习的地方：" + url)
    print("（关掉标签页就走；按 Ctrl+C 关掉这个小服务。状态都在 forge.md 里。）")
    webbrowser.open(url)
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        print("\n结束。")
    srv.server_close()


def main():
    args = sys.argv[1:]
    text = read()
    head, items, tail = parts(text)

    if args and args[0] == "log":
        print(text or "还没有记录。")
        return

    if args and args[0] == "web":
        serve()
        return

    if args and args[0] == "map":
        if not goal(text):
            print("先说一句想练什么。")
            return
        g = goal(text)
        head = "# forge\n\n目标：" + g + "\n\n" + MARK
        items = make_map(g)
        save(head, items, tail)
        show_map(items)
        return

    if args:
        g = " ".join(args)
        head = "# forge\n\n目标：" + g + "\n\n" + MARK
        items = make_map(g)
        save(head, items, tail)
        print("记下了：想练「" + g + "」。")
        show_map(items)
        print("\n运行 python forge.py web 就能开始；不满意就改 forge.md。")
        return

    if not goal(text):
        print("先说一句想练什么，例如：python forge.py 想成为销售高手")
        return

    if not items:
        items = make_map(goal(text))
        save(head, items, tail)
        show_map(items)

    p = pick_item(items)
    if p is None:
        print("\n地图都过了。想继续就 python forge.py map 重画一张。")
        return
    item = items[p][6:]
    task = ask(
        "有人想练「%s」，这次轮到地图上的这一项：%s\n\n最近的记录：\n%s\n\n"
        "请把它变成一件今天就能动手做的具体小事，一句话说清，"
        "比上次稍难一点。不要讲解、不要给答案、不要列清单。" % (goal(text), item, text[-3000:])
    ) or item
    print("\n今天练这个（地图第 %d 项）：\n  %s\n" % (p + 1, task))

    did = read_lines("先自己做，写完空行结束（不做也可以，空行跳过）：")
    if not did:
        print("没做也没关系，随时再来。")
        return

    feedback = ask(
        "他想练「%s」。这次练的是：%s\n他做的：\n%s\n\n"
        "请只说：哪里不对（具体到他写的某一处）、下次注意什么（一句）。"
        "不要替他改写，不要给完整答案，不要夸奖。\n"
        "最后单独一行只写「过」或「再练」。" % (goal(text), task, did)
    )
    passed = feedback.endswith("过") and not feedback.endswith("再练")
    if feedback and feedback.splitlines()[-1].strip() in ("过", "再练"):
        feedback = "\n".join(feedback.splitlines()[:-1]).strip()
    if not feedback:
        feedback = read_lines("自己看一眼，哪里不对？写一句，空行结束：")

    items[p] = "- [%s] %s" % ("x" if passed else "·", item)
    save(head, items, tail)
    with open(FILE, "a", encoding="utf-8") as f:
        f.write("\n## %s\n- 练的：%s\n- 我做的：%s\n- 哪里不对：%s\n"
                % (datetime.now().strftime("%Y-%m-%d %H:%M"), task.replace("\n", " "),
                   did.replace("\n", " / "), (feedback or "（空）").replace("\n", " / ")))
    left = sum(1 for it in items if it.startswith("- [ ]"))
    print("\n" + (feedback or "记下了"))
    print("\n（已记一笔，这一项标为「%s」。地图还剩 %d 项没练。随时可以走，过几天再来。）"
          % ("过了" if passed else "练过", left))


if __name__ == "__main__":
    main()

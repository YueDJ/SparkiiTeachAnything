/* E2E fixtures: mirror the EXACT offline-fallback payloads in src-tauri/src/llm.rs. */
'use strict';

const FALLBACK_HTML = [
  '<p style="line-height:1.8">动手前先分清三样东西：<b>目标</b>（交出什么才算做完）、',
  '<b>约束</b>（哪些条件不能变）、<b>判断依据</b>（拿什么说自己对了）。',
  '把题目里对应的词圈出来，比急着写答案更省时间。下图是这一轮的顺序，不是本题的解法。</p>',
  '<svg viewBox="0 0 440 96" width="100%" height="96" xmlns="http://www.w3.org/2000/svg">',
  '<rect x="6" y="16" width="120" height="60" rx="8" fill="#1B222C" stroke="#2A323D"/>',
  '<rect x="160" y="16" width="120" height="60" rx="8" fill="#1B222C" stroke="#2A323D"/>',
  '<rect x="314" y="16" width="120" height="60" rx="8" fill="#1B222C" stroke="#2A323D"/>',
  '<text x="66" y="50" fill="#E8EDF3" font-size="13" text-anchor="middle">看清题目</text>',
  '<text x="220" y="50" fill="#E8EDF3" font-size="13" text-anchor="middle">做一版最小的</text>',
  '<text x="374" y="50" fill="#E8EDF3" font-size="13" text-anchor="middle">对照找一处</text>',
  '<path d="M130 46 H156 M284 46 H310" stroke="#E8A15D" stroke-width="2" fill="none"/>',
  '<path d="M156 46 l-7 -4 v8 z M310 46 l-7 -4 v8 z" fill="#E8A15D"/>',
  '</svg>',
  '<ul style="line-height:1.9"><li>先用自己的话复述这道题要你交出什么；</li>',
  '<li>只做一版最小的，别一次做完；</li>',
  '<li>留一处明显能改的地方，方便下一轮对照。</li></ul>'
].join('');

const MAP = [
  '写出这个方向里你能说清的 5 个词，标出最说不清的那个',
  '找出一件这个方向的真实作品或案例，写它好在哪、差在哪',
  '做出这个方向里最小的一次真实产出（一段话、一步棋、一个示意）',
  '讲给一个不懂的人听，记下他卡住的那一处',
  '对照一份靠谱的范例，找出自己产出里差得最明显的一处',
  '改掉那一处，把同样的产出重做一遍',
  '给自己出一道同类的小题，限时做完并写出判断依据',
  '复盘这两次的差别，写出下次要先确认的一件事'
];

function clarify(text) {
  const raw = String(text || '').trim();
  const focus = raw.length > 40 ? raw.slice(0, 40) + '…' : raw;
  const goal = `能独立把「${focus}」里最常见的一件事做成`;
  return {
    suggested_name: raw.slice(0, 4) || '新方向',
    goal,
    reply: `先按「${goal}」来练，大致分成说清词、看案例、做产出、改一处这几块，不合适你直接改。`,
    sections: ['先说清这个方向的词和边界', '读懂一个真实案例', '动手做一次最小产出', '回头改掉一处不对的地方'],
    map: MAP.slice()
  };
}

function items() { return MAP.map((text, i) => ({ text, state: i === 0 ? '·' : ' ' })); }

function stateView(hasDirection) {
  return {
    has_direction: !!hasDirection,
    active: hasDirection ? '你好' : '',
    goal: hasDirection ? clarify('你好').goal : '',
    directions: hasDirection ? [{ name: '你好', goal: clarify('你好').goal, done: 0, total: 8, last_note: '', active: true }] : [],
    items: hasDirection ? items() : [],
    recent: [],
    rounds: [],
    notebook: [],
    current_error_points: [],
    done: 0,
    total: hasDirection ? 8 : 0,
    last_note: '',
    has_key: false,
    offline: true,
    provider_name: 'DeepSeek',
    needs_onboarding: false
  };
}

function roundView() {
  return {
    active: '你好',
    goal: clarify('你好').goal,
    look_html: FALLBACK_HTML,
    task: MAP[0],
    control: { type: 'text' },
    items: items(),
    done: 0,
    total: 8,
    recent: [],
    no_more: false,
    look_degraded: false,
    task_degraded: false,
    degraded: false,
    error: '',
    hint_max: 2,
    hint_used: 0,
    hint_remaining: 2,
    hint_submitted: false,
    hints: [],
    misconception_feed: ''
  };
}

function historyRounds(n) {
  const out = [];
  for (let i = 0; i < n; i++) {
    out.push({
      ts: `2026-12-0${(i % 9) + 1} 10:0${i}`,
      task: `第 ${i + 1} 题的练习`,
      did: `第 ${i + 1} 次作答`,
      feedback: `第 ${i + 1} 条具体点评`,
      verdict: i % 2 === 0 ? '过（本地判定 board-v1）' : '再练（模型判定）',
      verifier: i % 2 === 0 ? 'board-v1' : 'llm-v1'
    });
  }
  return out;
}

function d2Rounds() {
  return [
    {
      ts: '2026-12-01 10:00', task: '数右边一块棋的气', did: '3 口',
      feedback: '第 2 行把气数成 3 口，漏了右边一路。',
      verdict: '再练（本地判定 board-v1）', verifier: 'board-v1',
      attribution: 'structured', error_point: '把第 2 行气数成 3 口', misconception: '漏看气',
      next_focus: '先按四个方向逐点数'
    },
    {
      ts: '2026-12-01 10:05', task: '数白棋一块的气', did: '2 口',
      feedback: '右边一路没数进去。',
      verdict: '再练（本地判定 board-v1）', verifier: 'board-v1',
      attribution: 'structured', error_point: '漏数右边一路', misconception: '漏看气',
      next_focus: '标出四个方向的空点再数'
    },
    {
      ts: '2026-12-01 10:10', task: '在棋盘上标出星位', did: '4D',
      feedback: 'D4 写成 4D，行列反了。',
      verdict: '再练（本地判定 board-v1）', verifier: 'board-v1',
      attribution: 'structured', error_point: '把行列写反了', misconception: '坐标顺序',
      next_focus: '先说列字母再写行号'
    },
    {
      ts: '2026-12-01 10:15', task: '数清三块棋的气', did: '共 6 口',
      feedback: '这次四个方向都点到了。',
      verdict: '过（本地判定 board-v1）', verifier: 'board-v1',
      attribution: 'structured', error_point: '', misconception: '',
      next_focus: '继续保持逐项数气'
    },
    {
      ts: '2026-12-01 10:20', task: '再数右边一块棋的气', did: '3 口',
      feedback: '右边一路又漏了。',
      verdict: '再练（本地判定 board-v1）', verifier: 'board-v1',
      attribution: 'structured', error_point: '数气漏了右边一路', misconception: '漏看气',
      next_focus: '先按四个方向逐点数'
    }
  ];
}

const IMAGE_HTML = [
  '<p style="line-height:1.8">下面这张图是术语示意，先看图再动手。',
  '这里补一句足够长的说明文字，用来确认图片和文字都能在承载面里正常换行显示。</p>',
  '<img src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIHWP4z8DwHwAFAAH/q842iQAAAABJRU5ErkJggg==" width="120" height="60">',
  '<img src="https://example.com/remote.png">',
  '<p onclick="alert(1)">不该有事件属性</p>',
  '<script>window.__PWNED = true;</script>'
].join('');

module.exports = { FALLBACK_HTML, IMAGE_HTML, MAP, clarify, stateView, roundView, historyRounds, d2Rounds };

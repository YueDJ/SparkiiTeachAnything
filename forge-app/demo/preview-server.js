/* FORGE 前端预览：不依赖 WebView2，给真实产品前端注入一个与 Rust 命令同形的本地 mock。 */
const http = require('http');
const fs = require('fs');
const path = require('path');

const FRONT = path.resolve(__dirname, '..', 'frontend');
const PORT = 8791;

const svgQi = '<svg viewBox="0 0 240 200" width="100%" style="max-width:260px">' +
  Array.from({length:5}, (_,i) => {
    const v = 24 + i * 38;
    return '<line x1="24" y1="'+v+'" x2="176" y2="'+v+'" stroke="#2A323D" stroke-width="0.8"/>' +
           '<line x1="'+v+'" y1="24" x2="'+v+'" y2="176" stroke="#2A323D" stroke-width="0.8"/>';
  }).join('') +
  '<circle cx="100" cy="100" r="9" fill="#C9D0D8"/><circle cx="138" cy="100" r="9" fill="#C9D0D8"/>' +
  '<circle cx="62" cy="100" r="3" fill="none" stroke="#93B9C4"/>' +
  '<circle cx="100" cy="62" r="3" fill="none" stroke="#93B9C4"/>' +
  '<circle cx="100" cy="138" r="3" fill="none" stroke="#93B9C4"/>' +
  '<circle cx="176" cy="100" r="3" fill="none" stroke="#93B9C4"/>' +
  '<text x="186" y="46" fill="#93B9C4" font-size="11">气</text>' +
  '<text x="24" y="196" fill="#6C7885" font-size="11">交叉点</text></svg>';

const svgFlow = '<svg viewBox="0 0 260 160" width="100%" style="max-width:260px">' +
  ['文本','token','向量','层','输出'].map((s,i) => {
    const x = 28 + i * 56;
    return '<rect x="'+(x-14)+'" y="60" width="28" height="28" fill="none" stroke="'+(i===2?'#93B9C4':'#2A323D')+'"/>' +
      '<text x="'+x+'" y="104" fill="'+(i===2?'#93B9C4':'#6C7885')+'" font-size="11" text-anchor="middle">'+s+'</text>' +
      (i<4 ? '<line x1="'+(x+15)+'" y1="74" x2="'+(x+40)+'" y2="74" stroke="#2A323D"/>' : '');
  }).join('') + '<text x="28" y="30" fill="#6C7885" font-size="11">一次前向</text></svg>';

const svgDialog = '<svg viewBox="0 0 260 170" width="100%" style="max-width:260px">' +
  [[20,24,160,40],[90,76,150,40],[20,128,140,36]].map(([x,y,w,h],i) =>
    '<rect x="'+x+'" y="'+y+'" width="'+w+'" height="'+h+'" rx="3" fill="none" stroke="'+(i===1?'#93B9C4':'#2A323D')+'"/>' +
    [0,1].map(k => '<line x1="'+(x+14)+'" y1="'+(y+14+k*11)+'" x2="'+(x+w-22)+'" y2="'+(y+14+k*11)+'" stroke="'+(i===1?'#93B9C4':'#2A323D')+'" opacity="0.6"/>').join('')
  ).join('') + '<text x="20" y="16" fill="#6C7885" font-size="11">客户</text><text x="90" y="68" fill="#93B9C4" font-size="11">你</text></svg>';

const D = [
  { name:'围棋', goal:'一眼看出一块棋的气', stuck:'气', idx:3,
    map:['数清单块棋的气','认出只剩一口气的形','在棋盘上落子提掉它','分辨真眼与假眼','读出一块棋的死活','复盘一次提子顺序','换一种局面再数一次','对着实战谱指出气'],
    task:'白棋三子只剩一口气，落下最后一子。', look:svgQi,
    control:{type:'board',size:5,stones:[[0,2],[0,3],[1,1],[1,2],[1,3],[2,1],[2,2],[2,3],[3,2]],answer:[2,4]},
    pass:'提掉白三子，气算对了。', fail:'那一口不与白棋相邻，它还连着。' },
  { name:'AI', goal:'说清一句话怎么变成向量', stuck:'token', idx:5,
    map:['把一句话切成 token','说出向量是什么','指出注意力在比什么','分清权重与参数','读懂一次前向的层','解释上下文窗口','说清训练与推理的差别','用一张图讲完一次生成'],
    task:'一句话 12 个字，为什么可能切成 14 个 token？', look:svgFlow,
    control:{type:'choice',options:['按字切','按词切','按子词片段','按标点切']},
    pass:'对，子词片段可以比字更碎。', fail:'token 不是字，也不是整词。' },
  { name:'销售技巧', goal:'问出客户真实的顾虑', stuck:'再看看', idx:1,
    map:['把「再看看」翻成一个问题','把功能说明改成一句价值','标出拜访里的决策角色','写出三种回应「太贵了」','画一次决策链','写能拿到下一步的收尾','复盘一次丢单的最早信号','设计一个让步条件'],
    task:'客户只说「再看看」，写一句能问出真实原因的话。', look:svgDialog,
    control:{type:'text'},
    pass:'问到了真实顾虑，可以往下走。', fail:'这句还是在做介绍，没问出卡在哪。' }
];

const S = { active:'围棋', view:'round', petHidden:false, submitted:false, passed:false,
  tokens:24860, model:'hunyuan', qualityModel:'hunyuan', key:'', listeners:{}, draft:[] };
const cur = () => D.find(d => d.name === S.active) || D[0];
const items = () => cur().map.map((text,i) => ({text, state: i < cur().idx ? 'x' : i === cur().idx ? '·' : ' '}));
const dirs = () => D.map(d => ({name:d.name, goal:d.goal, done:d.idx, total:8, last_note:d.stuck, active:d.name===S.active}));
const stateView = () => ({has_direction:true, active:S.active, goal:cur().goal, directions:dirs(),
  items:items(), recent:['- 练的：'+cur().map[Math.max(0,cur().idx-1)], '- 哪里不对：'+cur().stuck+'没对上'],
  done:cur().idx, total:8, last_note:cur().stuck, has_key:false});

const mock = `(() => {
const emit=(n,p)=>{ (window.__FORGE_LISTENERS[n]||[]).forEach(f=>f({payload:p})); };
window.__FORGE_LISTENERS={};
const go=f=>{ setTimeout(()=>{location.href=f},30); return Promise.resolve({}); };
const invoke=async (cmd,a={}) => {
  const base='http://'+location.host+'/__state';
  const r=await fetch(base,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({cmd,args:a})});
  const j=await r.json();
  if(j.go) go(j.go);
  if(j.view) emit('forge-view',j.view);
  return j.data===undefined?{}:j.data;
};
window.__TAURI__={core:{invoke},event:{listen:(n,f)=>{(window.__FORGE_LISTENERS[n]=window.__FORGE_LISTENERS[n]||[]).push(f);return Promise.resolve(()=>{});}}};
window.__TAURI_INTERNALS__={invoke};
})();`;

http.createServer((req,res) => {
  const url = new URL(req.url, 'http://localhost');
  if (url.pathname === '/__state' && req.method === 'POST') {
    let body=''; req.on('data',c=>body+=c);
    req.on('end',()=>{
      let out={};
      try { out = handle(JSON.parse(body||'{}')); } catch(e) { out = {data:{}}; }
      res.writeHead(200,{'Content-Type':'application/json; charset=utf-8'}); res.end(JSON.stringify(out));
    });
    return;
  }
  if (url.pathname === '/__mock.js') {
    res.writeHead(200,{'Content-Type':'application/javascript; charset=utf-8'}); res.end(mock); return;
  }
  const name = url.pathname === '/' ? 'board.html' : url.pathname.replace(/^\//,'');
  const file = path.join(FRONT, name);
  if (!file.startsWith(FRONT) || !fs.existsSync(file)) { res.writeHead(404); res.end('not found'); return; }
  let text = fs.readFileSync(file,'utf8');
  const type = file.endsWith('.js') ? 'application/javascript' : 'text/html';
  if (file.endsWith('.html')) text = text.replace(/<head>/i, '<head>\n<script src="/__mock.js"></script>');
  res.writeHead(200,{'Content-Type':type+'; charset=utf-8','Cache-Control':'no-store'});
  res.end(text);
}).listen(PORT,'127.0.0.1',()=>console.log('FORGE preview: http://127.0.0.1:'+PORT+'/'));

function handle({cmd,args={}}) {
  const d = cur();
  switch(cmd) {
    case 'get_state': return {data:stateView()};
    case 'get_round': return {data:{active:S.active, goal:d.goal, look_html:d.look, task:d.task,
      control:d.control, items:items(), done:d.idx, total:8, recent:stateView().recent, no_more:false}};
    case 'submit_round': {
      const v=String(args.did||'').trim();
      S.passed = d.control.type==='choice' ? v===d.control.options[2] :
                 d.control.type==='board' ? v==='E3' : v.length>=6;
      S.submitted=true; S.tokens+=320;
      if(S.passed) d.idx=Math.min(8,d.idx+1);
      return {data:{feedback:S.passed?d.pass:d.fail, passed:S.passed, left:8-d.idx, done:d.idx, total:8, items:items()}};
    }
    case 'clarify': return {data:{goal:'能在真实局面里做到「'+String(args.text||'').slice(0,10)+'」，并说清依据。',
      reply:'先按能独立做一次来练，想先攻其中一块也直接说。', sections:['看清边界','写出一次尝试','指出不对'],
      map:['看清'+String(args.text||'').slice(0,6)+'的边界','写出一次自己的尝试','指出其中一处不对','换一种情形再做一次','把做过的写进日志','回头翻上一笔比较'],
      suggested_name:String(args.text||'新方向').slice(0,4)}};
    case 'create_direction': return {data:stateView()};
    case 'switch_direction': S.active=args.name||S.active; S.submitted=false; return {data:stateView()};
    case 'new_direction': return {data:stateView()};
    case 'system': return {data:{directions:dirs(), active:S.active, total_tokens:S.tokens, calls:23,
      month_tokens:S.tokens, month:'2026-12', model:S.model, base_url:'https://api.openai.com/v1',
      has_key:false, logs_path:'%LOCALAPPDATA%\\\\com.forge.desktop\\\\forge\\\\logs',
      pet_hidden:S.petHidden, quality_model:S.qualityModel}};
    case 'set_settings': if(args.model)S.model=args.model; if(args.quality_model)S.qualityModel=args.quality_model;
      return {data:handle({cmd:'system'}).data};
    case 'show_board': return {go:'/board.html', view:'round'};
    case 'show_log_view': return {go:'/board.html', view:'log'};
    case 'show_pet_menu': return {go:'/pet-menu.html'};
    case 'show_sys_menu': return {go:'/panel.html'};
    case 'hide_pet': S.petHidden=true; return {go:'/panel.html'};
    case 'wake_pet': S.petHidden=false; return {go:'/pet.html'};
    case 'hide_board': case 'hide_pet_menu': case 'hide_sys_menu': return {go:'/pet.html'};
    default: return {data:{}};
  }
}

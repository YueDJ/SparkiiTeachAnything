/* Phase I product agent mode UI (Conductor plan negotiation, progress states, sandboxed page shell,
   in-page Grader feedback with same-artboard fallback, unified learner feedback -> local revision,
   records/continuation). Runs inside the real board.html WebView and uses only Rust IPC commands. */
(function () {
  'use strict';
  var A = null;

  var CSS = [
    '#agent-root{font-family:"Segoe UI","Microsoft YaHei","PingFang SC","Noto Sans CJK SC",system-ui,sans-serif;color:#E2E9EF;font-size:14px;line-height:1.6;width:100%;-webkit-user-select:text;user-select:text;}',
    '#surface.agent-active{width:min(1280px, calc(100vw - 36px));margin:0 auto;}',
    '#agent-root .ag-app{padding:24px 28px;box-sizing:border-box;width:100%;}',
    '@media (max-width:1000px){#agent-root .ag-app{padding:24px;}}',
    '#agent-root .ag-shell{width:100%;max-width:1120px;margin:0 auto;border-radius:22px;overflow:hidden;border:1px solid rgba(196,212,224,.12);background:radial-gradient(120% 90% at 86% -12%, rgba(156,198,210,.10), transparent 62%),linear-gradient(180deg, rgba(255,255,255,.04), rgba(255,255,255,0) 150px),rgba(17,22,28,.82);box-shadow:0 18px 50px rgba(0,0,0,.35),inset 0 1px 0 rgba(255,255,255,.06);}',
    '#agent-root .ag-shell.size-compact{max-width:760px;}',
    '#agent-root .ag-shell.size-standard{max-width:1120px;}',
    '#agent-root .ag-shell.size-fullscreen{max-width:100%;}',
    '#agent-root .ag-head{padding:12px 18px 9px;border-bottom:1px solid rgba(196,212,224,.08);}',
    '#agent-root .ag-brandrow{display:flex;justify-content:space-between;align-items:center;gap:10px;flex-wrap:wrap;margin-bottom:6px;}',
    '#agent-root .ag-brand{display:inline-flex;align-items:center;gap:8px;font-size:12.5px;letter-spacing:.04em;color:#E2E9EF;}',
    '#agent-root .ag-brand svg{display:block;color:#9CC6D2;}',
    '#agent-root .ag-sub{font-size:11px;letter-spacing:.12em;text-transform:uppercase;color:#8A98A6;padding-left:8px;border-left:1px solid rgba(196,212,224,.16);}',
    '#agent-root .ag-badges{display:inline-flex;gap:6px;flex-wrap:wrap;align-items:center;}',
    '#agent-root .ag-badge{font-size:11px;line-height:1.4;letter-spacing:.05em;color:#8A98A6;border:1px solid rgba(196,212,224,.18);border-radius:999px;padding:2px 8px;background:rgba(255,255,255,.02);white-space:nowrap;}',
    '#agent-root .ag-badge.accent{color:#9CC6D2;border-color:rgba(156,198,210,.42);background:rgba(156,198,210,.07);}',
    '#agent-root .ag-badge.pass{color:#8FC7A8;border-color:rgba(143,199,168,.42);background:rgba(143,199,168,.07);}',
    '#agent-root .ag-badge.warn{color:#E8A15D;border-color:rgba(232,161,93,.45);background:rgba(232,161,93,.08);}',
    '#agent-root .ag-title{margin:0 0 2px;font-size:18px;font-weight:600;line-height:1.35;color:#E2E9EF;overflow-wrap:anywhere;}',
    '#agent-root .ag-lead{margin:0;font-size:12.5px;line-height:1.5;color:#8A98A6;max-width:900px;overflow-wrap:anywhere;}',
    '#agent-root .ag-stage{padding:0 14px 10px;display:flex;flex-direction:column;min-height:0;}',
    '#agent-root .ag-frame-wrap{position:relative;height:clamp(360px, calc(100vh - 250px), 560px);border-radius:14px;border:1px solid rgba(196,212,224,.12);background:rgba(8,12,16,.42);box-shadow:inset 0 1px 0 rgba(255,255,255,.03);overflow:hidden;}',
    '#agent-root #agent-frame{position:absolute;inset:0;width:100%;height:100%;border:0;background:transparent;display:block;}',
    '#agent-root .ag-overlay{position:absolute;inset:0;display:flex;align-items:center;justify-content:center;gap:10px;color:#8A98A6;font-size:13px;background:rgba(11,16,21,.62);backdrop-filter:blur(4px);z-index:4;}',
    '#agent-root .ag-overlay[hidden]{display:none;}',
    '#agent-root .ag-spinner{width:15px;height:15px;border-radius:50%;border:1.5px solid rgba(196,212,224,.2);border-top-color:#9CC6D2;animation:agspin .8s linear infinite;flex:none;}',
    '@keyframes agspin{to{transform:rotate(360deg);}}',
    '#agent-root .ag-toolbar{display:flex;align-items:center;justify-content:space-between;gap:10px;margin-top:8px;min-height:34px;flex-wrap:wrap;}',
    '#agent-root .ag-status{display:inline-flex;align-items:center;gap:6px;font-size:12px;color:#8A98A6;min-width:0;flex-wrap:wrap;}',
    '#agent-root .ag-dot{width:7px;height:7px;border-radius:50%;background:#8A98A6;display:inline-block;flex:none;}',
    '#agent-root .ag-dot.ready{background:#8FC7A8;box-shadow:0 0 0 3px rgba(143,199,168,.12);}',
    '#agent-root .ag-dot.warn{background:#E8A15D;box-shadow:0 0 0 3px rgba(232,161,93,.12);}',
    '#agent-root .ag-acts{display:inline-flex;align-items:center;gap:6px;flex-wrap:wrap;}',
    '#agent-root .ag-btn{font:inherit;font-size:12.5px;line-height:1.4;color:#E2E9EF;background:rgba(255,255,255,.03);border:1px solid rgba(196,212,224,.18);border-radius:999px;padding:5px 12px;cursor:pointer;}',
    '#agent-root .ag-btn:hover{border-color:#9CC6D2;background:rgba(156,198,210,.08);color:#9CC6D2;}',
    '#agent-root .ag-btn:disabled{opacity:.42;cursor:default;}',
    '#agent-root .ag-btn.primary{border-color:rgba(156,198,210,.55);background:rgba(156,198,210,.14);color:#9CC6D2;font-weight:600;}',
    '#agent-root .ag-btn.link{border:0;background:none;padding:4px 6px;color:#9CC6D2;}',
    '#agent-root .ag-btn.danger{color:#E07A7A;border-color:rgba(224,122,122,.35);}',
    '#agent-root .ag-hint-panel{position:absolute;top:10px;right:10px;width:min(340px, calc(100% - 20px));z-index:6;border-radius:14px;padding:11px 13px;background:rgba(19,25,31,.95);border:1px solid rgba(196,212,224,.22);box-shadow:0 16px 40px rgba(0,0,0,.42);font-size:13px;}',
    '#agent-root .ag-hint-panel[hidden]{display:none;}',
    '#agent-root .ag-hint-head{display:flex;justify-content:space-between;align-items:center;margin-bottom:5px;color:#9CC6D2;font-size:11.5px;letter-spacing:.08em;}',
    '#agent-root .ag-hint-list{margin:0;padding-left:17px;display:flex;flex-direction:column;gap:5px;font-size:13px;line-height:1.55;}',
    '#agent-root .ag-hint-foot{display:flex;justify-content:space-between;align-items:center;margin-top:8px;font-size:11.5px;color:#8A98A6;gap:8px;}',
    '#agent-root .ag-fb-fallback{position:absolute;left:12px;right:12px;bottom:12px;z-index:5;padding:11px 13px;border-radius:12px;border:1px solid rgba(196,212,224,.22);background:rgba(19,25,31,.95);box-shadow:0 12px 30px rgba(0,0,0,.4);font-size:13px;line-height:1.55;}',
    '#agent-root .ag-fb-fallback[hidden]{display:none;}',
    '#agent-root .ag-fb-fallback[data-verdict="pass"]{border-color:rgba(143,199,168,.5);background:rgba(20,36,30,.95);}',
    '#agent-root .ag-fb-fallback[data-verdict="retry"],#agent-root .ag-fb-fallback[data-verdict="partial"]{border-color:rgba(232,161,93,.5);background:rgba(36,28,20,.95);}',
    '#agent-root .ag-fb-title{font-size:11.5px;letter-spacing:.08em;color:#9CC6D2;margin-bottom:3px;}',
    '#agent-root .ag-fb-meta{margin-top:4px;font-size:12px;color:#8A98A6;}',
    '#agent-root .ag-host-fallback{position:absolute;inset:0;overflow:auto;padding:18px 20px;background:linear-gradient(180deg, rgba(17,22,28,.86), rgba(11,16,21,.93));z-index:7;}',
    '#agent-root .ag-host-fallback[hidden]{display:none;}',
    '#agent-root .ag-host-fallback h2{margin:4px 0 6px;font-size:17px;font-weight:600;}',
    '#agent-root .ag-host-fallback textarea{width:100%;min-height:70px;background:rgba(24,31,39,.9);color:#E2E9EF;border:1px solid rgba(196,212,224,.22);border-radius:10px;padding:8px 10px;font:inherit;font-size:14px;margin-top:8px;}',
    '#agent-root .ag-host-fallback .ag-fb-card{border:1px solid rgba(196,212,224,.18);border-radius:12px;padding:11px 13px;background:rgba(255,255,255,.025);font-size:13.5px;line-height:1.65;margin-top:8px;}',
    '#agent-root .ag-host-fallback .ag-fb-note{color:#E8A15D;font-size:12px;margin-top:6px;}',
    '#agent-root .ag-review-panel{margin-top:8px;padding:10px 12px;border-radius:12px;border:1px solid rgba(156,198,210,.28);background:rgba(156,198,210,.06);font-size:13px;line-height:1.6;}',
    '#agent-root .ag-review-panel[hidden]{display:none;}',
    '#agent-root .ag-progress-card{border-radius:16px;border:1px solid rgba(196,212,224,.12);background:rgba(24,31,39,.72);padding:16px 18px;display:grid;gap:12px;}',
    '#agent-root .ag-progress-head{display:flex;align-items:center;gap:10px;flex-wrap:wrap;}',
    '#agent-root .ag-progress-title{font-size:17px;font-weight:600;}',
    '#agent-root .ag-progress-msg{color:#8A98A6;font-size:13px;margin-left:26px;}',
    '#agent-root .ag-timeline{display:grid;grid-template-columns:repeat(5,1fr);gap:7px;}',
    '@media (max-width:760px){#agent-root .ag-timeline{grid-template-columns:1fr;}}',
    '#agent-root .ag-tstep{border:1px solid rgba(196,212,224,.1);border-radius:12px;padding:9px 10px;background:rgba(255,255,255,.02);}',
    '#agent-root .ag-tstep.done{border-color:rgba(143,199,168,.36);background:rgba(143,199,168,.055);}',
    '#agent-root .ag-tstep.active{border-color:rgba(156,198,210,.48);background:rgba(156,198,210,.085);}',
    '#agent-root .ag-tstep.retry{border-color:rgba(232,161,93,.48);background:rgba(232,161,93,.075);}',
    '#agent-root .ag-tstep .ag-tname{font-size:12px;font-weight:600;display:flex;align-items:center;gap:5px;}',
    '#agent-root .ag-tstep .ag-tdot{width:7px;height:7px;border-radius:50%;background:rgba(196,212,224,.25);display:inline-block;}',
    '#agent-root .ag-tstep.done .ag-tdot{background:#8FC7A8;}',
    '#agent-root .ag-tstep.active .ag-tdot{background:#9CC6D2;box-shadow:0 0 0 3px rgba(156,198,210,.14);}',
    '#agent-root .ag-tstep.retry .ag-tdot{background:#E8A15D;}',
    '#agent-root .ag-tstep .ag-tdesc{font-size:11px;color:#8A98A6;margin-top:3px;line-height:1.4;}',
    '#agent-root .ag-progress-current{font-size:12.5px;color:#8A98A6;line-height:1.55;padding:9px 11px;border-radius:11px;border:1px solid rgba(196,212,224,.09);background:rgba(255,255,255,.015);}',
    '#agent-root .ag-tstep.done .ag-tdot::after{content:"";}',
    '#agent-root .ag-entry-row{display:flex;gap:8px;flex-wrap:wrap;align-items:center;}',
    '#agent-root .ag-entry-input{flex:1;min-width:220px;background:rgba(24,31,39,.9);color:#E2E9EF;border:1px solid rgba(196,212,224,.22);border-radius:10px;padding:9px 11px;font:inherit;font-size:14px;}',
    '#agent-root .ag-entry-input:focus{outline:none;border-color:#9CC6D2;}',
    '#agent-root .ag-dir-items{display:flex;flex-direction:column;gap:5px;margin-top:8px;font-size:12.5px;color:#8A98A6;}',
    '#agent-root .ag-dir-item{display:flex;gap:7px;align-items:flex-start;}',
    '#agent-root .ag-dir-item .mk{color:#9CC6D2;font-family:monospace;flex:none;}',
    '#agent-root .ag-dir-item.done .mk{color:#8FC7A8;}',
    '#agent-root .ag-badge.info{color:#9CC6D2;border-color:rgba(156,198,210,.32);background:rgba(156,198,210,.05);}',
    '#agent-root .ag-history{display:flex;flex-direction:column;gap:4px;font-size:12px;color:#8A98A6;}',
    '#agent-root .ag-history .ag-hrow{display:flex;justify-content:space-between;gap:12px;border-bottom:1px dashed rgba(196,212,224,.08);padding-bottom:3px;}',
    '#agent-root .ag-plan-body{padding:16px 18px 20px;display:grid;gap:14px;}',
    '#agent-root .ag-card{border:1px solid rgba(196,212,224,.12);border-radius:16px;background:rgba(24,31,39,.68);padding:13px 15px;}',
    '#agent-root .ag-card.soft{background:rgba(255,255,255,.02);}',
    '#agent-root .ag-kicker{font-size:11px;letter-spacing:.1em;text-transform:uppercase;color:#9CC6D2;margin-bottom:5px;}',
    '#agent-root .ag-card h2{margin:0 0 5px;font-size:15px;font-weight:600;}',
    '#agent-root .ag-card h3{margin:0 0 4px;font-size:13.5px;font-weight:600;}',
    '#agent-root .ag-card p{margin:0;color:#8A98A6;font-size:13px;line-height:1.6;}',
    '#agent-root .ag-grid2{display:grid;grid-template-columns:1.1fr .9fr;gap:12px;}',
    '@media (max-width:820px){#agent-root .ag-grid2{grid-template-columns:1fr;}}',
    '#agent-root .ag-units{display:grid;grid-template-columns:1fr 1fr;gap:9px;margin-top:10px;}',
    '@media (max-width:780px){#agent-root .ag-units{grid-template-columns:1fr;}}',
    '#agent-root .ag-unit{border:1px solid rgba(196,212,224,.12);border-radius:13px;padding:10px 12px;background:rgba(255,255,255,.02);}',
    '#agent-root .ag-unit.mod{border-left:3px solid #E8A15D;}#agent-root .ag-unit.add{border-left:3px solid #9CC6D2;}#agent-root .ag-unit.kept{border-left:3px solid #8FC7A8;}',
    '#agent-root .ag-unit .ag-uhead{display:flex;gap:7px;align-items:center;flex-wrap:wrap;margin-bottom:4px;}',
    '#agent-root .ag-uid{font-family:"Cascadia Code","Consolas",monospace;font-size:11px;color:#9CC6D2;border:1px solid rgba(156,198,210,.3);border-radius:6px;padding:1px 6px;}',
    '#agent-root .ag-utitle{font-weight:600;font-size:13.5px;}',
    '#agent-root .ag-what{font-size:12.5px;color:#E2E9EF;line-height:1.55;}',
    '#agent-root .ag-meta{font-size:11.5px;color:#8A98A6;display:flex;gap:9px;flex-wrap:wrap;margin-top:5px;}',
    '#agent-root .ag-unit ul{margin:5px 0 0 15px;padding:0;font-size:11.5px;color:#8A98A6;line-height:1.5;}',
    '#agent-root .ag-tagline{font-size:11.5px;color:#8FC7A8;margin-top:4px;}',
    '#agent-root .ag-chips{display:flex;gap:6px;flex-wrap:wrap;margin:7px 0;}',
    '#agent-root .ag-chip{font-size:11.5px;border-radius:999px;padding:2px 9px;border:1px solid rgba(196,212,224,.2);background:rgba(255,255,255,.02);color:#8A98A6;}',
    '#agent-root .ag-chip.kept{color:#8FC7A8;border-color:rgba(143,199,168,.4);}#agent-root .ag-chip.mod{color:#E8A15D;border-color:rgba(232,161,93,.4);}#agent-root .ag-chip.removed{color:#E07A7A;border-color:rgba(224,122,122,.4);}#agent-root .ag-chip.added{color:#9CC6D2;border-color:rgba(156,198,210,.4);}',
    '#agent-root .ag-bubble{border:1px solid rgba(156,198,210,.32);border-left:3px solid #9CC6D2;border-radius:12px;padding:10px 13px;background:rgba(156,198,210,.06);font-size:13px;line-height:1.65;}',
    '#agent-root .ag-bubble .ag-who{font-size:11px;letter-spacing:.08em;color:#9CC6D2;margin-bottom:3px;}',
    '#agent-root .ag-sources{display:flex;flex-direction:column;gap:5px;margin-top:7px;}',
    '#agent-root .ag-source{font-size:11.5px;color:#8A98A6;border-left:2px solid rgba(196,212,224,.18);padding-left:8px;overflow-wrap:anywhere;}',
    '#agent-root .ag-source b{color:#E2E9EF;font-weight:500;}',
    '#agent-root .ag-version-row{display:flex;gap:6px;flex-wrap:wrap;align-items:center;margin:8px 0 0;}',
    '#agent-root .ag-vbtn{font:inherit;font-size:11.5px;border:1px solid rgba(196,212,224,.18);border-radius:999px;padding:3px 9px;background:rgba(255,255,255,.02);color:#8A98A6;cursor:pointer;}',
    '#agent-root .ag-vbtn.on{color:#9CC6D2;border-color:rgba(156,198,210,.45);background:rgba(156,198,210,.08);}',
    '#agent-root .ag-plan-fb{margin-top:10px;border-top:1px solid rgba(196,212,224,.1);padding-top:10px;}',
    '#agent-root .ag-plan-fb input{width:100%;box-sizing:border-box;background:rgba(24,31,39,.9);color:#E2E9EF;border:1px solid rgba(196,212,224,.22);border-radius:10px;padding:8px 10px;font:inherit;font-size:13.5px;}',
    '#agent-root .ag-plan-fb input:focus{outline:none;border-color:#9CC6D2;}',
    '#agent-root .ag-actions{display:flex;justify-content:space-between;align-items:center;gap:10px;flex-wrap:wrap;}',
    '#agent-root .ag-note{font-size:12px;color:#8A98A6;}',
    '#agent-root .ag-error-card{border:1px solid rgba(224,122,122,.4);background:rgba(224,122,122,.07);border-radius:14px;padding:14px 16px;font-size:13.5px;line-height:1.6;}',
    '#agent-root .ag-error-card h2{margin:0 0 5px;font-size:16px;color:#E07A7A;}',
    '#agent-root .ag-done{padding:18px 20px;display:grid;gap:12px;}',
    '#agent-root .ag-items{display:grid;gap:5px;}',
    '#agent-root .ag-item{font-size:13px;display:flex;gap:8px;align-items:flex-start;color:#E2E9EF;}',
    '#agent-root .ag-item .mk{color:#9CC6D2;font-family:monospace;flex:none;}',
    '#agent-root .ag-item.done .mk{color:#8FC7A8;}',
    '#agent-root .ag-item.skip{color:#8A98A6;}',
    '#agent-root .ag-toast{position:fixed;left:34px;bottom:28px;font-size:12.5px;color:#8A98A6;z-index:20;}',
    '#agent-root .ag-light-note{font-size:11.5px;color:#8A98A6;}'
  ].join('\n');

  function esc(s) {
    return String(s === null || s === undefined ? '' : s).replace(/[&<>"']/g, function (c) {
      return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c];
    });
  }
  function escAttr(s) { return esc(s).replace(/"/g, '&quot;'); }
  function cut(s, n) { s = String(s == null ? '' : s).replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n) + '…' : s; }
  function calmResearchText(raw) {
    var t = String(raw == null ? '' : raw);
    ['没有抓取到网上的信息', '没有抓取到网络信息', '未抓取到网上的信息', '未抓取到网络信息', '没有抓取到任何网上信息', '联网抓取失败', '网络抓取失败', '抓取失败'].forEach(function (w) { t = t.split(w).join('未联网检索'); });
    return t.split('没有抓取到').join('未联网检索');
  }
  function currentStateView() { try { return (A && A.opts && A.opts.state && A.opts.state()) || {}; } catch (e) { return {}; } }
  function brandSvg() { return '<svg viewBox="0 0 24 24" width="18" height="18"><circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" stroke-width="1.4"/><circle cx="12" cy="12" r="3.2" fill="currentColor"/><path d="M12 3v4M12 17v4M3 12h4M17 12h4" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/></svg>'; }
  function modeBadgeHtml() {
    var st = currentStateView();
    var online = !!(st.has_key && !st.offline);
    if (online) return '<span class="mode-badge online" data-agent-mode="online">' + esc(st.provider_name || '已配置模型') + '</span>';
    return '<span class="mode-badge offline" data-agent-mode="offline">离线模式</span>';
  }
  function hideBoardBtn() {
    return '<button type="button" class="ag-btn link" data-agent-act="hide-board" title="收起黑板（可从桌宠圆点或托盘恢复）">收起</button>';
  }
  function brandHeadHtml(sub, extraBadges) {
    return '<div class="ag-head"><div class="ag-brandrow"><div class="ag-brand">' + brandSvg()
      + '<span>Sparky Learn Anything</span><span class="ag-sub">' + esc(sub) + '</span></div>'
      + '<div class="ag-badges">' + (extraBadges || modeBadgeHtml()) + hideBoardBtn() + '</div></div>';
  }
  function nowMs() { return Date.now(); }
  function fmtTime(ts) {
    try { var d = new Date(ts); return String(d.getHours()).padStart(2, '0') + ':' + String(d.getMinutes()).padStart(2, '0') + ':' + String(d.getSeconds()).padStart(2, '0'); }
    catch (e) { return ''; }
  }
  function safeCall(cmd, args) { return A.opts.call(cmd, args || {}); }
  function errText(e) { return String((e && (e.message || e)) || '未知错误'); }
  function isCancelled(e) { return /已取消/.test(errText(e)); }

  function makeState() {
    return {
      active: false, view: null, rootFocused: false,
      stateView: null, planView: null, step: null, pending: null,
      progress: null, error: null, cancelledInfo: null, done: null,
      frame: null, frameReady: false, readyTimer: null, auditIframe: null,
      probe: null, attempts: [], hints: [], hintsRevealed: 0, hintsUsed: 0, hintsOpen: false,
      theme: 'dark', lastFeedback: null, ackTimer: null, pendingAttempt: null,
      grading: false, revBusy: false, busy: false, inlineProgress: null,
      review: null, reviewOpen: false, reviewBusy: false,
      hostFallback: null, repairAttempts: 0, currentStepOpts: null,
      phaseListenerBound: false, toast: '', errorRetry: null, flowGen: 0,
      entryText: '', direction: '', resumeFallback: null
    };
  }

  function activate() {
    if (!A.active) {
      A.active = true;
      A.opts.activateRoot(true);
      A.root.hidden = false;
    }
    if (A.opts.setAgentMode) A.opts.setAgentMode(true);
    A.root.hidden = false;
  }
  function deactivate() {
    if (!A || !A.active) return;
    clearTimers();
    if (A.auditIframe) { try { A.auditIframe.remove(); } catch (e) {} A.auditIframe = null; }
    A.active = false;
    A.flowGen = (A.flowGen || 0) + 1;
    A.frame = null;
    if (A.opts.setAgentMode) A.opts.setAgentMode(false);
    if (A.root) A.root.hidden = true;
    if (A.opts.activateRoot) A.opts.activateRoot(false);
  }
  function clearTimers() {
    if (A.readyTimer) { clearTimeout(A.readyTimer); A.readyTimer = null; }
    if (A.ackTimer) { clearTimeout(A.ackTimer); A.ackTimer = null; }
  }

  function setRootHtml(html) {
    activate();
    A.root.innerHTML = html;
    A.root.hidden = false;
    fit();
  }
  function fit() {
    if (!A || !A.active) return;
    // Ask Tauri board window to a comfortable agent size; backend clamps to screen.
    // Keep a stable large window across plan / progress / step so the hidden audit iframe
    // and the final displayed iframe have the same viewport (prevents audit/display layout drift).
    var w = A.view === 'plan' ? 1240 : 1240;
    var h = 840;
    if (A.opts.isMockWindow) { /* still call resize_board like real app */ }
    try { safeCall('resize_board', { w: w, h: h }).catch(function () {}); } catch (e) {}
  }
  function toast(msg) {
    A.toast = msg || '';
    var el = A.root ? A.root.querySelector('#ag-toast') : null;
    if (el) el.textContent = A.toast;
  }

  // ---------------------------------------------------------------- single-track home views
  function renderEntry() {
    clearTimers();
    A.view = 'entry';
    A.error = null; A.cancelledInfo = null;
    A.direction = '';
    var st = currentStateView();
    var dirs = Array.isArray(st.directions) ? st.directions : [];
    var dirHtml = dirs.length
      ? '<div class="ag-card soft" style="margin-top:12px"><div class="ag-kicker">已有方向</div><div class="ag-chips">'
        + dirs.slice(0, 8).map(function (d) {
          var name = String((d && d.name) || '');
          return '<button type="button" class="ag-btn" data-agent-act="open-direction" data-name="' + escAttr(name) + '">' + esc(name) + '</button>';
        }).join('') + '</div></div>'
      : '';
    var html = '<div class="ag-app" data-agent-view="entry" data-agent-entry><div class="ag-shell">'
      + brandHeadHtml('Agent · 学习入口', modeBadgeHtml() + '<span class="ag-badge accent">在线 Agent</span>')
      + '<h1 class="ag-title">想学什么？</h1>'
      + '<p class="ag-lead">输入一个领域或目标；Conductor 会先联网调研（不可用时诚实回退到模型知识），生成可协商的学习计划，再逐步生成互动学习页。</p></div>'
      + '<div class="ag-plan-body"><div class="ag-card"><div class="ag-kicker">从这里开始</div>'
      + '<div class="ag-entry-row"><input class="ag-entry-input" data-field="ask" id="agent-entry-input" placeholder="例如：围棋 / 电子电路 / 摄影布光…" value="' + escAttr(A.entryText || '') + '" spellcheck="false">'
      + '<button type="button" class="ag-btn primary" data-agent-act="start-plan">开始规划</button></div>'
      + '<div class="ag-note" style="margin-top:8px">不会先让你编辑旧版大纲；计划会以可协商的 v1 呈现，可继续反馈调整或确认后开始学习。</div>'
      + '<div class="ag-actions" style="margin-top:12px"><span class="ag-note">密钥只保存在本机；导出的备份不含密钥。</span>'
      + '<span style="display:flex;gap:8px;flex-wrap:wrap"><button type="button" class="ag-btn" data-agent-act="open-providers">模型设置</button>'
      + (st.has_direction ? '<button type="button" class="ag-btn" data-agent-act="open-log">查看记录</button>' : '') + '</span></div></div>'
      + dirHtml + '</div></div></div>';
    setRootHtml(html);
    var input = A.root.querySelector('#agent-entry-input');
    if (input) { try { input.focus(); } catch (e) {} }
  }

  function renderOffline() {
    clearTimers();
    A.view = 'offline';
    A.error = null; A.cancelledInfo = null;
    var st = currentStateView();
    A.direction = String(st.active || '');
    var html = '<div class="ag-app" data-agent-view="offline" data-agent-offline><div class="ag-shell">'
      + brandHeadHtml('离线模式', '<span class="mode-badge offline" data-agent-mode="offline">离线模式</span>')
      + '<h1 class="ag-title">离线模式 · 未配置模型</h1>'
      + '<p class="ag-lead">当前没有可用的模型配置。Agent 学习流程需要先配置 API Key（或本地模型端点，如 Ollama）。</p></div>'
      + '<div class="ag-plan-body"><div class="ag-card soft"><div class="ag-kicker">清晰的离线入口</div>'
      + '<h2>配置模型后即可开始 Agent 学习</h2>'
      + '<p>旧版双栏教学画面与旧大纲编辑器已从在线/默认流程移除；已有方向的历史记录、错因本与报告仍可在「记录」中查看、导出。密钥只保存在本机配置中，不会写入日志或导出包。</p>'
      + '<div class="ag-actions" style="margin-top:12px"><span class="ag-note">配置完成后会直接回到 Agent 学习入口 / 恢复当前学习视图。</span>'
      + '<span style="display:flex;gap:8px;flex-wrap:wrap"><button type="button" class="ag-btn primary" data-agent-act="open-providers">配置模型 / 粘贴 API Key</button>'
      + (st.has_direction ? '<button type="button" class="ag-btn" data-agent-act="open-direction">查看当前方向记录</button><button type="button" class="ag-btn" data-agent-act="open-log">旧记录 / 导出</button>' : '')
      + '</span></div></div></div></div>';
    setRootHtml(html);
  }

  function renderDirectionHome() {
    clearTimers();
    var st = currentStateView();
    if (!st.has_direction) {
      if (st.has_key && !st.offline) renderEntry(); else renderOffline();
      return;
    }
    A.view = 'direction';
    A.error = null; A.cancelledInfo = null;
    A.direction = String(st.active || '');
    var online = !!(st.has_key && !st.offline);
    var items = Array.isArray(st.items) ? st.items : [];
    var done = Number(st.done || 0);
    var total = Number(st.total || items.length || 0);
    var itemLines = items.slice(0, 12).map(function (it) {
      it = it || {};
      var s = String(it.state || ' ');
      var mk = s === 'x' ? '[x]' : (s === 's' ? '[s]' : (s === '·' || s === '*' ? '[·]' : '[ ]'));
      var cls = s === 'x' ? ' done' : '';
      return '<div class="ag-dir-item' + cls + '"><span class="mk">' + esc(mk) + '</span><span>' + esc(it.text || '') + '</span></div>';
    }).join('');
    var summary = (st.context && st.context.summary) || '该方向的历史记录已保留；在线 Agent 流程不会展示旧版双栏教学画面。';
    var html = '<div class="ag-app" data-agent-view="direction" data-agent-direction><div class="ag-shell">'
      + brandHeadHtml('旧方向 · 只读 / 迁移', modeBadgeHtml() + '<span class="ag-badge info">旧版记录已保留</span>')
      + '<h1 class="ag-title">' + esc(st.goal || st.active || '旧方向') + '</h1>'
      + '<p class="ag-lead">方向：' + esc(st.active || '') + ' · 进度 ' + done + '/' + total + ' · ' + esc(summary) + '</p></div>'
      + '<div class="ag-plan-body"><div class="ag-card"><div class="ag-kicker">只读视图</div>'
      + (itemLines ? '<div class="ag-dir-items">' + itemLines + '</div>' : '<p>该方向暂无地图项记录。</p>')
      + '<div class="ag-actions" style="margin-top:12px"><span class="ag-note">'
      + (online ? '可交给 Agent 重新调研并生成可协商学习计划；旧 md 日志、错因本与报告仍保留。' : '离线模式仅可查看旧记录；配置模型后可迁移到 Agent 流程。')
      + '</span><span style="display:flex;gap:8px;flex-wrap:wrap">'
      + (online
        ? '<button type="button" class="ag-btn primary" data-agent-act="agent-start-direction">用 Agent 重新规划</button><button type="button" class="ag-btn" data-agent-act="new-direction-entry">新建方向</button>'
        : '<button type="button" class="ag-btn primary" data-agent-act="open-providers">配置模型</button>')
      + '<button type="button" class="ag-btn" data-agent-act="open-log">查看完整记录</button></span></div></div></div></div>';
    setRootHtml(html);
  }

  async function startFromEntry() {
    if (A.busy) return;
    var input = A.root.querySelector('#agent-entry-input') || A.root.querySelector('input[data-field="ask"]');
    var raw = String((input && input.value) || A.entryText || '').replace(/\s+/g, ' ').trim();
    if (!raw) { toast('请先输入想学的领域或目标'); return; }
    A.entryText = raw;
    var name = raw.length > 24 ? raw.slice(0, 24) : raw;
    var st = currentStateView();
    var dirs = Array.isArray(st.directions) ? st.directions : [];
    var exists = dirs.some(function (d) { return d && String(d.name || '') === name; });
    A.busy = true;
    var g = (A.flowGen = (A.flowGen || 0) + 1);
    try {
      if (exists) await safeCall('switch_direction', { name: name });
      else await safeCall('create_direction', { name: name, goal: raw, map: [] });
      if (A.opts.refreshState) await A.opts.refreshState();
      A.busy = false;
      if (g !== A.flowGen) return;
      A.entryText = '';
      if (exists) {
        var view = await safeCall('agent_state', {});
        if (view && view.exists && view.kind !== 'none') { showView(view); return; }
      }
      await startFlow();
    } catch (e) {
      A.busy = false;
      if (g === A.flowGen) renderError('开始规划失败：' + errText(e), startFromEntry, { title: '开始规划失败' });
    }
  }

  function restoreFromState(force) {
    var st = currentStateView();
    if (!st || Object.keys(st).length === 0) { renderEntry(); return; }
    if (st.needs_onboarding) return;
    var offline = !st.has_key || st.offline;
    if (!force && A.active) {
      var keepViews = ['progress', 'plan', 'step', 'error', 'done', 'cancelled', 'needs_audit'];
      if (offline && A.view === 'offline') return;
      if (!offline && keepViews.indexOf(A.view) >= 0 && (!st.active || A.direction === String(st.active))) return;
      if (!offline && A.view === 'direction' && st.has_direction && A.direction === String(st.active)) return;
    }
    if (offline) { renderOffline(); return; }
    if (st.has_direction) {
      tryResume(function () { renderDirectionHome(); });
      return;
    }
    renderEntry();
  }

  // ---------------------------------------------------------------- progress UI
  var STEPS = [
    { key: 'research', name: '调研领域', desc: '联网检索可靠来源；不可用时基于模型知识' },
    { key: 'plan', name: '生成计划', desc: '阶段 / 单元 / 验收标准' },
    { key: 'generate', name: '生成教案', desc: 'Generator 写单页互动页面' },
    { key: 'review', name: '专家审校', desc: 'Expert Reviewer 独立重算' },
    { key: 'ready', name: '呈现学习', desc: '通过审校后才展示' }
  ];
  function stageFromMessage(msg) {
    var s = String(msg || '');
    if (/调研完成|整理.*计划|基于模型知识生成|生成学习计划/.test(s)) return 'plan';
    if (/调研|检索|抓取|来源|模型知识|联网/.test(s)) return 'research';
    if (/计划/.test(s)) return 'plan';
    if (/批改|评分/.test(s)) return 'review';
    if (/复盘/.test(s)) return 'review';
    if (/审校/.test(s)) return 'review';
    if (/理解你的反馈|按你的反馈|调整本页|修订/.test(s)) return 'generate';
    if (/修复|版式|重新渲染/.test(s)) return 'generate';
    if (/生成第|生成教案|准备下一步/.test(s)) return 'generate';
    if (/超时|重试/.test(s)) return 'timeout';
    return 'generate';
  }
  function startProgress(opts) {
    clearTimers();
    A.view = 'progress';
    A.error = null;
    A.cancelledInfo = null;
    A.progress = {
      stage: opts.stage || 'research',
      title: opts.title || '正在准备…',
      message: opts.message || '',
      retry: !!opts.retry,
      stepLabel: opts.stepLabel || '第 1 步',
      history: [],
      cancelable: true
    };
    addProgressHistory(A.progress.message || A.progress.title);
    renderProgress();
  }
  function addProgressHistory(msg) {
    if (!A.progress || !msg) return;
    var last = A.progress.history[A.progress.history.length - 1];
    if (last && last.message === msg) { last.at = nowMs(); return; }
    A.progress.history.push({ message: msg, at: nowMs() });
    if (A.progress.history.length > 8) A.progress.history = A.progress.history.slice(-8);
  }
  function updateProgress(msg, stageKey, opts) {
    if (!A.progress) return;
    opts = opts || {};
    A.progress.message = msg || A.progress.message;
    if (stageKey) A.progress.stage = stageKey;
    if (opts.title) A.progress.title = opts.title;
    if (typeof opts.retry === 'boolean') A.progress.retry = opts.retry;
    if (opts.stage) A.progress.stage = opts.stage;
    if (opts.stepLabel) A.progress.stepLabel = opts.stepLabel;
    addProgressHistory(msg);
    if (A.view === 'progress') renderProgress();
  }
  function progressStepState(step, current) {
    var order = STEPS.map(function (x) { return x.key; });
    var ci = order.indexOf(current === 'revise' || current === 'repair' || current === 'timeout' ? 'generate' : current);
    var si = order.indexOf(step.key);
    if (current === 'ready') return 'done';
    if (ci < 0) ci = 0;
    if (step.key === 'ready') return 'pending';
    if (si < ci) return 'done';
    if (si === ci) return (current === 'revise' || current === 'repair' || current === 'timeout') ? 'retry' : 'active';
    return 'pending';
  }
  function progressTitleOf(p, cur) {
    return cur === 'timeout' ? '请求超时，正在自动重试…' : (p.retry ? '专家提出修改意见，正在自动修订…' : (p.title || '正在准备…'));
  }
  function progressTimelineHtml(cur) {
    return STEPS.map(function (st) {
      var cls = progressStepState(st, cur);
      return '<div class="ag-tstep ' + cls + '"><div class="ag-tname"><span class="ag-tdot"></span>' + esc(st.name) + '</div><div class="ag-tdesc">' + esc(st.desc) + '</div></div>';
    }).join('');
  }
  function progressHistoryHtml(p) {
    return (p.history || []).slice(-5).map(function (h) {
      return '<div class="ag-hrow"><b>' + esc(h.message || '') + '</b><span>' + esc(fmtTime(h.at) || '') + '</span></div>';
    }).join('');
  }
  function progressBubbleHtml(cur, p) {
    if (!(cur === 'revise' || cur === 'repair' || cur === 'timeout')) return '';
    return '<div class="ag-bubble"><div class="ag-who">' + esc(cur === 'timeout' ? '超时重试' : (cur === 'repair' ? '版式自动修复' : '专家审校未通过 · 自动修订')) + '</div>' + esc(p.message || '不会展示未通过页面；修订后会重新审校。') + '</div>';
  }
  function renderProgress() {
    var p = A.progress || {};
    var cur = p.stage || 'research';
    var title = progressTitleOf(p, cur);
    // Calm, low-flicker progress: update in place instead of replacing the whole DOM on every
    // phase event; no shimmering skeleton blocks.
    var rootApp = A.root && A.root.querySelector('[data-agent-view="progress"]');
    if (rootApp && A.view === 'progress') {
      var q = function (s) { return rootApp.querySelector(s); };
      var te = q('[data-agent-progress-title]'); if (te) te.textContent = title;
      var me = q('[data-agent-progress-msg]'); if (me) me.textContent = p.message || '';
      var ph = q('[data-agent-phase]');
      if (ph) {
        ph.setAttribute('data-agent-phase', cur);
        ph.className = 'ag-badge ' + (p.retry ? 'warn' : 'accent');
        ph.textContent = p.retry ? '自动修订中' : '多智能体协作中';
      }
      var sl = q('[data-agent-step-label]'); if (sl) sl.textContent = p.stepLabel || '第 1 步';
      var pt = q('[data-agent-progress-card-title]'); if (pt) pt.textContent = p.title || '正在准备…';
      var pn = q('[data-agent-progress-card-note]'); if (pn) pn.textContent = p.message || '';
      var tl = q('[data-agent-timeline]'); if (tl) tl.innerHTML = progressTimelineHtml(cur);
      var cu = q('[data-agent-progress-current]'); if (cu) cu.textContent = '当前：' + (p.message || title);
      var bub = q('[data-agent-progress-bubble]'); if (bub) bub.innerHTML = progressBubbleHtml(cur, p);
      var hi = q('[data-agent-history]'); if (hi) hi.innerHTML = progressHistoryHtml(p);
      return;
    }
    var html = '<div class="ag-app" data-agent-view="progress" data-agent-progress-page><div class="ag-shell">'
      + brandHeadHtml('Conductor · Four-Agent', '<span class="ag-badge accent" data-agent-step-label>' + esc(p.stepLabel || '第 1 步') + '</span><span class="ag-badge ' + (p.retry ? 'warn' : 'accent') + '" data-agent-phase="' + esc(cur) + '">' + esc(p.retry ? '自动修订中' : '多智能体协作中') + '</span>')
      + '<h1 class="ag-title" data-agent-progress-title>' + esc(title) + '</h1>'
      + '<p class="ag-lead" data-agent-progress-msg>' + esc(p.message || '') + '</p></div>'
      + '<div class="ag-plan-body">'
      + '<div class="ag-progress-card">'
      + '<div class="ag-progress-head"><span class="ag-spinner"></span><span class="ag-progress-title" data-agent-progress-card-title>' + esc(p.title || '正在准备…') + '</span><span class="ag-note" data-agent-progress-card-note>' + esc(p.message || '') + '</span></div>'
      + '<div class="ag-timeline" data-agent-timeline>' + progressTimelineHtml(cur) + '</div>'
      + '<div class="ag-progress-current" data-agent-progress-current>当前：' + esc(p.message || title) + '</div>'
      + '<div data-agent-progress-bubble>' + progressBubbleHtml(cur, p) + '</div>'
      + '<div class="ag-history" data-agent-history>' + progressHistoryHtml(p) + '</div>'
      + '<div class="ag-actions"><span class="ag-note">Conductor · Generator · Expert Reviewer · Grader（独立上下文）· 超时/限流会自动重试或安全降级</span>'
      + '<button type="button" class="ag-btn danger" data-agent-act="cancel">取消</button></div>'
      + '</div></div></div></div>';
    setRootHtml(html);
  }

  // ---------------------------------------------------------------- plan negotiation UI
  function unitDiffMap(diff) {
    var map = {};
    if (!diff) return map;
    (diff.kept_unit_ids || []).forEach(function (id) { map[id] = 'kept'; });
    (diff.modified_units || []).forEach(function (x) { if (x && x.id) map[x.id] = 'mod'; });
    (diff.added_units || []).forEach(function (x) { if (x && x.id) map[x.id] = 'add'; });
    return map;
  }
  function renderPlanDiff(diff, plan) {
    if (!diff) return '';
    var names = {};
    (plan.stages || []).forEach(function (st) { (st.units || []).forEach(function (u) { names[u.id] = u.title; }); });
    var chips = [];
    (diff.kept_unit_ids || []).forEach(function (id) { chips.push('<span class="ag-chip kept">保留 ' + esc(id + ' · ' + (names[id] || '')) + '</span>'); });
    (diff.modified_units || []).forEach(function (x) { chips.push('<span class="ag-chip mod">修改 ' + esc(x.id + ' · ' + (names[x.id] || '') + (x.reason ? '（' + x.reason + '）' : '')) + '</span>'); });
    (diff.removed_unit_ids || []).forEach(function (id) { chips.push('<span class="ag-chip removed">删除 ' + esc(id) + '</span>'); });
    (diff.added_units || []).forEach(function (x) { chips.push('<span class="ag-chip added">新增 ' + esc(x.id + ' · ' + (x.title || names[x.id] || '')) + '</span>'); });
    if (diff.reordered) chips.push('<span class="ag-chip mod">调整顺序</span>');
    return '<div class="ag-card soft" data-agent-diff><div class="ag-kicker">Plan diff · 增量修订</div><div style="font-size:13px;color:#E2E9EF">' + esc(diff.summary || '') + '</div><div class="ag-chips">' + chips.join('') + '</div></div>';
  }
  function renderPlan(view) {
    clearTimers();
    A.view = 'plan';
    A.stateView = view;
    A.planView = view.payload || {};
    A.error = null;
    var pl = A.planView;
    var plan = pl.plan || {};
    var dm = unitDiffMap(pl.diff);
    var units = [];
    (plan.stages || []).forEach(function (st) { (st.units || []).forEach(function (u) { units.push({ st: st, u: u }); }); });
    var stageHtml = (plan.stages || []).map(function (st) {
      return '<section class="ag-card"><div class="ag-kicker">' + esc(st.id || '') + ' · 阶段目标</div><h2>' + esc(st.title || '') + '</h2><p>' + esc(st.goal || '') + '</p>'
        + '<div class="ag-units">' + (st.units || []).map(function (u) {
          var cls = dm[u.id] || '';
          return '<article class="ag-unit ' + cls + '" data-unit-id="' + esc(u.id) + '" data-agent-diff-state="' + esc(cls) + '">'
            + '<div class="ag-uhead"><span class="ag-uid">' + esc(u.id) + '</span><span class="ag-utitle">' + esc(u.title || '') + '</span></div>'
            + '<div class="ag-what">' + esc(u.what || '') + '</div>'
            + '<div class="ag-tagline">' + esc(u.teaching_approach || '') + '</div>'
            + '<div class="ag-meta"><span>约 ' + esc(u.estimated_minutes || 8) + ' 分钟</span><span>前置：' + esc((u.prerequisites || []).join('、') || '无') + '</span></div>'
            + '<ul>' + (u.acceptance_criteria || []).slice(0, 3).map(function (x) { return '<li>' + esc(x) + '</li>'; }).join('') + '</ul>'
            + '</article>';
        }).join('') + '</div></section>';
    }).join('');
    var versionChips = (pl.versions || []).map(function (v) {
      var on = v.version === pl.viewing_version;
      return '<button type="button" class="ag-vbtn' + (on ? ' on' : '') + '" data-agent-act="plan-version" data-version="' + esc(v.version) + '">v' + esc(v.version) + (v.confirmed ? ' · 已确认' : '') + '</button>';
    }).join('');
    var pr = plan.research || {};
    var netUsed = !!pr.network_used;
    var allSources = (pl.sources && pl.sources.length) ? pl.sources : ((plan.sources && plan.sources.length) ? plan.sources : (pr.sources_used || []));
    var researchStatus = netUsed
      ? ('已参考联网来源生成计划' + (allSources.length ? '（' + allSources.length + ' 个来源）' : ''))
      : '已基于模型知识生成计划（未联网检索）';
    var researchLabel = netUsed ? '真实抓取来源' : '模型参考（未联网核验）';
    var sources = allSources.map(function (s) {
      return '<div class="ag-source"><b>' + esc(s.title || '') + '</b>' + (s.url ? ' · ' + esc(s.url) : '') + (s.used_for ? '<br>' + esc(calmResearchText(s.used_for)) : '') + '</div>';
    }).join('');
    if (!sources) sources = '<div class="ag-note" data-agent-no-sources>未联网检索：无抓取来源（以模型知识整理）。</div>';
    var research = calmResearchText(pl.research_md || pr.summary || '');
    if (!research) research = researchStatus;
    var researchSummary = calmResearchText(pr.summary || '');
    var reply = pl.reply || pl.negotiation_md || '';
    var viewing = pl.viewing_version || pl.version || 1;
    var confirmed = !!pl.confirmed_version && Number(pl.confirmed_version) === Number(viewing);
    var html = '<div class="ag-app"><div class="ag-shell"><div class="ag-head"><div class="ag-brandrow">'
      + '<div class="ag-brand"><svg viewBox="0 0 24 24" width="18" height="18"><circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" stroke-width="1.4"/><circle cx="12" cy="12" r="3.2" fill="currentColor"/><path d="M12 3v4M12 17v4M3 12h4M17 12h4" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/></svg><span>Sparky Learn Anything</span><span class="ag-sub">Conductor · Plan Negotiation</span></div>'
      + '<div class="ag-badges"><span class="ag-badge accent">' + esc(plan.domain_label || plan.domain || '学习计划') + '</span><span class="ag-badge">v' + esc(viewing) + ' · ' + units.length + ' 单元</span>'
      + '<span class="ag-badge ' + (confirmed ? 'pass' : 'warn') + '" data-agent-plan-status>' + (confirmed ? '已确认 · 开始学习' : '等待确认') + '</span>'
      + '<span class="ag-badge ' + (pl.degraded ? 'warn' : 'accent') + '">' + (pl.degraded ? '安全降级计划' : 'Conductor 计划') + '</span>'
      + '<span class="ag-badge info" data-agent-research-status data-network-used="' + (netUsed ? 'true' : 'false') + '">' + esc(researchStatus) + '</span>'
      + hideBoardBtn() + '</div></div>'
      + '<h1 class="ag-title">' + esc(plan.goal || pl.goal || '学习计划') + '</h1>'
      + '<p class="ag-lead" data-agent-research-lead>学习者画像：' + esc(plan.learner_profile || '') + ' · 调研：' + esc(researchStatus) + (researchSummary ? ' · ' + esc(cut(researchSummary, 96)) : '') + '</p></div>'
      + '<div class="ag-plan-body">'
      + '<div class="ag-version-row"><span class="ag-note">计划版本（可回看）：</span>' + versionChips + '</div>'
      + (pl.feedback ? '<div class="ag-bubble" data-agent-plan-feedback-echo><div class="ag-who">你的反馈</div>' + esc(pl.feedback) + '</div>' : '')
      + renderPlanDiff(pl.diff, plan)
      + '<div class="ag-card soft" data-agent-plan-feedback><div class="ag-kicker">计划协商 · 自然语言反馈（就近操作，不必滚到底）</div><div class="ag-chips">'
      + ['太基础', '太深入', '跳过', '重点学X', '换顺序'].map(function (t) { return '<button type="button" class="ag-btn link" data-agent-act="plan-chip" data-text="' + esc(t) + '">' + esc(t) + '</button>'; }).join('')
      + '</div><div class="ag-plan-fb"><div style="display:flex;gap:8px;flex-wrap:wrap"><input id="agent-plan-feedback-input" data-agent-field="plan-feedback" placeholder="用自然语言说：例如「太基础，跳过入门，直接练核心」" value="' + esc(A.planFeedbackText || '') + '"><button type="button" class="ag-btn" data-agent-act="send-plan-feedback">发送反馈</button></div>'
      + '<div class="ag-note" style="margin-top:6px">Conductor 返回增量 diff（保留/修改/删除/新增高亮）；可继续反馈或确认当前查看版本。</div></div>'
      + '<div class="ag-actions" style="margin-top:8px"><span class="ag-note">' + (confirmed ? '已确认该版本；可继续反馈或开始学习。' : '确认后将把单元映射到现有地图/进度，并开始第 1 步。') + '</span>'
      + '<span style="display:flex;gap:8px;flex-wrap:wrap"><button type="button" class="ag-btn" data-agent-act="open-log">看记录/报告</button><button type="button" class="ag-btn primary" data-agent-act="confirm-plan" data-version="' + esc(viewing) + '">' + (confirmed ? '已确认 · 开始学习' : '确认计划，开始学习') + '</button></span></div></div>'
      + '<div class="ag-grid2"><div class="ag-card soft"><div class="ag-kicker">Research · 调研摘要与来源 · ' + esc(researchLabel) + '</div><h2 data-agent-research-title>' + esc(cut(research || '—', 64)) + '</h2><div style="max-height:150px;overflow:auto;font-size:13px;color:#8A98A6;line-height:1.6" data-agent-research-body>' + esc(research) + '</div><div class="ag-sources" data-agent-research-sources>' + sources + '</div></div>'
      + '<div class="ag-card soft"><div class="ag-kicker">' + (pl.diff ? 'Conductor · 增量修订回复' : 'Conductor · 计划说明') + '</div><h2>' + (pl.diff ? '保留什么、改什么、为什么' : '从目标到可执行单元') + '</h2><div style="white-space:pre-wrap;font-size:13px;line-height:1.65;max-height:150px;overflow:auto" data-agent-plan-reply>' + esc(reply || '每个单元都能变成一个自包含互动页面；已写入前置、验收标准与练习形式。') + '</div>'
      + '<div class="ag-chips" style="margin-top:9px"><span class="ag-chip kept">保留 ' + (pl.diff ? (pl.diff.kept_unit_ids || []).length : '—') + '</span><span class="ag-chip mod">修改 ' + (pl.diff ? (pl.diff.modified_units || []).length : '—') + '</span><span class="ag-chip removed">删除 ' + (pl.diff ? (pl.diff.removed_unit_ids || []).length : '—') + '</span><span class="ag-chip added">新增 ' + (pl.diff ? (pl.diff.added_units || []).length : '—') + '</span></div></div></div>'
      + stageHtml
      + '</div></div></div></div>';
    setRootHtml(html);
  }

  // ---------------------------------------------------------------- step UI / iframe host
  function buildSrcdoc(html) {
    var tokens = String(window.AGENT_TOKENS_CSS || '').replace(/<\/style/gi, '<\\/style');
    var bridge = String(window.AGENT_BRIDGE_JS || '').replace(/<\/script/gi, '<\\/script');
    var probe = String(window.AGENT_PROBE_JS || '').replace(/<\/script/gi, '<\\/script');
    var csp = String(window.AGENT_CSP || "default-src 'none'");
    // Tauri/WebView2 injects its IPC globals into every frame; a sandboxed learning
    // page must never reach Tauri, so neutralize them before any page script runs.
    var guard = "(function(){try{['__TAURI__','__TAURI_INTERNALS__','__TAURI_METADATA__','__TAURI_IIFE__','ipc'].forEach(function(k){try{Object.defineProperty(window,k,{value:undefined,writable:false,configurable:false});}catch(e){try{window[k]=undefined;}catch(e2){}}});}catch(e){}})();";
    var inject = [
      '<meta http-equiv="Content-Security-Policy" content="' + escAttr(csp) + '">',
      '<script id="sparky-sandbox-guard">' + guard + '<\/script>',
      '<style id="sparky-tokens">' + tokens + '</style>',
      '<script id="sparky-bridge">' + bridge + '<\/script>',
      '<script id="sparky-probe">' + probe + '<\/script>'
    ].join('\n');
    var out = String(html || '');
    if (/<head[^>]*>/i.test(out)) return out.replace(/<head[^>]*>/i, function (m) { return m + '\n' + inject; });
    if (/<html[^>]*>/i.test(out)) return out.replace(/<html[^>]*>/i, function (m) { return m + '\n<head>' + inject + '</head>'; });
    return '<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">' + inject + '</head><body>' + out + '</body></html>';
  }
  function frameDims() {
    // Mirror the displayed .ag-shell frame size (app/shell/stage paddings) for the audit render.
    var vw = window.innerWidth || 1280, vh = window.innerHeight || 800;
    var shell = Math.min(1120, vw - 36 - (vw <= 1000 ? 48 : 56));
    var w = Math.max(680, Math.min(1088, shell - 30));
    var h = Math.max(360, Math.min(560, vh - 250));
    return { w: Math.round(w), h: Math.round(h) };
  }
  function evalRenderChecks(probe, ready, loadError) {
    var hard = [], warnings = [];
    if (loadError) hard.push('page_load_failed: ' + cut(loadError, 140));
    if (!ready) hard.push('page_ready_missing: 页面未在 6 秒内发送 ready');
    var p = probe && typeof probe === 'object' && Object.keys(probe).length ? probe : null;
    if (!p) { hard.push('probe_missing: 未收到渲染探针'); }
    else {
      if (p.ready === false) hard.push('probe_not_ready');
      var overflow = p.doc && Number(p.doc.overflowX || 0);
      if (overflow > 2) hard.push('horizontal_overflow:' + overflow + 'px');
      var tlen = p.text && Number(p.text.length || 0);
      if (tlen < 8) hard.push('empty_page');
      if (p.text && p.text.minFont !== null && p.text.minFont !== undefined && Number(p.text.minFont) < 12) hard.push('tiny_font:' + p.text.minFont + 'px');
      if (p.edges && Number(p.edges.edgeHuggingCount || 0) > 0) hard.push('edge_hugging:' + p.edges.edgeHuggingCount);
      if (p.external && p.external.length) hard.push('external_resource_reference');
      if (p.styling && Number(p.styling.tokenUses || 0) === 0) hard.push('no_design_tokens_used');
      if (p.text && Number(p.text.tinyFontCount || 0) > 0) warnings.push('small_font_count:' + p.text.tinyFontCount);
      if (p.contrast && Number(p.contrast.lowCount || 0) > 0) warnings.push('low_contrast_count:' + p.contrast.lowCount);
      if (p.interactive && Number(p.interactive.smallTargetCount || 0) > 0) warnings.push('small_tap_targets:' + p.interactive.smallTargetCount);
      if (p.styling && Number(p.styling.tokenUses || 0) > 0 && Number(p.styling.tokenUses || 0) < 3) warnings.push('few_design_token_uses:' + p.styling.tokenUses);
      if (p.styling && Number(p.styling.blackFilledLargeShapes || 0) > 0) warnings.push('large_black_shapes:' + p.styling.blackFilledLargeShapes);
      if (p.js_errors && p.js_errors.length) warnings.push('js_page_errors:' + p.js_errors.length);
    }
    var fs = (p && (p.first_screen || (p.audit && p.audit.first_screen))) || null;
    if (fs && fs.ok === false) hard.push('main_exercise_below_fold: ' + (fs.reason || '主练习/提交控件未在首屏可见'));
    else if (!fs) hard.push('first_screen_missing: 未返回首屏检查');
    if (fs && fs.warnings && fs.warnings.length) warnings = warnings.concat(fs.warnings.map(function (w) { return 'first_screen:' + w; }));
    return { ok: hard.length === 0, hard: hard, warnings: warnings, first_screen: fs };
  }

  function renderStep(step, opts) {
    clearTimers();
    opts = opts || {};
    A.view = 'step';
    A.stateView = { kind: 'step', payload: step };
    A.step = step;
    A.pending = step;
    A.probe = null;
    A.frameReady = false;
    A.attempts = Array.isArray(step.attempts) ? step.attempts.slice() : [];
    A.hints = Array.isArray(step.hints) ? step.hints.slice() : [];
    A.hintsRevealed = Number(step.hints_revealed || 0);
    A.hintsUsed = Number(step.hints_used || 0);
    A.hintsOpen = false;
    A.lastFeedback = step.last_feedback || null;
    A.currentStepOpts = { resume: !!opts.resume };
    A.hostFallback = null;
    A.review = step.last_review ? { text: step.last_review, source: 'model', offline: false } : null;
    A.reviewOpen = !!step.last_review;
    A.inlineProgress = null;
    A.busy = false;
    var manifest = step.manifest || {};
    var sizeMode = ['compact', 'standard', 'fullscreen'].indexOf(manifest.size_mode) >= 0 ? manifest.size_mode : 'standard';
    var domainLabel = manifest.domain || step.direction || 'agent';
    var stepId = step.step_id || manifest.step_id || '';
    var unitId = step.unit_id || manifest.unit_id || '';
    var progress = step.progress || {};
    var attemptsN = A.attempts.length;
    var lastVerdict = A.lastFeedback && A.lastFeedback.verdict;
    var statusText = step.degraded ? '安全降级页面（已通过基础可用性检查）' : '页面已就绪';
    var html = '<div class="ag-app"><div class="ag-shell size-' + esc(sizeMode) + '" data-size="' + esc(sizeMode) + '">'
      + '<div class="ag-head"><div class="ag-brandrow">'
      + '<div class="ag-brand"><svg viewBox="0 0 24 24" width="18" height="18"><circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" stroke-width="1.4"/><circle cx="12" cy="12" r="3.2" fill="currentColor"/><path d="M12 3v4M12 17v4M3 12h4M17 12h4" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/></svg><span>Sparky Learn Anything</span><span class="ag-sub">Four-Agent · Live Step</span></div>'
      + '<div class="ag-badges"><span class="ag-badge accent" data-agent-domain>' + esc(domainLabel) + '</span><span class="ag-badge" data-agent-step-id>' + esc(unitId + ' · ' + stepId) + '</span><span class="ag-badge">' + esc(sizeMode) + '</span>'
      + (step.degraded ? '<span class="ag-badge warn" data-agent-degraded>安全降级</span>' : '<span class="ag-badge pass" data-agent-reviewed>Reviewer 通过</span>')
      + '<span class="ag-badge" data-agent-progress-badge>' + esc((progress.done || 0) + '/' + (progress.total || 0)) + '</span>' + hideBoardBtn() + '</div></div>'
      + '<h1 class="ag-title" data-agent-step-title>' + esc(step.title || manifest.title || '学习步骤') + '</h1>'
      + '<p class="ag-lead" data-agent-step-task>' + esc(step.task || manifest.task || '') + '</p></div>'
      + '<div class="ag-stage"><div class="ag-frame-wrap" id="ag-frame-wrap">'
      + '<iframe id="agent-frame" title="学习互动页面" sandbox="allow-scripts" referrerpolicy="no-referrer"></iframe>'
      + '<div class="ag-overlay" id="ag-page-loading"><span class="ag-spinner"></span><span>正在载入学习页面…</span></div>'
      + '<div class="ag-overlay" id="ag-inline-progress" hidden></div>'
      + '<aside class="ag-hint-panel" id="ag-hint-panel" hidden></aside>'
      + '<div class="ag-fb-fallback" id="ag-fb-fallback" hidden></div>'
      + '<div class="ag-host-fallback" id="ag-host-fallback" hidden></div>'
      + '</div>'
      + '<div class="ag-toolbar"><div class="ag-status"><span class="ag-dot" id="ag-status-dot"></span><span id="ag-status-text">' + esc(statusText) + '</span><span class="ag-dot" style="opacity:.3"></span><span id="ag-attempt-text" data-agent-attempts>' + attemptsN + ' 次提交 · 最近：' + (lastVerdict === 'pass' ? '通过' : (lastVerdict ? (lastVerdict === 'partial' ? '部分正确' : '待改进') : '未提交')) + '</span></div>'
      + '<div class="ag-acts">'
      + '<button type="button" class="ag-btn" id="ag-hint-btn" data-agent-act="hint">提示 · 剩余 ' + Math.max(0, A.hints.length - A.hintsUsed) + '/' + A.hints.length + '</button>'
      + '<button type="button" class="ag-btn" data-agent-act="theme">主题</button>'
      + '<button type="button" class="ag-btn" data-agent-act="reset">重置</button>'
      + '<button type="button" class="ag-btn" id="ag-review-btn" data-agent-act="review"' + (attemptsN > 0 ? '' : ' hidden') + '>复盘</button>'
      + '<button type="button" class="ag-btn primary" id="ag-next-btn" data-agent-act="next"' + ((A.lastFeedback && (A.lastFeedback.verdict === 'pass' || A.lastFeedback.correct)) ? '' : ' disabled') + '>下一步 →</button>'
      + '<button type="button" class="ag-btn link" data-agent-act="open-log">记录</button>'
      + '</div></div>'
      + '<div class="ag-review-panel" id="ag-review-panel"' + (A.reviewOpen && A.review ? '' : ' hidden') + '>' + (A.review ? esc(A.review.text || '') : '') + '</div>'
      + (step.degraded ? '<div class="ag-note" style="margin-top:6px">安全降级说明：' + esc(cut(step.fallback_reason || '', 160)) + '</div>' : '')
      + '</div></div></div>';
    setRootHtml(html);
    mountStepIframe(step, opts);
  }

  function stepFrameEl() {
    return A.root ? A.root.querySelector('#agent-frame') : null;
  }
  function mountStepIframe(step, opts) {
    opts = opts || {};
    var frame = stepFrameEl();
    if (!frame) return;
    A.frame = frame;
    A.frameReady = false;
    var loading = A.root.querySelector('#ag-page-loading');
    if (loading) loading.hidden = false;
    setStatus('loading', '正在加载页面…');
    A.readyTimer = setTimeout(function () {
      if (A.frame === frame && !A.frameReady) {
        showHostFallback(step, 'page_ready_timeout: 页面在 6 秒内没有发送 ready 消息');
      }
    }, 6000);
    frame.srcdoc = buildSrcdoc(step.page_html || '');
    // Note: sandbox="allow-scripts" only, no allow-same-origin; CSP injected in srcdoc.
  }
  function setStatus(kind, text) {
    var dot = A.root && A.root.querySelector('#ag-status-dot');
    var txt = A.root && A.root.querySelector('#ag-status-text');
    if (dot) dot.className = 'ag-dot' + (kind === 'ready' ? ' ready' : (kind === 'warn' ? ' warn' : ''));
    if (txt) txt.textContent = text || '';
  }
  function updateAttemptsUi() {
    var el = A.root && A.root.querySelector('#ag-attempt-text');
    if (el) {
      var last = A.attempts[A.attempts.length - 1];
      var lv = last && (last.verdict || (last.correct ? 'pass' : 'retry'));
      el.textContent = A.attempts.length + ' 次提交 · 最近：' + (lv === 'pass' ? '通过' : (lv === 'partial' ? '部分正确' : (lv ? '待改进' : '未提交')));
    }
    var rb = A.root && A.root.querySelector('#ag-review-btn');
    if (rb) rb.hidden = A.attempts.length === 0;
    var nb = A.root && A.root.querySelector('#ag-next-btn');
    if (nb) {
      var can = !!(A.lastFeedback && (A.lastFeedback.verdict === 'pass' || A.lastFeedback.correct));
      nb.disabled = !can || A.busy || A.grading;
    }
  }
  function updateHintButton() {
    var btn = A.root && A.root.querySelector('#ag-hint-btn');
    if (!btn) return;
    var rem = Math.max(0, A.hints.length - A.hintsUsed);
    btn.textContent = '提示 · 剩余 ' + rem + '/' + A.hints.length;
    btn.disabled = A.hints.length === 0 || rem <= 0;
  }
  function renderHintsPanel() {
    var panel = A.root && A.root.querySelector('#ag-hint-panel');
    if (!panel) return;
    if (!A.hintsOpen) { panel.hidden = true; return; }
    panel.hidden = false;
    var items = A.hints.slice(0, A.hintsRevealed).map(function (h) { return '<li>' + esc(h) + '</li>'; }).join('');
    panel.innerHTML = '<div class="ag-hint-head"><span>提示 · 本步教案提示</span><span><button type="button" class="ag-btn link" data-agent-act="hint-close">×</button></span></div>'
      + '<ol class="ag-hint-list" data-agent-hint-list>' + (items || '<li>点击“下一条”逐级显示提示。</li>') + '</ol>'
      + '<div class="ag-hint-foot"><span data-agent-hint-progress>已显示 ' + A.hintsRevealed + ' / ' + A.hints.length + '</span>'
      + '<button type="button" class="ag-btn" data-agent-act="hint-next"' + (A.hints.length === 0 || A.hintsRevealed >= A.hints.length ? ' disabled' : '') + '>' + (A.hintsRevealed >= A.hints.length ? '已全部显示' : '下一条') + '</button></div>';
  }
  function sendHost(type, payload) {
    if (!A.frame || !A.frame.contentWindow) return;
    try { A.frame.contentWindow.postMessage({ source: 'sparky-host', type: type, payload: payload || {} }, '*'); } catch (e) {}
  }
  function showFallbackFeedback(attempt) {
    var box = A.root && A.root.querySelector('#ag-fb-fallback');
    if (!box) return;
    box.hidden = false;
    box.setAttribute('data-verdict', attempt.verdict || 'retry');
    var title = attempt.verdict === 'pass' ? '教练反馈 · 通过' : (attempt.verdict === 'partial' ? '教练反馈 · 部分正确' : '教练反馈 · 再试一次');
    var zh = attempt.error_attribution_zh || (attempt.verdict === 'pass' || attempt.correct ? '无（回答正确）' : '待改进');
    box.innerHTML = '<div class="ag-fb-title">' + esc(title) + '</div>'
      + '<div>' + esc(attempt.feedback || (attempt.correct ? '回答正确。' : '回答还不正确，请修改后再提交。')) + '</div>'
      + '<div class="ag-fb-meta">归因：' + esc(zh) + (attempt.next_step ? ' · 下一步：' + esc(attempt.next_step) : '') + '</div>';
  }
  function hideFallbackFeedback() {
    var box = A.root && A.root.querySelector('#ag-fb-fallback');
    if (box) box.hidden = true;
    if (A.ackTimer) { clearTimeout(A.ackTimer); A.ackTimer = null; }
    A.pendingAttempt = null;
  }
  function showHostFallback(step, reason) {
    clearTimers();
    A.view = 'step';
    A.hostFallback = reason;
    if (A.frame) { try { A.frame.srcdoc = '<!doctype html><html><body></body></html>'; } catch (e) {} }
    var loading = A.root.querySelector('#ag-page-loading'); if (loading) loading.hidden = true;
    var panel = A.root.querySelector('#ag-hint-panel'); if (panel) panel.hidden = true;
    var box = A.root.querySelector('#ag-host-fallback');
    if (!box) return;
    box.hidden = false;
    var hints = (step.hints || A.hints || []);
    var manifest = step.manifest || {};
    box.innerHTML = '<div class="ag-badge warn">SAFE FALLBACK · 可读教学卡 + 基础练习</div>'
      + '<h2>' + esc(step.title || manifest.title || '学习步骤') + '</h2>'
      + '<div class="ag-fb-card"><b>题目：</b>' + esc(step.task || manifest.task || '请阅读题目并作答。') + '<br><span class="ag-note">目标：' + esc(step.goal || '') + '</span></div>'
      + (hints.length ? '<div class="ag-fb-card"><b>提示</b><ul>' + hints.map(function (h) { return '<li>' + esc(h) + '</li>'; }).join('') + '</ul></div>' : '')
      + '<div class="ag-fb-card"><textarea id="agent-fallback-answer" placeholder="写下你的理解或答案（可修改后重复提交）"></textarea>'
      + '<div style="display:flex;gap:8px;margin-top:8px;flex-wrap:wrap"><button type="button" class="ag-btn primary" data-agent-act="fallback-submit">提交</button>'
      + '<button type="button" class="ag-btn" data-agent-act="fallback-reload">重试加载互动页面</button>'
      + '<button type="button" class="ag-btn" data-agent-act="home-entry">回到入口</button></div>'
      + '<div id="agent-fallback-feedback" style="margin-top:8px;font-size:13px"></div></div>'
      + '<div class="ag-fb-card ag-fb-note">互动页面加载/渲染检查未通过（' + esc(cut(reason, 180)) + '），已自动切换为可读教学卡，页面不会空白。</div>';
    setStatus('warn', '页面未通过检查，已降级为可读教学卡');
  }

  // ---------------------------------------------------------------- audit staging
  function renderCandidateInHiddenIframe(candidate) {
    return new Promise(function (resolve) {
      var dims = frameDims();
      var holder = document.createElement('div');
      holder.setAttribute('data-agent-audit', '1');
      holder.style.cssText = 'position:fixed;left:0;top:0;width:' + dims.w + 'px;height:' + dims.h + 'px;opacity:0.001;pointer-events:none;z-index:-1;overflow:hidden;';
      var iframe = document.createElement('iframe');
      iframe.setAttribute('sandbox', 'allow-scripts');
      iframe.setAttribute('referrerpolicy', 'no-referrer');
      iframe.setAttribute('title', '审校渲染容器');
      iframe.style.cssText = 'width:' + dims.w + 'px;height:' + dims.h + 'px;border:0;';
      holder.appendChild(iframe);
      document.body.appendChild(holder);
      A.auditIframe = holder;
      var done = false;
      var gotReady = false;
      var gotProbe = false;
      var probe = null;
      var readyPayload = null;
      var pageErrors = [];
      var finishTimer = null;
      function finish(loadError) {
        if (done) return;
        done = true;
        clearTimeout(timeout);
        clearTimeout(finishTimer);
        window.removeEventListener('message', onMsg);
        try { holder.remove(); } catch (e) {}
        if (A.auditIframe === holder) A.auditIframe = null;
        if (probe && pageErrors.length) {
          probe.js_errors = (probe.js_errors || []).concat(pageErrors).slice(0, 8);
        }
        resolve({ ready: gotReady, probe: probe || {}, loadError: loadError || '', dims: dims, readyPayload: readyPayload });
      }
      function onMsg(ev) {
        if (!iframe.contentWindow || ev.source !== iframe.contentWindow) return;
        var d = ev.data;
        if (!d || typeof d !== 'object' || d.source !== 'sparky-page') return;
        if (d.type === 'ready') {
          gotReady = true;
          readyPayload = d.payload || {};
          try { iframe.contentWindow.postMessage({ source: 'sparky-host', type: 'init', payload: { theme: 'dark', contract: 'agent-page-1' } }, '*'); iframe.contentWindow.postMessage({ source: 'sparky-host', type: 'probe', payload: {} }, '*'); } catch (e) {}
          // Give probe a short beat to report after ready; otherwise finish at timeout.
          clearTimeout(finishTimer);
          // WebView2 can be slow to deliver the first probe on a heavy page; re-ask.
          [80, 350, 800, 1400].forEach(function (ms) {
            setTimeout(function () {
              if (!done && gotReady) {
                try { iframe.contentWindow.postMessage({ source: 'sparky-host', type: 'probe', payload: {} }, '*'); } catch (e) {}
              }
            }, ms);
          });
          finishTimer = setTimeout(function () {
            if (!gotProbe) finish('render_probe_missing: 页面未返回渲染探针');
          }, 2600);
        } else if (d.type === 'probe') {
          probe = d.payload || {};
          gotProbe = true;
          finish('');
        } else if (d.type === 'event' && d.payload && d.payload.name === 'page_error') {
          pageErrors.push(cut((d.payload.payload && d.payload.payload.message) || 'page error', 160));
        }
      }
      window.addEventListener('message', onMsg);
      var timeout = setTimeout(function () {
        var err = gotReady ? '' : '页面在 6 秒内没有发送 ready 消息（脚本错误或未调用 window.sparky.ready()）';
        finish(err);
      }, 6000);
      iframe.srcdoc = buildSrcdoc(candidate.page_html || '');
    });
  }

  function progressForAudit(candidate, opts, roundInfo) {
    A.view = 'progress';
    var isLocal = !!opts.localRevision;
    var rev = roundInfo && Number(roundInfo.total_revisions || candidate.total_revisions || 0);
    var msg = opts.message || (isLocal ? '正在按你的反馈调整本页…' : (candidate.unit_id ? '正在生成第 ' + (A.stateView && A.stateView.payload && A.stateView.payload.step_seq ? A.stateView.payload.step_seq : 1) + ' 步教案…' : '正在准备学习步骤…'));
    var stage = opts.stage || (isLocal ? 'revise' : 'generate');
    if (roundInfo && roundInfo.reviewer_called === false && /版式/.test(roundInfo.summary || '')) { stage = 'repair'; msg = roundInfo.summary; }
    if (roundInfo && Number(roundInfo.issues_count || 0) > 0 && roundInfo.reviewer_called !== false) {
      stage = 'revise';
      msg = '专家提出 ' + Number(roundInfo.issues_count || 0) + ' 条修改意见，正在自动修订（第 ' + Math.max(1, rev) + ' 轮）…';
    }
    if (!A.progress || A.progress.stepLabel !== (opts.stepLabel || A.progress.stepLabel)) {
      startProgress({ stage: stage, title: opts.title || '正在准备学习步骤', message: msg, stepLabel: opts.stepLabel || '第 1 步', retry: stage === 'revise' || stage === 'repair' });
    } else {
      updateProgress(msg, stage, { retry: stage === 'revise' || stage === 'repair' });
    }
  }

  async function auditAndReviewLoop(candidate, opts) {
    opts = opts || {};
    var g = A.flowGen || 0;
    var tries = 0;
    var cur = candidate;
    while (tries < 8) {
      tries++;
      if (g !== A.flowGen) return null;
      if (!A.progress || A.view !== 'progress') {
        progressForAudit(cur, opts, opts.reviewInfo);
      } else {
        progressForAudit(cur, opts, opts.reviewInfo);
      }
      var stLabel = opts.stepLabel || A.progress.stepLabel;
      var localFlag = !!opts.localRevision || !!cur.local_revision;
      var stageForReview = localFlag ? 'revise' : (cur.review_round > 0 ? 'revise' : 'review');
      var msg = '专家正在审校页面内容、答案键与首屏版式…';
      if (localFlag) msg = '专家正在审校修订后的页面…';
      if (cur.review_round > 0) msg = '专家正在审校修订后的页面（第 ' + (cur.review_round + 1) + ' 轮）…';
      updateProgress(msg, stageForReview, { retry: false });
      var audited = await renderCandidateInHiddenIframe(cur);
      if (g !== A.flowGen) return null;
      var probe = audited.probe || {};
      var rc = evalRenderChecks(probe, audited.ready, audited.loadError);
      var view;
      try {
        if (!audited.ready || audited.loadError || rc.hard.length > 0) {
          // Layout/render hard issues (or load failure) -> backend Generator repair bounded.
          var reasonText = rc.hard.join('; ') || audited.loadError || '页面加载异常';
          progressForAudit(cur, Object.assign({}, opts, { stage: 'repair', message: '版式/渲染检查未通过（' + cut(reasonText, 80) + '），正在自动修订…' }), { reviewer_called: false, summary: reasonText });
          view = await safeCall('agent_repair_step', {
            issues: rc.hard.length ? rc.hard : [reasonText],
            warnings: rc.warnings || [],
            audit: probe.audit || probe,
            probe: probe
          });
        } else {
          view = await safeCall('agent_review_step', {
            audit: probe.audit || probe,
            probe: probe,
            ready: true,
            load_error: ''
          });
        }
      } catch (e) {
        if (isCancelled(e)) { renderCancelled('已取消本次生成。'); return null; }
        renderError('审校/生成失败：' + errText(e), function () { auditAndReviewLoop(cur, opts); }, opts);
        return null;
      }
      if (g !== A.flowGen) return null;
      if (!view || !view.kind) { renderError('后端返回为空', null, opts); return null; }
      if (view.kind === 'needs_audit') {
        var payload = view.payload || {};
        var nextCand = payload.candidate || {};
        var reviewInfo = payload.review || {};
        cur = nextCand;
        opts = Object.assign({}, opts, { reviewInfo: reviewInfo, stepLabel: stLabel });
        if (payload.local_revision) opts.localRevision = true;
        // Loop continues; progress shows revision round.
        if (reviewInfo && reviewInfo.summary) addProgressHistory(reviewInfo.summary);
        continue;
      }
      if (view.kind === 'step') {
        if (opts.resume) {
          // resume path: don't reset review panel unexpectedly
        }
        renderStep(view.payload, { resume: !!opts.resume });
        return view;
      }
      if (view.kind === 'done') { renderDone(view.payload); return view; }
      if (view.kind === 'plan') { renderPlan(view); return view; }
    }
    renderError('页面审校/修订轮次已达上限', function () { auditAndReviewLoop(cur, opts); }, opts);
    return null;
  }

  // ---------------------------------------------------------------- flows
  async function startFlow() {
    clearTimers();
    var g = (A.flowGen = (A.flowGen || 0) + 1);
    A.planFeedbackText = '';
    startProgress({ stage: 'research', title: '正在调研并规划学习路径', message: '正在联网检索可靠来源（不可用时基于模型知识）并生成计划…', stepLabel: '准备学习计划' });
    try {
      var view = await safeCall('agent_start', {});
      if (g !== A.flowGen) return;
      if (!view || !view.exists) { throw new Error('未生成学习计划'); }
      if (view.kind === 'plan') renderPlan(view);
      else showView(view);
    } catch (e) {
      if (g !== A.flowGen) return;
      if (isCancelled(e)) { renderCancelled('已取消本次计划生成。'); return; }
      renderError('生成学习计划失败：' + errText(e), startFlow, { title: '学习计划生成失败' });
    }
  }

  async function sendPlanFeedback() {
    if (A.busy) return;
    var input = A.root.querySelector('#agent-plan-feedback-input');
    var text = String((input && input.value) || A.planFeedbackText || '').trim();
    if (!text) { toast('请先写下你对计划的反馈'); return; }
    A.planFeedbackText = '';
    A.busy = true;
    var prev = A.planView;
    startProgress({ stage: 'plan', title: '正在与 Conductor 协商计划', message: '正在按你的反馈调整计划…', stepLabel: prev && prev.viewing_version ? ('v' + prev.viewing_version + ' → 下一版') : '计划协商' });
    try {
      var view = await safeCall('agent_plan_feedback', { feedback: text });
      A.busy = false;
      if (view && view.kind === 'plan') {
        renderPlan(view);
      } else { showView(view); }
    } catch (e) {
      A.busy = false;
      if (isCancelled(e)) { renderCancelled('已取消计划修订。'); return; }
      renderError('计划反馈修订失败：' + errText(e), function () { A.planFeedbackText = text; renderPlan(A.stateView); }, { title: '计划修订失败' });
    }
  }

  async function selectPlanVersion(ver) {
    if (A.busy) return;
    A.busy = true;
    try {
      var view = await safeCall('agent_plan_view', { version: Number(ver) });
      A.busy = false;
      if (view && view.kind === 'plan') renderPlan(view);
    } catch (e) { A.busy = false; toast(errText(e)); }
  }

  async function confirmPlan(ver) {
    if (A.busy) return;
    A.busy = true;
    try {
      var view = await safeCall('agent_plan_confirm', { version: Number(ver) });
      A.busy = false;
      if (view && view.kind === 'plan') A.stateView = view;
      await generateStepFlow();
    } catch (e) {
      A.busy = false;
      renderError('确认计划失败：' + errText(e), function () { renderPlan(A.stateView); }, { title: '确认计划失败' });
    }
  }

  async function generateStepFlow() {
    clearTimers();
    var g = (A.flowGen = (A.flowGen || 0) + 1);
    A.busy = true;
    startProgress({ stage: 'generate', title: '正在生成第 1 步教案', message: '正在生成第 1 步教案…', stepLabel: '第 1 步' });
    try {
      var view = await safeCall('agent_generate_step', {});
      if (g !== A.flowGen) return;
      A.busy = false;
      if (!view) throw new Error('后端没有返回步骤');
      if (view.kind === 'needs_audit') {
        var payload = view.payload || {};
        var cand = payload.candidate || {};
        var stepLabel = '第 ' + (payload.step_seq || 1) + ' 步';
        await auditAndReviewLoop(cand, { stepLabel: stepLabel, stage: 'generate', title: '正在生成' + stepLabel + '教案', message: '正在生成第 ' + (payload.step_seq || 1) + ' 步教案…' });
      } else if (view.kind === 'step') {
        renderStep(view.payload, {});
      } else if (view.kind === 'done') {
        renderDone(view.payload);
      } else if (view.kind === 'needs_audit') {
        await auditAndReviewLoop(view.payload.candidate, { stepLabel: '第 1 步' });
      } else {
        showView(view);
      }
    } catch (e) {
      if (g !== A.flowGen) { A.busy = false; return; }
      A.busy = false;
      if (isCancelled(e)) { renderCancelled('已取消本次生成。'); return; }
      renderError('生成学习步骤失败：' + errText(e), generateStepFlow, { title: '生成学习步骤失败' });
    }
  }

  async function nextStepFlow() {
    if (A.busy || A.grading) return;
    if (!(A.lastFeedback && (A.lastFeedback.verdict === 'pass' || A.lastFeedback.correct))) {
      toast('先正确完成本题再进入下一步'); return;
    }
    clearTimers();
    var g = (A.flowGen = (A.flowGen || 0) + 1);
    A.busy = true;
    var nextLabel = '第 ' + ((A.step && A.step.step_seq || 1) + 1) + ' 步';
    startProgress({ stage: 'generate', title: 'Conductor 正在选择下一步', message: '正在生成' + nextLabel + '教案…', stepLabel: nextLabel });
    try {
      var view = await safeCall('agent_generate_step', {});
      if (g !== A.flowGen) return;
      A.busy = false;
      if (!view) throw new Error('后端没有返回步骤');
      if (view.kind === 'needs_audit') {
        var payload = view.payload || {};
        await auditAndReviewLoop(payload.candidate || {}, { stepLabel: '第 ' + (payload.step_seq || 2) + ' 步', stage: 'generate', title: '正在生成第 ' + (payload.step_seq || 2) + ' 步教案', message: '正在生成第 ' + (payload.step_seq || 2) + ' 步教案…' });
      } else if (view.kind === 'step') renderStep(view.payload, {});
      else if (view.kind === 'done') renderDone(view.payload);
      else showView(view);
    } catch (e) {
      if (g !== A.flowGen) { A.busy = false; return; }
      A.busy = false;
      if (isCancelled(e)) { renderCancelled('已取消下一步生成。'); return; }
      renderError('生成下一步失败：' + errText(e), nextStepFlow, { title: '下一步生成失败' });
    }
  }

  // ---------------------------------------------------------------- step interactions
  function onAuditOrDisplayProbe(probe) {
    // Displayed step post-load checks: collect warnings & hard fallback if page fails hard.
    A.probe = probe;
    var rc = evalRenderChecks(probe, true, '');
    var pt = A.root && A.root.querySelector('#ag-render-check');
    if (pt) pt.textContent = rc.ok ? ('渲染检查通过' + (rc.warnings.length ? '（' + rc.warnings.length + ' 项提示）' : '')) : ('渲染警告：' + rc.hard.join(', '));
    if (!rc.ok && A.step && !A.hostFallback && !A.revBusy && !A.busy) {
      // Hard layout/post-render issue on displayed page: auto-repair via Generator using
      // structured issues (bounded), then re-audit/re-review; fall back to card if repair fails.
      repairDisplayedPage(rc, probe);
    }
    return rc;
  }

  function handlePageMessage(ev) {
    var frame = A.frame;
    if (!frame || !frame.contentWindow || ev.source !== frame.contentWindow) return;
    var d = ev.data;
    if (!d || typeof d !== 'object' || d.source !== 'sparky-page') return;
    if (d.type === 'ready') onPageReady(d.payload || {});
    else if (d.type === 'probe') {
      if (A.step && A.view === 'step') onAuditOrDisplayProbe(d.payload || {});
    }
    else if (d.type === 'submit') onSubmitPayload(d.payload || {});
    else if (d.type === 'event') onPageEvent(d.payload || {});
    else if (d.type === 'resize') { /* page-requested resize: host keeps stable first-screen frame */ }
  }
  function onPageReady(payload) {
    if (A.frameReady) return;
    A.frameReady = true;
    if (A.readyTimer) { clearTimeout(A.readyTimer); A.readyTimer = null; }
    var loading = A.root && A.root.querySelector('#ag-page-loading');
    if (loading) loading.hidden = true;
    setStatus('ready', A.step && A.step.degraded ? '安全降级页面已就绪' : '页面已就绪 · 已通过独立专家审校');
    sendHost('init', { theme: A.theme, contract: 'agent-page-1' });
    sendHost('probe', {});
    // Resume: re-send last grader feedback so page renders it in-page.
    if (A.currentStepOpts && A.currentStepOpts.resume && A.lastFeedback) {
      sendGraderFeedback(A.lastFeedback);
    }
  }
  function sendGraderFeedback(fb) {
    if (!fb) return;
    hideFallbackFeedback();
    var attempt = {
      attempt_id: fb.attempt_id || '',
      verdict: fb.verdict || (fb.correct ? 'pass' : 'retry'),
      correct: !!fb.correct || fb.verdict === 'pass',
      feedback: fb.feedback || '',
      error_attribution: fb.error_attribution || '',
      error_attribution_zh: fb.error_attribution_zh || '',
      next_step: fb.next_step || '',
      score: fb.score
    };
    A.pendingAttempt = attempt;
    sendHost('feedback', attempt);
    if (A.ackTimer) clearTimeout(A.ackTimer);
    A.ackTimer = setTimeout(function () {
      if (A.pendingAttempt === attempt) {
        showFallbackFeedback(attempt);
        A.pendingAttempt = null;
      }
    }, 900);
  }
  function onPageEvent(p) {
    var name = p && p.name;
    var payload = (p && p.payload) || {};
    if (name === 'feedback_rendered') {
      if (A.ackTimer) { clearTimeout(A.ackTimer); A.ackTimer = null; }
      A.pendingAttempt = null;
      hideFallbackFeedback();
    } else if (name === 'learner_feedback') {
      var text = String(payload.text || '').trim().slice(0, 300);
      if (text) handleLearnerFeedback(text);
    }
  }

  function payloadSummary(payload) {
    try {
      if (!payload || typeof payload !== 'object') return String(payload);
      if (payload.type === 'multi' && payload.value && payload.value.answers) return 'multi · ' + JSON.stringify(payload.value.answers).slice(0, 240);
      if (payload.type && payload.value !== undefined) return payload.type + ' · ' + JSON.stringify(payload.value).slice(0, 240);
      return JSON.stringify(payload).slice(0, 300);
    } catch (e) { return String(payload).slice(0, 200); }
  }
  async function onSubmitPayload(payload) {
    if (A.grading || A.busy) return;
    A.grading = true;
    hideFallbackFeedback();
    setStatus('warn', '教练正在批改…');
    updateAttemptsUi();
    var hintsUsed = A.hintsUsed;
    try {
      var res = await safeCall('agent_grade', { payload: payload, hints_used: hintsUsed });
      A.grading = false;
      if (!res) throw new Error('批改返回为空');
      var attempt = {
        attempt_id: res.attempt_id || '',
        attempt_index: res.attempt_index || (A.attempts.length + 1),
        step_id: res.step_id || (A.step && A.step.step_id),
        unit_id: res.unit_id || (A.step && A.step.unit_id),
        payload: payload,
        verdict: res.verdict || (res.correct ? 'pass' : 'retry'),
        correct: !!res.correct || res.verdict === 'pass',
        score: res.score,
        feedback: res.feedback || '',
        error_attribution: res.error_attribution || '',
        error_attribution_zh: res.error_attribution_zh || '',
        next_step: res.next_step || '',
        hints_used: hintsUsed,
        source: 'agent-grader'
      };
      A.attempts.push(attempt);
      A.lastFeedback = attempt;
      if (A.step) {
        A.step.last_feedback = attempt;
        A.step.attempts = A.attempts;
        A.step.can_next = !!attempt.correct;
        if (res.progress) A.step.progress = res.progress;
      }
      var pb = A.root && A.root.querySelector('[data-agent-progress-badge]');
      if (pb && res.progress) pb.textContent = (res.progress.done || 0) + '/' + (res.progress.total || 0);
      setStatus(attempt.correct ? 'ready' : 'warn', attempt.correct ? '批改完成 · 通过（反馈已渲染在页面内）' : '批改完成 · 再试一次（反馈已渲染在页面内）');
      updateAttemptsUi();
      sendGraderFeedback(attempt);
    } catch (e) {
      A.grading = false;
      if (isCancelled(e)) { setStatus('warn', '已取消批改'); toast('已取消批改'); updateAttemptsUi(); return; }
      setStatus('warn', '批改失败：' + errText(e));
      toast('批改失败：' + cut(errText(e), 50));
      // Graceful grader failure: show retry feedback inside page/host fallback, keep editable.
      var failAttempt = {
        attempt_id: 'err-' + nowMs(), verdict: 'retry', correct: false,
        feedback: '评分教练暂时没有响应，请稍后再试一次。',
        error_attribution: 'wrong_type', error_attribution_zh: '批改服务暂时失败（可重试提交）',
        next_step: '检查答案后再提交一次。'
      };
      sendGraderFeedback(failAttempt);
      updateAttemptsUi();
    }
  }

  async function handleLearnerFeedback(text) {
    if (A.revBusy || A.busy || A.grading) return;
    A.revBusy = true;
    A.attemptsBeforeRev = A.attempts.slice();
    showInlineProgress('正在理解你的反馈…');
    try {
      var view = await safeCall('agent_revise_page', { feedback: text });
      if (!view) throw new Error('修订返回为空');
      if (view.kind === 'needs_audit') {
        var payload = view.payload || {};
        var ack = payload.ack || '已收到你的反馈，正在调整本页…';
        A.revBusy = false;
        // Switch to progress view during revision + audit/review; preserves step_id/unit.
        startProgress({ stage: 'generate', title: '正在按你的反馈调整本页', message: ack, stepLabel: '第 ' + ((A.step && A.step.step_seq) || 1) + ' 步' });
        var stepLabel = '第 ' + ((A.step && A.step.step_seq) || 1) + ' 步';
        await auditAndReviewLoop(payload.candidate || {}, { localRevision: true, stepLabel: stepLabel, stage: 'revise', title: '正在按你的反馈调整本页', message: ack });
      } else if (view.kind === 'step') {
        A.revBusy = false;
        renderStep(view.payload, { resume: false });
      } else {
        A.revBusy = false;
        showView(view);
      }
    } catch (e) {
      A.revBusy = false;
      hideInlineProgress();
      if (isCancelled(e)) { setStatus('warn', '已取消本页修订'); }
      else { setStatus('warn', '修订失败：' + cut(errText(e), 60)); toast(errText(e)); }
    }
  }
  async function repairDisplayedPage(rc, probe) {
    if (!A.step || A.revBusy || A.busy) return;
    A.revBusy = true;
    A.busy = true;
    var stepLabel = '第 ' + ((A.step && A.step.step_seq) || 1) + ' 步';
    var msg = '版式/渲染检查未通过：' + cut((rc.hard || []).join('；'), 120);
    startProgress({ stage: 'repair', title: '版式检查未通过，正在自动修订', message: msg, stepLabel: stepLabel, retry: true });
    try {
      var view = await safeCall('agent_repair_step', {
        issues: rc.hard || [msg], warnings: rc.warnings || [],
        audit: (probe && probe.audit) || probe || {}, probe: probe || {}
      });
      A.revBusy = false;
      A.busy = false;
      if (!view || !view.kind) { showHostFallback(A.step, msg); return; }
      if (view.kind === 'needs_audit') {
        var p = view.payload || {};
        await auditAndReviewLoop(p.candidate || {}, { stepLabel: stepLabel, stage: 'repair', title: '正在修复版式与首屏', message: msg, localRevision: false });
      } else if (view.kind === 'step') renderStep(view.payload, { resume: false });
      else if (view.kind === 'done') renderDone(view.payload);
      else showView(view);
    } catch (e) {
      A.revBusy = false; A.busy = false;
      if (A.step) showHostFallback(A.step, msg + (e && e.message ? '（' + cut(errText(e), 80) + '）' : ''));
    }
  }
  function showInlineProgress(msg) {
    var el = A.root && A.root.querySelector('#ag-inline-progress');
    if (!el) return;
    el.hidden = false;
    el.innerHTML = '<div style="display:flex;flex-direction:column;gap:8px;align-items:center"><span class="ag-spinner"></span><span>' + esc(msg) + '</span><span class="ag-note">按你的反馈做局部修订，随后由独立 Reviewer 重新审校。</span></div>';
  }
  function hideInlineProgress() {
    var el = A.root && A.root.querySelector('#ag-inline-progress');
    if (el) { el.hidden = true; el.innerHTML = ''; }
  }

  async function requestHint() {
    if (A.hints.length === 0) { toast('当前步骤没有提示'); return; }
    if (A.hintsRevealed >= A.hints.length) { renderHintsPanel(); return; }
    var next = A.hintsRevealed + 1;
    A.hintsOpen = true;
    try {
      var r = await safeCall('agent_hint', { index: next });
      if (!r) throw new Error('提示返回为空');
      if (r.total && A.hints.length !== r.total && A.hints.length === 0) A.hints = [];
      A.hintsRevealed = Math.max(A.hintsRevealed, Number(r.index || next));
      A.hintsUsed = Math.max(A.hintsUsed, Number(r.used || A.hintsRevealed));
      if (r.text && !A.hints[A.hintsRevealed - 1]) A.hints[A.hintsRevealed - 1] = r.text;
      if (r.label) {
        // label shown in panel header (offline/fallback labelling preserved)
        A.hintLabel = r.label;
      }
      renderHintsPanel();
      var panel = A.root && A.root.querySelector('#ag-hint-panel');
      if (panel && r.label) {
        var head = panel.querySelector('.ag-hint-head span');
        if (head) head.textContent = '提示 · ' + r.label;
      }
      updateHintButton();
      sendHost('hint', { index: r.index, text: r.text, total: r.total, source: r.source, offline: !!r.offline });
    } catch (e) {
      toast('提示失败：' + cut(errText(e), 50));
    }
  }
  function toggleTheme() {
    A.theme = A.theme === 'dark' ? 'light' : 'dark';
    if (A.root) A.root.setAttribute('data-sp-theme', A.theme);
    sendHost('theme', { theme: A.theme });
    sendHost('probe', {});
  }
  function resetPage() {
    hideFallbackFeedback();
    sendHost('reset', {});
    sendHost('probe', {});
    setStatus(A.frameReady ? 'ready' : 'loading', A.frameReady ? '已重置，可重新作答' : '正在加载页面…');
  }
  async function requestAgentReview() {
    if (A.reviewBusy) return;
    if (A.attempts.length === 0) { toast('提交并判定后才能复盘'); return; }
    A.reviewBusy = true;
    var btn = A.root && A.root.querySelector('#ag-review-btn');
    if (btn) { btn.disabled = true; btn.textContent = '复盘中…'; }
    try {
      var r = await safeCall('agent_request_review', {});
      A.review = r || { text: '', source: 'offline', offline: true };
      A.reviewOpen = true;
      renderReviewPanel();
      setStatus('ready', r && r.source === 'model' ? '复盘已生成（模型）' : '复盘已生成（离线/降级，已标注）');
    } catch (e) {
      if (isCancelled(e)) toast('已取消复盘');
      else toast('复盘失败：' + cut(errText(e), 50));
    }
    A.reviewBusy = false;
    if (btn) { btn.disabled = false; btn.textContent = '复盘'; }
  }
  function renderReviewPanel() {
    var panel = A.root && A.root.querySelector('#ag-review-panel');
    if (!panel) return;
    if (!A.reviewOpen || !A.review) { panel.hidden = true; return; }
    panel.hidden = false;
    var r = A.review;
    var src = r.source === 'model' ? '模型复盘（Conductor）' : (r.offline ? ('离线复盘（未调用模型）' + (r.error ? ' · ' + cut(r.error, 40) : '')) : '复盘');
    panel.innerHTML = '<div class="ag-kicker">判后复盘 · ' + esc(src) + '</div><div>' + esc(r.text || '') + '</div>';
  }
  async function submitFallbackAnswer() {
    var ta = A.root && A.root.querySelector('#agent-fallback-answer');
    var text = String((ta && ta.value) || '').trim();
    if (!text) { toast('先写下你的答案'); return; }
    var out = A.root && A.root.querySelector('#agent-fallback-feedback');
    if (out) out.textContent = '教练正在批改…';
    try {
      var res = await safeCall('agent_grade', { payload: { type: 'text', value: { text: text } }, hints_used: A.hintsUsed });
      A.lastFeedback = Object.assign({}, res, { payload: { type: 'text', value: { text: text } } });
      A.attempts.push(A.lastFeedback);
      if (out) {
        out.textContent = (res.verdict === 'pass' ? '通过：' : (res.verdict === 'partial' ? '部分正确：' : '再试一次：')) + (res.feedback || '') + ' · 归因：' + (res.error_attribution_zh || res.error_attribution || '') + (res.next_step ? ' · 下一步：' + res.next_step : '');
      }
      updateAttemptsUi();
    } catch (e) {
      if (out) out.textContent = '批改失败：' + errText(e);
    }
  }

  // ---------------------------------------------------------------- error/cancelled/done views
  function renderCancelled(msg) {
    clearTimers();
    A.view = 'cancelled';
    var html = '<div class="ag-app"><div class="ag-shell"><div class="ag-head"><div class="ag-brandrow"><div class="ag-brand"><span>Sparky Learn Anything</span><span class="ag-sub">Conductor · Cancelled</span></div></div><h1 class="ag-title">已取消</h1><p class="ag-lead">' + esc(msg || '已取消本次生成。') + '</p></div>'
      + '<div class="ag-plan-body"><div class="ag-card"><div class="ag-actions"><span class="ag-note">取消不会写入未完成步骤；可重试或回到记录。</span><span style="display:flex;gap:8px"><button type="button" class="ag-btn primary" data-agent-act="retry-flow">重试</button><button type="button" class="ag-btn" data-agent-act="open-log">看记录</button></span></div></div></div></div></div>';
    setRootHtml(html);
  }
  function renderError(msg, retryFn, opts) {
    clearTimers();
    opts = opts || {};
    A.view = 'error';
    A.error = msg;
    A.errorRetry = retryFn || null;
    A.errorOpts = opts;
    var html = '<div class="ag-app"><div class="ag-shell"><div class="ag-head"><div class="ag-brandrow"><div class="ag-brand"><span>Sparky Learn Anything</span><span class="ag-sub">Conductor · Error</span></div><span class="ag-badge warn">需要处理</span></div><h1 class="ag-title">' + esc(opts.title || '生成失败') + '</h1></div>'
      + '<div class="ag-plan-body"><div class="ag-error-card"><h2>' + esc(opts.title || '生成失败') + '</h2><div data-agent-error-text>' + esc(msg) + '</div>'
      + '<div class="ag-actions" style="margin-top:10px"><span class="ag-note">不会显示空白页；可重试、回到入口或查看记录。在线模式不再回退旧版双栏教学界面。</span><span style="display:flex;gap:8px;flex-wrap:wrap">'
      + '<button type="button" class="ag-btn primary" data-agent-act="retry-flow">重试</button>'
      + '<button type="button" class="ag-btn" data-agent-act="home-entry">回到入口</button>'
      + '<button type="button" class="ag-btn" data-agent-act="open-log">看记录</button></span></div></div></div></div></div>';
    setRootHtml(html);
  }
  function renderDone(payload) {
    clearTimers();
    A.view = 'done';
    A.done = payload || {};
    var prog = payload.progress || {};
    var items = (prog.items || []).map(function (it) {
      var cls = it.state === 'x' ? 'done' : (it.state === 's' ? 'skip' : '');
      var mk = it.state === 'x' ? '[x]' : (it.state === 's' ? '[s]' : (it.state === '·' ? '[·]' : '[ ]'));
      return '<div class="ag-item ' + cls + '"><span class="mk">' + esc(mk) + '</span><span>' + esc(it.text || '') + '</span></div>';
    }).join('');
    var html = '<div class="ag-app"><div class="ag-shell"><div class="ag-head"><div class="ag-brandrow"><div class="ag-brand"><span>Sparky Learn Anything</span><span class="ag-sub">Conductor · Completed</span></div><span class="ag-badge pass">计划完成</span></div><h1 class="ag-title">这一轮学习计划已完成</h1><p class="ag-lead">' + esc(payload.summary || '可以查看记录/报告，或回到计划继续反馈调整。') + '</p></div>'
      + '<div class="ag-done"><div class="ag-card"><div class="ag-kicker">进度 ' + esc((prog.done || 0) + '/' + (prog.total || 0)) + '</div><div class="ag-items">' + (items || '<div class="ag-note">暂无地图项</div>') + '</div></div>'
      + '<div class="ag-actions"><span class="ag-note">记录已写入 md 日志与 agent 产物；导出/导入会一并打包（不含密钥）。</span><span style="display:flex;gap:8px"><button type="button" class="ag-btn" data-agent-act="open-log">查看记录 / 报告 / 导出</button><button type="button" class="ag-btn" data-agent-act="open-providers">模型设置</button></span></div></div></div></div>';
    setRootHtml(html);
  }

  // ---------------------------------------------------------------- view dispatcher
  function showView(view) {
    if (!view) { renderError('后端返回为空', startFlow, {}); return; }
    A.stateView = view;
    if (view.kind === 'plan') renderPlan(view);
    else if (view.kind === 'step') renderStep(view.payload || {}, { resume: true });
    else if (view.kind === 'needs_audit') {
      var p = view.payload || {};
      startProgress({ stage: 'generate', title: '正在准备学习步骤', message: '正在继续未完成的页面审校…', stepLabel: '第 ' + (p.step_seq || 1) + ' 步' });
      auditAndReviewLoop(p.candidate || {}, { stepLabel: '第 ' + (p.step_seq || 1) + ' 步', resume: true, localRevision: !!p.local_revision });
    }
    else if (view.kind === 'confirmed') {
      // Confirmed plan but no pending step: recover safely by generating step 1.
      startProgress({ stage: 'generate', title: '正在生成第 1 步教案', message: '计划已确认，正在生成第 1 步教案…', stepLabel: '第 1 步' });
      generateStepFlow();
    } else if (view.kind === 'planning') {
      startFlow();
    } else if (view.kind === 'done') renderDone(view.payload || {});
    else if (view.kind === 'none' || !view.exists) {
      // No Agent session for this direction: show the clean read/migrate home, never legacy round.
      var st = currentStateView();
      if (st.has_direction) renderDirectionHome();
      else if (st.has_key && !st.offline) renderEntry();
      else renderOffline();
    } else renderError('未知的 Agent 状态：' + view.kind, startFlow, {});
  }
  function deactivateAndLegacy() {
    // Legacy UI is not reachable from the online Agent flow; kept only as a safe home redirect.
    var st = currentStateView();
    if (st.has_direction) renderDirectionHome();
    else if (st.has_key && !st.offline) renderEntry();
    else renderOffline();
  }

  // ---------------------------------------------------------------- click/input handlers
  function onClick(ev) {
    var el = ev.target && ev.target.closest ? ev.target.closest('[data-agent-act]') : null;
    if (!el || !A.root.contains(el)) return;
    ev.stopPropagation();
    ev.preventDefault();
    var act = el.getAttribute('data-agent-act');
    if (act === 'cancel') {
      A.flowGen = (A.flowGen || 0) + 1;
      try { safeCall('cancel_request', {}).catch(function () {}); } catch (e) {}
      renderCancelled('已取消当前生成/审校。');
      return;
    }
    if (act === 'retry-flow') {
      if (A.errorRetry) { var f = A.errorRetry; A.errorRetry = null; f(); }
      else startFlow();
      return;
    }
    if (act === 'hide-board') { try { safeCall('hide_board', {}).catch(function () {}); } catch (e) {} return; }
    if (act === 'start-plan') { startFromEntry(); return; }
    if (act === 'open-direction') { renderDirectionHome(); return; }
    if (act === 'agent-start-direction') { startFlow(); return; }
    if (act === 'new-direction-entry') { renderEntry(); return; }
    if (act === 'home-entry') { renderEntry(); return; }
    if (act === 'open-log') { deactivate(); if (A.opts.loadLog) A.opts.loadLog(); return; }
    if (act === 'open-providers') { deactivate(); if (A.opts.openProviders) A.opts.openProviders(); return; }
    if (act === 'plan-chip') {
      var txt = el.getAttribute('data-text') || '';
      var input = A.root.querySelector('#agent-plan-feedback-input');
      if (input) {
        var cur = String(input.value || '').trim();
        input.value = cur ? (cur.indexOf(txt) >= 0 ? cur : cur + '，' + txt) : txt;
        A.planFeedbackText = input.value;
        input.focus();
      }
      return;
    }
    if (act === 'plan-version') { selectPlanVersion(el.getAttribute('data-version')); return; }
    if (act === 'send-plan-feedback') { sendPlanFeedback(); return; }
    if (act === 'confirm-plan') { confirmPlan(el.getAttribute('data-version') || (A.planView && A.planView.viewing_version) || 1); return; }
    if (act === 'hint') { requestHint(); return; }
    if (act === 'hint-next') { requestHint(); return; }
    if (act === 'hint-close') { A.hintsOpen = false; renderHintsPanel(); return; }
    if (act === 'theme') { toggleTheme(); return; }
    if (act === 'reset') { resetPage(); return; }
    if (act === 'review') { requestAgentReview(); return; }
    if (act === 'next') { nextStepFlow(); return; }
    if (act === 'fallback-submit') { submitFallbackAnswer(); return; }
    if (act === 'fallback-reload') {
      if (A.step) {
        var box = A.root && A.root.querySelector('#ag-host-fallback');
        if (box) box.hidden = true;
        A.hostFallback = null;
        mountStepIframe(A.step, { resume: false });
      }
      return;
    }
  }
  function onInput(ev) {
    var t = ev.target;
    if (!t || !t.getAttribute) return;
    if (t.getAttribute('data-agent-field') === 'plan-feedback') {
      A.planFeedbackText = t.value;
    } else if (t.getAttribute('data-field') === 'ask') {
      A.entryText = t.value;
    }
  }

  function tryResume(fallbackCb) {
    var st = A.opts.state && A.opts.state();
    if (!st || st.offline || !st.has_key) { if (fallbackCb) fallbackCb(); return; }
    safeCall('agent_state', {}).then(function (view) {
      if (view && view.exists && view.kind && view.kind !== 'none') {
        showView(view);
      } else if (fallbackCb) fallbackCb();
    }, function () {
      if (fallbackCb) fallbackCb();
    });
  }

  function init(opts) {
    A = makeState();
    A.opts = opts || {};
    A.root = document.getElementById('agent-root');
    if (!A.root) {
      A.root = document.createElement('div');
      A.root.id = 'agent-root';
      A.root.hidden = true;
      var surface = document.getElementById('surface');
      if (surface) surface.appendChild(A.root);
    }
    if (!document.getElementById('agent-ui-style')) {
      var st = document.createElement('style');
      st.id = 'agent-ui-style';
      st.textContent = CSS;
      (document.head || document.documentElement).appendChild(st);
    }
    A.root.addEventListener('click', onClick);
    A.root.addEventListener('input', onInput);
    A.root.addEventListener('keydown', function (ev) {
      if (ev.key === 'Enter' && !ev.shiftKey && ev.target && ev.target.getAttribute && ev.target.getAttribute('data-field') === 'ask') {
        ev.preventDefault();
        startFromEntry();
      }
    });
    window.addEventListener('message', function (ev) {
      if (A && A.active) handlePageMessage(ev);
    });
    try {
      window.F.listen('forge-phase', function (msg) {
        if (!A || !A.active) return;
        var s = String(msg == null ? '' : msg);
        if (!s) return;
        if (A.view === 'progress' && A.progress) {
          var stage = stageFromMessage(s);
          var retry = /修订|重试|修复/.test(s);
          updateProgress(s, stage, { retry: retry });
        }
      });
    } catch (e) {}
    window.AgentUI = {
      init: init,
      tryResume: tryResume,
      startFlow: startFlow,
      deactivate: deactivate,
      restore: restoreFromState,
      showEntry: renderEntry,
      renderOffline: renderOffline,
      showDirectionHome: renderDirectionHome,
      currentDirection: function () { return A ? A.direction : ''; },
      currentView: function () { return A ? A.view : ''; },
      isActive: function () { return !!(A && A.active); },
      fit: function () { fit(); },
      __state: function () { return A; }
    };
  }

  window.AgentUI = { init: init };
})();

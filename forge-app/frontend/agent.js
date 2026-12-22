/* Phase K v3 Agent mode UI (calm single-track Agent flow: entry -> research progress ->
   plan negotiation/diff -> lesson generation progress -> paper artboard lesson shell with
   in-page Grader feedback, local revision dock, records/continuation).
   Runs inside board.html WebView and uses only Rust IPC commands. */
(function () {
  'use strict';
  var A = null;

  var CSS = [
    '#agent-root{font-family:var(--sp-font,"Segoe UI Variable Text","Segoe UI","Microsoft YaHei UI","Microsoft YaHei",sans-serif);color:var(--sp-text,#E6EDF2);font-size:14px;line-height:1.55;letter-spacing:.012em;width:100%;-webkit-user-select:text;user-select:text;font-variant-numeric:tabular-nums;}',
    '#surface.agent-active{width:calc(100vw - 36px) !important;max-width:1320px !important;margin:0 auto !important;background:transparent !important;box-shadow:none !important;backdrop-filter:none !important;-webkit-backdrop-filter:none !important;overflow:visible !important;max-height:none !important;animation:none !important;border-radius:0 !important;}',
    '#surface.agent-active #rail{display:none;}',
    '#agent-root .ag-app{padding:8px;width:100%;box-sizing:border-box;}',
    '#agent-root .ag-shell{--shell-w:1232px;--shell-h:688px;width:100%;max-width:min(var(--shell-w),calc(100vw - 52px));height:var(--shell-h);max-height:calc(100vh - 52px);margin:0 auto;display:flex;flex-direction:column;min-height:0;border-radius:22px;border:1px solid rgba(196,212,224,.12);background:var(--sp-glass),rgba(13,19,25,.90);-webkit-backdrop-filter:blur(28px) saturate(1.25);backdrop-filter:blur(28px) saturate(1.25);box-shadow:var(--sp-shadow-window,0 32px 96px rgba(0,0,0,.58),0 6px 22px rgba(0,0,0,.34),inset 0 1px 0 rgba(255,255,255,.065));overflow:hidden;position:relative;}',
    '#agent-root .ag-app[data-agent-view="entry"] .ag-shell{--shell-w:1040px;--shell-h:620px;}',
    '#agent-root .ag-app[data-agent-view="progress"] .ag-shell{--shell-w:920px;--shell-h:636px;}',
    '#agent-root .ag-app[data-agent-view="plan"] .ag-shell{--shell-w:1180px;--shell-h:688px;}',
    '#agent-root .ag-app[data-agent-view="step"] .ag-shell{--shell-w:1240px;--shell-h:700px;}',
    '#agent-root .ag-app[data-agent-view="offline"] .ag-shell{--shell-w:980px;--shell-h:636px;}',
    '#agent-root .ag-app[data-agent-view="direction"] .ag-shell{--shell-w:1040px;--shell-h:620px;}',
    '#agent-root .ag-app[data-agent-view="cancelled"] .ag-shell,#agent-root .ag-app[data-agent-view="error"] .ag-shell,#agent-root .ag-app[data-agent-view="done"] .ag-shell{--shell-w:1120px;--shell-h:660px;}',
    '#agent-root .ag-shell.size-compact{--shell-w:780px;}',
    '#agent-root .ag-shell.size-fullscreen{--shell-w:1600px;--shell-h:960px;max-width:calc(100vw - 52px);}',
    '@media (max-width:1000px){#agent-root .ag-shell{--shell-h:588px !important;}}',
    /* topbar */
    '#agent-root .ag-topbar{height:54px;flex:none;display:flex;align-items:center;gap:12px;padding:0 16px 0 20px;border-bottom:1px solid var(--sp-line-soft);min-width:0;}',
    '#agent-root .sp-brand{display:flex;align-items:center;gap:9px;font-size:14px;font-weight:600;letter-spacing:.015em;color:var(--sp-text);white-space:nowrap;flex:none;}',
    '#agent-root .sp-brand .ic{width:22px;height:22px;color:var(--sp-accent);}',
    '#agent-root .sp-ctx{display:flex;align-items:center;gap:8px;min-width:0;color:var(--sp-muted);font-size:12.5px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;}',
    '#agent-root .sp-ctx::before{content:"";width:1px;height:14px;background:var(--sp-line-strong);flex:none;}',
    '#agent-root .sp-ctx b{color:var(--sp-text-soft);font-weight:500;overflow:hidden;text-overflow:ellipsis;}',
    '#agent-root .sp-top-actions{margin-left:auto;display:flex;align-items:center;gap:8px;flex:none;}',
    '@media (max-width:1000px){#agent-root .ag-topbar{height:50px;padding:0 12px 0 16px;}}',
    /* shared controls */
    '#agent-root .ag-btn{display:inline-flex;align-items:center;justify-content:center;gap:6px;height:36px;padding:0 12px;border-radius:10px;border:1px solid var(--sp-line-strong);background:transparent;font:inherit;font-size:12.5px;font-weight:500;line-height:1.3;color:var(--sp-text);white-space:nowrap;cursor:pointer;transition:background var(--sp-dur-fast,120ms),border-color var(--sp-dur-fast,120ms),color var(--sp-dur-fast,120ms);}',
    '#agent-root .ag-btn:hover{border-color:var(--sp-accent-line);background:var(--sp-surface-hover);}',
    '#agent-root .ag-btn:disabled{opacity:.42;cursor:not-allowed;}',
    '#agent-root .ag-btn.primary{background:var(--sp-accent);border-color:transparent;color:var(--sp-accent-ink);font-weight:600;box-shadow:inset 0 1px 0 rgba(255,255,255,.28),0 8px 20px rgba(156,198,210,.14);}',
    '#agent-root .ag-btn.primary:hover{background:var(--sp-accent-hi);}',
    '#agent-root .ag-btn.soft{background:var(--sp-accent-soft);border-color:var(--sp-accent-line);color:var(--sp-accent-hi);}',
    '#agent-root .ag-btn.ghost{border-color:transparent;color:var(--sp-muted);}',
    '#agent-root .ag-btn.ghost:hover{color:var(--sp-text);background:var(--sp-surface-hover);}',
    '#agent-root .ag-btn.sm{height:31px;padding:0 10px;font-size:12px;border-radius:9px;}',
    '#agent-root .ag-btn.lg{height:44px;padding:0 20px;font-size:14.5px;border-radius:12px;}',
    '#agent-root .ag-btn.link{border:0;background:none;padding:0 4px;color:var(--sp-accent);height:auto;}',
    '#agent-root .ag-btn.danger{color:var(--sp-danger);border-color:var(--sp-danger-line);}',
    '#agent-root .ag-btn .ic{width:15px;height:15px;}',
    '#agent-root .ag-badge{display:inline-flex;align-items:center;gap:5px;height:24px;padding:0 9px;border-radius:999px;border:1px solid var(--sp-line);background:rgba(255,255,255,.02);font-size:11.5px;color:var(--sp-text-soft);white-space:nowrap;}',
    '#agent-root .ag-badge.accent{color:var(--sp-accent);border-color:var(--sp-accent-line);background:var(--sp-accent-soft);}',
    '#agent-root .ag-badge.pass{color:var(--sp-pass);border-color:var(--sp-pass-line);background:var(--sp-pass-soft);}',
    '#agent-root .ag-badge.warn{color:var(--sp-warn);border-color:var(--sp-warn-line);background:var(--sp-warn-soft);}',
    '#agent-root .ag-badge.info{color:var(--sp-accent);border-color:var(--sp-accent-line);background:var(--sp-accent-soft);}',
    '#agent-root .ag-spinner{width:17px;height:17px;border-radius:50%;border:1.6px solid rgba(156,198,210,.24);border-top-color:var(--sp-accent);border-right-color:var(--sp-accent);animation:agspin .9s linear infinite;flex:none;display:inline-block;}',
    '@keyframes agspin{to{transform:rotate(360deg);}}',
    '#agent-root .sp-note{font-size:12px;color:var(--sp-muted);line-height:1.6;}',
    '#agent-root .sp-grow{flex:1;min-width:0;}',
    /* mode badge shared with legacy views */
    '.mode-badge{display:inline-flex;align-items:center;gap:6px;height:26px;padding:0 10px;border-radius:999px;border:1px solid var(--sp-line);background:rgba(255,255,255,.02);font-size:12px;color:var(--sp-text-soft);white-space:nowrap;}',
    '.mode-badge.online{color:var(--sp-accent);border-color:var(--sp-accent-line);background:var(--sp-accent-soft);}',
    '.mode-badge.offline{color:var(--sp-warn);border-color:var(--sp-warn-line);background:var(--sp-warn-soft);}',
    /* entry */
    '#agent-root .sp-entry-body{flex:1;min-height:0;display:flex;align-items:center;justify-content:center;padding:24px 28px 22px;overflow-y:auto;}',
    '#agent-root .sp-entry-inner{width:100%;max-width:720px;display:flex;flex-direction:column;}',
    '#agent-root .sp-entry-head{text-align:center;margin-bottom:20px;}',
    '#agent-root .sp-entry-head h1{margin:0;font-family:var(--sp-font-display,var(--sp-font));font-size:31px;font-weight:630;letter-spacing:.01em;line-height:1.25;color:var(--sp-text);}',
    '#agent-root .sp-entry-head p{margin:8px 0 0;font-size:14px;color:var(--sp-muted);line-height:1.65;}',
    '#agent-root .sp-composer{border-radius:16px;border:1px solid var(--sp-accent-line);background:linear-gradient(180deg,rgba(255,255,255,.045),rgba(255,255,255,.015)),rgba(10,16,22,.55);box-shadow:0 14px 40px rgba(0,0,0,.26),0 0 0 3px rgba(156,198,210,.055);padding:14px 16px 12px;}',
    '#agent-root .sp-composer-input{width:100%;height:54px;border:0;outline:none;background:transparent;color:var(--sp-text);font-size:16px;line-height:1.7;padding:0;letter-spacing:.01em;}',
    '#agent-root .sp-composer-input::placeholder{color:var(--sp-muted);}' ,
    '#agent-root .sp-composer-input:focus-visible{box-shadow:none;}' ,
    '#agent-root .sp-composer:focus-within{border-color:var(--sp-accent);box-shadow:0 14px 40px rgba(0,0,0,.26),0 0 0 3px rgba(156,198,210,.12);}' ,
    '#agent-root .sp-fb-input:focus-within{border-color:var(--sp-accent-line);box-shadow:0 0 0 3px rgba(156,198,210,.10);}' ,
    '#agent-root .sp-fb-input input:focus-visible{box-shadow:none;}',
    '#agent-root .sp-composer-foot{display:flex;align-items:center;justify-content:space-between;gap:12px;margin-top:6px;padding-top:10px;border-top:1px solid var(--sp-line-soft);}',
    '#agent-root .sp-composer-hint{display:flex;align-items:center;gap:6px;font-size:11.5px;color:var(--sp-muted);min-width:0;}',
    '#agent-root .sp-composer-hint .ic{width:13px;height:13px;color:var(--sp-accent);}',
    '#agent-root .sp-quickrow{display:flex;align-items:center;gap:7px;margin-top:12px;flex-wrap:wrap;}',
    '#agent-root .sp-quickrow .lbl{font-size:12px;color:var(--sp-muted);margin-right:2px;}',
    '#agent-root .qchip{height:30px;padding:0 11px;border-radius:999px;border:1px solid var(--sp-line);background:rgba(255,255,255,.022);font-size:12.5px;color:var(--sp-text-soft);cursor:pointer;transition:border-color var(--sp-dur-fast),background var(--sp-dur-fast),color var(--sp-dur-fast);}',
    '#agent-root .qchip:hover{border-color:var(--sp-accent-line);background:var(--sp-accent-soft);color:var(--sp-accent-hi);}',
    '#agent-root .sp-lower-grid{display:grid;grid-template-columns:1.15fr .85fr;gap:12px;margin-top:22px;}',
    '#agent-root .sp-resume-card{border-radius:14px;border:1px solid var(--sp-line);background:rgba(255,255,255,.025);padding:14px 16px;display:flex;flex-direction:column;gap:9px;min-width:0;}',
    '#agent-root .sp-resume-top{display:flex;align-items:center;gap:8px;font-size:11.5px;color:var(--sp-muted);}',
    '#agent-root .sp-resume-top .ic{width:14px;height:14px;color:var(--sp-accent);}',
    '#agent-root .sp-resume-title{font-size:14.5px;font-weight:600;color:var(--sp-text);line-height:1.4;overflow-wrap:anywhere;}',
    '#agent-root .sp-resume-meta{display:flex;align-items:center;gap:8px;font-size:12px;color:var(--sp-muted);flex-wrap:wrap;}',
    '#agent-root .sp-recent-card{border-radius:14px;border:1px solid var(--sp-line);background:rgba(255,255,255,.018);padding:12px 14px;display:flex;flex-direction:column;gap:2px;min-width:0;}',
    '#agent-root .sp-recent-card .rt{font-size:11.5px;color:var(--sp-muted);padding:2px 2px 7px;}',
    '#agent-root .sp-recent-row{display:flex;align-items:center;gap:9px;padding:7px 2px;border-top:1px solid var(--sp-line-soft);font-size:12.5px;color:var(--sp-text-soft);background:none;border-left:0;border-right:0;border-bottom:0;text-align:left;cursor:pointer;width:100%;}',
    '#agent-root .sp-recent-row:hover{color:var(--sp-accent-hi);}',
    '#agent-root .sp-recent-row .ic{width:14px;height:14px;color:var(--sp-muted);flex:none;}',
    '#agent-root .sp-recent-row .nm{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;}',
    '#agent-root .sp-recent-row .time{margin-left:auto;font-size:11px;color:var(--sp-faint);}',
    '@media (max-width:1000px){#agent-root .sp-entry-body{padding:24px 20px 16px;}#agent-root .sp-entry-head h1{font-size:27px;}#agent-root .sp-entry-head{margin-bottom:16px;}#agent-root .sp-lower-grid{margin-top:16px;}}',
    /* progress */
    '#agent-root .sp-progress-body{position:relative;flex:1;min-height:0;display:flex;flex-direction:column;align-items:center;padding:16px 28px 12px;overflow-y:auto;}',
    '#agent-root .sp-progress-inner{position:relative;width:100%;max-width:640px;display:flex;flex-direction:column;align-items:center;margin:auto 0;}',
    '#agent-root .sp-think-orb{width:50px;height:50px;margin-bottom:8px;flex:none;animation:spBreath 6.4s ease-in-out infinite;}',
    '#agent-root .sp-think-orb svg{width:50px;height:50px;overflow:visible;display:block;}',
    '@keyframes spBreath{0%,100%{opacity:.86;transform:scale(1);}50%{opacity:1;transform:scale(1.035);}}',
    '#agent-root .sp-progress-inner h1{margin:0;font-family:var(--sp-font-display,var(--sp-font));font-size:22px;font-weight:630;letter-spacing:.01em;line-height:1.35;text-align:center;color:var(--sp-text);overflow-wrap:anywhere;}',
    '#agent-root .sp-progress-inner .sub{margin:5px 0 0;font-size:13px;color:var(--sp-muted);text-align:center;max-width:52ch;line-height:1.65;overflow-wrap:anywhere;}',
    '#agent-root .sp-progress-card{width:100%;margin-top:14px;border-radius:16px;border:1px solid var(--sp-line);background:rgba(255,255,255,.022);overflow:hidden;display:flex;flex-direction:column;}',
    '#agent-root .st-list{display:flex;flex-direction:column;}',
    '#agent-root .ag-tstep{position:relative;display:flex;align-items:center;gap:12px;padding:8px 15px;min-height:44px;border-top:1px solid var(--sp-line-soft);}',
    '#agent-root .ag-tstep:first-child{border-top:0;}',
    '#agent-root .ag-tstep.active{background:linear-gradient(90deg,rgba(156,198,210,.065),rgba(156,198,210,.015) 62%,transparent);}',
    '#agent-root .ag-tstep.retry{background:linear-gradient(90deg,rgba(232,161,93,.07),transparent 70%);}',
    '#agent-root .ag-tstep .st-mark{width:22px;height:22px;flex:none;display:grid;place-items:center;}',
    '#agent-root .ag-tstep .done-ic{width:18px;height:18px;border-radius:50%;background:var(--sp-pass-soft);color:var(--sp-pass);display:grid;place-items:center;}',
    '#agent-root .ag-tstep .done-ic .ic{width:11px;height:11px;stroke-width:2.2;}',
    '#agent-root .ag-tstep .st-idx{width:18px;height:18px;border-radius:50%;border:1px solid var(--sp-line-strong);font-size:10px;color:var(--sp-muted);display:grid;place-items:center;}',
    '#agent-root .ag-tstep .st-text{min-width:0;flex:1;}',
    '#agent-root .ag-tstep .st-text b{display:block;font-size:13.5px;font-weight:500;color:var(--sp-text);line-height:1.4;}',
    '#agent-root .ag-tstep:not(.active):not(.done) .st-text b{color:var(--sp-text-soft);}',
    '#agent-root .ag-tstep .st-text small{display:block;font-size:11.5px;color:var(--sp-muted);line-height:1.5;margin-top:1px;overflow-wrap:anywhere;}',
    '#agent-root .ag-tstep .st-right{flex:none;font-size:11.5px;color:var(--sp-muted);white-space:nowrap;}',
    '#agent-root .ag-tstep.active .st-right{color:var(--sp-accent);}',
    '#agent-root .ag-tstep.retry .st-right{color:var(--sp-warn);}',
    '#agent-root .ag-tstep .row-progress{position:absolute;left:16px;right:16px;bottom:0;height:2px;border-radius:2px;background:rgba(196,212,224,.06);overflow:hidden;}',
    '#agent-root .ag-tstep .row-progress i{display:block;width:38%;height:100%;border-radius:2px;background:linear-gradient(90deg,transparent,var(--sp-accent) 35%,var(--sp-accent-hi) 65%,transparent);opacity:.85;animation:spLine 3.2s ease-in-out infinite;}',
    '@keyframes spLine{0%,100%{transform:translateX(-20%);}50%{transform:translateX(180%);}}',
    '#agent-root .sp-progress-current{font-size:12px;color:var(--sp-muted);line-height:1.5;padding:7px 15px;border-top:1px solid var(--sp-line-soft);background:rgba(255,255,255,.012);overflow-wrap:anywhere;}',
    '#agent-root .sp-reassure{width:100%;display:flex;align-items:flex-start;gap:8px;margin-top:9px;padding:8px 11px;border-radius:11px;border:1px solid var(--sp-line-soft);background:rgba(255,255,255,.015);font-size:12px;line-height:1.6;color:var(--sp-muted);}',
    '#agent-root .sp-reassure .ic{width:14px;height:14px;color:var(--sp-accent);margin-top:2px;flex:none;}',
    '#agent-root .sp-reassure b{color:var(--sp-text-soft);font-weight:500;}',
    '#agent-root .sp-repair-note{width:100%;margin-top:8px;display:flex;align-items:flex-start;gap:9px;padding:9px 12px;border-radius:11px;border:1px solid var(--sp-line-soft);background:rgba(232,161,93,.055);font-size:12px;line-height:1.55;color:var(--sp-text-soft);}',
    '#agent-root .sp-repair-note .ic{width:14px;height:14px;color:var(--sp-warn);margin-top:2px;flex:none;}',
    '#agent-root .sp-progress-history{display:none;}',
    '#agent-root .sp-progress-history .ag-hrow{display:flex;justify-content:space-between;gap:12px;font-size:11.5px;color:var(--sp-faint);border-bottom:1px dashed var(--sp-line-soft);padding:2px 0;}',
    '#agent-root .sp-progress-foot{width:100%;display:flex;align-items:center;justify-content:space-between;gap:12px;margin-top:9px;flex-wrap:wrap;}',
    '@media (max-width:1000px){#agent-root .sp-progress-body{padding:18px 24px 12px;}#agent-root .sp-progress-card{margin-top:14px;}#agent-root .ag-tstep{min-height:43px;padding:8px 14px;}#agent-root .sp-progress-foot{margin-top:9px;}}',
    /* plan */
    '#agent-root .sp-plan-body{flex:1;min-height:0;display:flex;flex-direction:column;}',
    '#agent-root .sp-plan-head{flex:none;display:flex;align-items:flex-start;gap:16px;padding:14px 24px 11px;}',
    '#agent-root .sp-plan-head h1{margin:0;font-family:var(--sp-font-display,var(--sp-font));font-size:22px;font-weight:640;letter-spacing:.008em;line-height:1.32;color:var(--sp-text);overflow-wrap:anywhere;}',
    '#agent-root .sp-plan-meta{display:flex;align-items:center;gap:7px;margin-top:7px;flex-wrap:wrap;}',
    '#agent-root .sp-plan-meta .ag-badge{height:23px;font-size:11.5px;padding:0 9px;}',
    '#agent-root .sp-plan-head-right{margin-left:auto;flex:none;display:flex;flex-direction:column;align-items:flex-end;gap:7px;}',
    '#agent-root .version-seg{display:inline-flex;padding:2px;gap:2px;border-radius:10px;border:1px solid var(--sp-line);background:rgba(0,0,0,.16);}',
    '#agent-root .ag-vbtn{height:26px;padding:0 10px;border-radius:8px;border:0;background:transparent;font:inherit;font-size:11.5px;color:var(--sp-muted);cursor:pointer;}',
    '#agent-root .ag-vbtn.on{background:var(--sp-surface-active);color:var(--sp-accent-hi);box-shadow:inset 0 0 0 1px var(--sp-accent-line);}',
    '#agent-root .sp-plan-grid{flex:1;min-height:0;display:grid;grid-template-columns:minmax(0,1fr) 288px;gap:16px;padding:0 24px;}',
    '#agent-root .sp-plan-main{min-width:0;min-height:0;overflow-y:auto;padding-bottom:4px;display:flex;flex-direction:column;gap:8px;}',
    '#agent-root .sp-plan-main.is-revising{opacity:.55;pointer-events:none;}',
    '#agent-root .sp-plan-progress{height:2px;border-radius:2px;background:rgba(196,212,224,.08);overflow:hidden;margin-bottom:2px;}',
    '#agent-root .sp-plan-progress i{display:block;width:38%;height:100%;background:linear-gradient(90deg,transparent,var(--sp-accent),transparent);animation:spLine 3.2s ease-in-out infinite;}',
    '#agent-root .sp-hist-banner{display:flex;align-items:center;gap:8px;padding:7px 11px;border-radius:10px;border:1px solid var(--sp-line-strong);background:rgba(255,255,255,.025);font-size:12px;color:var(--sp-text-soft);}',
    '#agent-root .sp-diff-banner{flex:none;display:flex;align-items:center;gap:10px;padding:8px 12px;border-radius:11px;border:1px solid var(--sp-diff-mod-line);background:var(--sp-diff-mod-soft);min-width:0;}',
    '#agent-root .sp-diff-banner>.ic{width:15px;height:15px;color:var(--sp-diff-mod);flex:none;}',
    '#agent-root .sp-diff-banner .txt{font-size:12px;color:var(--sp-text-soft);min-width:0;flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;}',
    '#agent-root .sp-diff-banner .txt b{color:var(--sp-text);font-weight:500;}',
    '#agent-root .sp-diff-counts{margin-left:auto;display:flex;align-items:center;gap:5px;flex:none;flex-wrap:wrap;justify-content:flex-end;}',
    '#agent-root .sp-dc{display:inline-flex;align-items:center;gap:4px;height:22px;padding:0 7px;border-radius:999px;font-size:11px;border:1px solid transparent;white-space:nowrap;}',
    '#agent-root .sp-dc.kept{color:var(--sp-diff-kept);background:var(--sp-diff-kept-soft);border-color:var(--sp-diff-kept-line);}',
    '#agent-root .sp-dc.mod{color:var(--sp-diff-mod);background:var(--sp-diff-mod-soft);border-color:var(--sp-diff-mod-line);}',
    '#agent-root .sp-dc.added{color:var(--sp-diff-added);background:var(--sp-diff-added-soft);border-color:var(--sp-diff-added-line);}',
    '#agent-root .sp-dc.removed{color:var(--sp-diff-removed);background:var(--sp-diff-removed-soft);border-color:var(--sp-diff-removed-line);}',
    '#agent-root .sp-dc b{font-weight:650;}',
    '#agent-root .sp-plan-stage{border-radius:13px;border:1px solid var(--sp-line);background:rgba(255,255,255,.014);padding:10px 12px;display:flex;flex-direction:column;gap:8px;}',
    '#agent-root .sp-stage-head{font-size:11.5px;letter-spacing:.04em;color:var(--sp-muted);display:flex;align-items:center;gap:6px;flex-wrap:wrap;}',
    '#agent-root .sp-stage-head b{color:var(--sp-text-soft);font-weight:500;}',
    '#agent-root .sp-unit{position:relative;border-radius:12px;border:1px solid var(--sp-line);background:rgba(255,255,255,.018);padding:9px 13px 10px;}',
    '#agent-root .sp-unit.mod{border-color:var(--sp-diff-mod-line);background:linear-gradient(180deg,var(--sp-diff-mod-soft),rgba(255,255,255,.012));}',
    '#agent-root .sp-unit.added{border-color:var(--sp-diff-added-line);background:linear-gradient(180deg,var(--sp-diff-added-soft),rgba(255,255,255,.012));}',
    '#agent-root .sp-unit.kept{border-color:var(--sp-diff-kept-line);}',
    '#agent-root .sp-unit-top{display:flex;align-items:center;gap:8px;min-width:0;}',
    '#agent-root .sp-unum{font-family:var(--sp-mono,"Cascadia Mono","Consolas",monospace);font-size:11px;color:var(--sp-muted);flex:none;letter-spacing:.04em;}',
    '#agent-root .sp-utitle{font-size:13.5px;font-weight:600;color:var(--sp-text);line-height:1.4;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;min-width:0;}',
    '#agent-root .sp-utag{margin-left:auto;flex:none;display:inline-flex;align-items:center;gap:4px;height:20px;padding:0 7px;border-radius:999px;font-size:10.5px;font-weight:500;letter-spacing:.02em;white-space:nowrap;border:1px solid var(--sp-line);color:var(--sp-muted);background:rgba(255,255,255,.03);}',
    '#agent-root .sp-utag.kept{color:var(--sp-diff-kept);border-color:var(--sp-diff-kept-line);background:var(--sp-diff-kept-soft);}',
    '#agent-root .sp-utag.mod{color:var(--sp-diff-mod);border-color:var(--sp-diff-mod-line);background:var(--sp-diff-mod-soft);}',
    '#agent-root .sp-utag.added{color:var(--sp-diff-added);border-color:var(--sp-diff-added-line);background:var(--sp-diff-added-soft);}',
    '#agent-root .sp-utag.removed{color:var(--sp-diff-removed);border-color:var(--sp-diff-removed-line);background:var(--sp-diff-removed-soft);}',
    '#agent-root .sp-udesc{margin-top:3px;font-size:12px;line-height:1.5;color:var(--sp-muted);overflow-wrap:anywhere;}',
    '#agent-root .sp-udesc b{color:var(--sp-text-soft);font-weight:500;}',
    '#agent-root .sp-uchange{margin-top:4px;display:flex;align-items:center;gap:5px;font-size:11.5px;line-height:1.45;color:var(--sp-diff-mod);}',
    '#agent-root .sp-uchange .ic{width:12px;height:12px;flex:none;}',
    '#agent-root .sp-umeta{display:flex;gap:8px;flex-wrap:wrap;margin-top:4px;font-size:11px;color:var(--sp-faint);}',
    '#agent-root .sp-unit-removed{border-radius:12px;border:1px dashed var(--sp-diff-removed-line);background:var(--sp-diff-removed-soft);padding:7px 13px;display:flex;align-items:center;gap:9px;flex-wrap:wrap;}',
    '#agent-root .sp-removed-title{font-size:12px;color:#A89293;text-decoration:line-through;text-decoration-color:rgba(224,122,122,.55);}',
    '#agent-root .sp-removed-note{margin-left:auto;font-size:11px;color:var(--sp-muted);}',
    '#agent-root .sp-plan-rail{min-height:0;overflow-y:auto;display:flex;flex-direction:column;gap:10px;padding-bottom:4px;}',
    '#agent-root .sp-rail-card{border-radius:13px;border:1px solid var(--sp-line);background:rgba(255,255,255,.02);padding:12px 13px;}',
    '#agent-root .sp-rail-title{font-size:11.5px;font-weight:600;letter-spacing:.05em;color:var(--sp-muted);margin-bottom:7px;display:flex;align-items:center;gap:6px;}',
    '#agent-root .sp-rail-title .ic{width:13px;height:13px;color:var(--sp-accent);}',
    '#agent-root .sp-rail-p{font-size:12px;line-height:1.65;color:var(--sp-text-soft);overflow-wrap:anywhere;max-height:132px;overflow-y:auto;}',
    '#agent-root .sp-src-list{margin-top:8px;display:flex;flex-direction:column;gap:5px;}',
    '#agent-root .sp-src{display:flex;align-items:flex-start;gap:6px;font-size:11.5px;color:var(--sp-muted);line-height:1.5;min-width:0;}',
    '#agent-root .sp-src .ic{width:11px;height:11px;flex:none;color:var(--sp-faint);margin-top:2px;}',
    '#agent-root .sp-src .sbody{min-width:0;overflow:hidden;}',
    '#agent-root .sp-src b{color:var(--sp-text-soft);font-weight:500;display:block;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;}',
    '#agent-root .sp-src .surl{display:block;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:var(--sp-faint);font-size:10.5px;}',
    '#agent-root .sp-conductor-note{font-size:12px;line-height:1.65;color:var(--sp-text-soft);border-left:2px solid var(--sp-accent-line);padding-left:9px;white-space:pre-wrap;overflow-wrap:anywhere;max-height:160px;overflow-y:auto;}',
    '#agent-root .sp-hist-line{display:flex;align-items:center;justify-content:space-between;font-size:11.5px;color:var(--sp-muted);padding:4px 0;}',
    '#agent-root .sp-hist-line.now{color:var(--sp-accent);}',
    '#agent-root .sp-plan-dock{flex:none;border-top:1px solid var(--sp-line-soft);padding:9px 24px 11px;display:flex;flex-direction:column;gap:7px;background:linear-gradient(180deg,rgba(255,255,255,.012),transparent);}',
    '#agent-root .sp-dock-row{display:flex;align-items:center;gap:8px;min-width:0;}',
    '#agent-root .sp-fb-input{flex:1;min-width:0;height:38px;border-radius:10px;border:1px solid var(--sp-line-strong);background:rgba(6,10,14,.38);display:flex;align-items:center;gap:8px;padding:0 11px;}',
    '#agent-root .sp-fb-input .ic{width:15px;height:15px;color:var(--sp-faint);flex:none;}',
    '#agent-root .sp-fb-input input{flex:1;min-width:0;border:0;outline:none;background:transparent;color:var(--sp-text);font-size:12.5px;height:100%;}',
    '#agent-root .sp-fb-input input::placeholder{color:var(--sp-muted);}',
    '#agent-root .sp-dock-chips{display:flex;align-items:center;gap:6px;min-width:0;overflow:hidden;}',
    '#agent-root .sp-dock-chips .lbl{font-size:11px;color:var(--sp-faint);margin-right:2px;white-space:nowrap;}',
    '#agent-root .fchip{height:25px;padding:0 9px;border-radius:999px;border:1px solid var(--sp-line);background:rgba(255,255,255,.02);font-size:11.5px;color:var(--sp-text-soft);white-space:nowrap;cursor:pointer;}',
    '#agent-root .fchip:hover{border-color:var(--sp-accent-line);color:var(--sp-accent-hi);}',
    '#agent-root .sp-dock-note{margin-left:auto;font-size:11px;color:var(--sp-faint);white-space:nowrap;}',
    '@media (max-width:1000px){#agent-root .sp-plan-head{padding:11px 20px 9px;gap:10px;}#agent-root .sp-plan-head h1{font-size:20px;}#agent-root .sp-plan-grid{grid-template-columns:minmax(0,1fr);padding:0 20px;gap:0;}#agent-root .sp-plan-rail{display:none;}#agent-root .sp-plan-dock{padding:8px 20px 10px;}#agent-root .sp-dock-note{display:none;}#agent-root .sp-unit{padding:7px 11px 8px;}}',
    /* step shell + paper artboard */
    '#agent-root .sp-lesson-shell{flex:1;min-height:0;display:flex;flex-direction:column;padding:10px 14px 10px;gap:8px;}',
    '#agent-root .sp-shell-bar{height:40px;flex:none;display:flex;align-items:center;gap:8px;padding:0 2px;min-width:0;}',
    '#agent-root .sp-seg{display:inline-flex;padding:2px;gap:2px;border-radius:10px;border:1px solid var(--sp-line);background:rgba(0,0,0,.16);flex:none;}',
    '#agent-root .sp-seg button{height:26px;padding:0 10px;border-radius:8px;border:0;background:transparent;font:inherit;font-size:12px;color:var(--sp-muted);cursor:pointer;}',
    '#agent-root .sp-seg button.on{background:var(--sp-surface-active);color:var(--sp-accent-hi);box-shadow:inset 0 0 0 1px var(--sp-accent-line);}',
    '#agent-root .sp-shell-btn{display:inline-flex;align-items:center;gap:6px;height:32px;padding:0 10px;border-radius:9px;border:1px solid transparent;background:none;font:inherit;font-size:12.5px;color:var(--sp-text-soft);white-space:nowrap;cursor:pointer;}',
    '#agent-root .sp-shell-btn:hover{background:var(--sp-surface-hover);border-color:var(--sp-line);color:var(--sp-text);}',
    '#agent-root .sp-shell-btn .ic{width:15px;height:15px;color:var(--sp-muted);}',
    '#agent-root .sp-shell-btn.soft{background:var(--sp-accent-soft);border-color:var(--sp-line);}',
    '#agent-root .sp-shell-btn .count{font-size:11px;color:var(--sp-muted);margin-left:1px;}',
    '#agent-root .sp-tool-group{display:inline-flex;align-items:center;gap:4px;flex:none;}',
    '#agent-root .sp-step-progress{display:inline-flex;align-items:center;gap:8px;font-size:12px;color:var(--sp-muted);white-space:nowrap;}',
    '#agent-root .sp-ticks{display:inline-flex;gap:3px;}',
    '#agent-root .sp-ticks i{width:14px;height:3px;border-radius:2px;background:rgba(196,212,224,.16);display:block;}',
    '#agent-root .sp-ticks i.done{background:var(--sp-accent);opacity:.85;}',
    '#agent-root .sp-ticks i.now{background:rgba(156,198,210,.25);box-shadow:inset 0 0 0 1px var(--sp-accent);}',
    '#agent-root .sp-artboard{flex:1;min-height:0;position:relative;border-radius:18px;border:1px solid rgba(255,255,255,.5);background:radial-gradient(120% 90% at 92% -10%,rgba(255,255,255,.55),transparent 55%),radial-gradient(90% 80% at 0% 105%,rgba(199,163,119,.22),transparent 60%),linear-gradient(160deg,#F4EDE0 0%,#EFE6D5 52%,#E7DAC5 100%);box-shadow:var(--sp-shadow-paper,0 18px 48px rgba(0,0,0,.30),0 2px 0 rgba(255,255,255,.18) inset);overflow:hidden;color:var(--sp-paper-ink);display:flex;flex-direction:column;}',
    '#agent-root .sp-artboard::before{content:"";position:absolute;inset:0;background-image:radial-gradient(rgba(73,54,32,.045) .7px,transparent .7px);background-size:5px 5px;opacity:.55;pointer-events:none;z-index:0;}',
    '#agent-root #agent-frame{position:absolute;inset:0;width:100%;height:100%;border:0;background:transparent;display:block;z-index:1;}',
    '#agent-root .ag-overlay{position:absolute;inset:0;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:10px;color:var(--sp-paper-soft);font-size:13px;background:rgba(240,232,218,.86);z-index:5;backdrop-filter:blur(2px);}',
    '#agent-root .ag-overlay[hidden]{display:none;}',
    '#agent-root .sp-loading-line{position:absolute;left:0;right:0;top:0;height:2px;background:rgba(73,54,32,.08);overflow:hidden;}',
    '#agent-root .sp-loading-line i{display:block;width:38%;height:100%;background:linear-gradient(90deg,transparent,#2E6F84 35%,#4A8FA3 65%,transparent);animation:spLine 3.2s ease-in-out infinite;}',
    '#agent-root .sp-loading-text{font-size:13px;color:var(--sp-paper-muted);}',
    '#agent-root .sp-statusbar{height:26px;flex:none;display:flex;align-items:center;justify-content:space-between;gap:12px;padding:0 4px;font-size:11.5px;color:var(--sp-muted);min-width:0;}',
    '#agent-root .sp-statusleft{display:inline-flex;align-items:center;gap:6px;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;}',
    '#agent-root .sp-statusright{display:inline-flex;align-items:center;gap:10px;flex:none;font-size:11px;color:var(--sp-faint);}',
    '#agent-root .ag-dot{width:7px;height:7px;border-radius:50%;background:var(--sp-muted);display:inline-block;flex:none;}',
    '#agent-root .ag-dot.ready{background:var(--sp-pass);box-shadow:0 0 0 3px rgba(143,199,168,.12);}',
    '#agent-root .ag-dot.warn{background:var(--sp-warn);box-shadow:0 0 0 3px rgba(232,161,93,.12);}',
    '#agent-root .sp-hint-panel{position:absolute;top:12px;right:12px;width:min(300px,calc(100% - 24px));z-index:8;border-radius:14px;padding:12px 13px;background:rgba(255,252,245,.96);border:1px solid var(--sp-paper-line-strong);box-shadow:0 16px 40px rgba(73,54,32,.24);font-size:13px;color:var(--sp-paper-ink);}',
    '#agent-root .sp-hint-panel[hidden]{display:none;}',
    '#agent-root .ag-hint-head{display:flex;justify-content:space-between;align-items:center;gap:8px;margin-bottom:6px;color:var(--sp-paper-muted);font-size:11.5px;letter-spacing:.04em;font-weight:600;}',
    '#agent-root .ag-hint-list{margin:0;padding-left:18px;display:flex;flex-direction:column;gap:5px;font-size:13px;line-height:1.6;color:var(--sp-paper-soft);}',
    '#agent-root .ag-hint-foot{display:flex;justify-content:space-between;align-items:center;margin-top:9px;font-size:11.5px;color:var(--sp-paper-muted);gap:8px;}',
    '#agent-root .sp-hint-panel .ag-btn{color:var(--sp-paper-soft);border-color:var(--sp-paper-line-strong);}',
    '#agent-root .sp-hint-panel .ag-btn:hover{border-color:#2E6F84;color:#2E6F84;background:rgba(46,111,132,.08);}',
    /* host fallback feedback card (same visual contract as in-page card) */
    '#agent-root .ag-fb-fallback{position:absolute;left:16px;right:16px;bottom:16px;z-index:9;}',
    '#agent-root .ag-fb-fallback[hidden]{display:none;}',
    '#agent-root .sp-fb-card{border-radius:14px;padding:13px 15px 12px;border:1px solid var(--sp-paper-line);background:rgba(255,252,245,.94);box-shadow:0 8px 22px rgba(73,54,32,.14);animation:spFbIn .28s var(--sp-ease-out,cubic-bezier(.16,1,.3,1)) both;}',
    '@keyframes spFbIn{from{opacity:0;transform:translateY(6px);}to{opacity:1;transform:none;}}',
    '#agent-root .sp-fb-card.wrong{border-color:rgba(149,88,19,.34);background:linear-gradient(180deg,rgba(255,246,233,.95),rgba(255,251,243,.86));}',
    '#agent-root .sp-fb-card.correct{border-color:rgba(47,110,82,.34);background:linear-gradient(180deg,rgba(240,249,243,.95),rgba(250,253,250,.86));}',
    '#agent-root .sp-fb-head{display:flex;align-items:center;gap:9px;margin-bottom:6px;}',
    '#agent-root .sp-fb-badge{width:26px;height:26px;border-radius:50%;display:inline-flex;align-items:center;justify-content:center;flex:none;}',
    '#agent-root .sp-fb-badge .ic{width:15px;height:15px;stroke-width:2;}',
    '#agent-root .sp-fb-card.wrong .sp-fb-badge{background:rgba(149,88,19,.12);color:var(--sp-warn-ink);}',
    '#agent-root .sp-fb-card.correct .sp-fb-badge{background:rgba(47,110,82,.12);color:var(--sp-pass-ink);}',
    '#agent-root .sp-fb-verdict{font-size:14.5px;font-weight:650;color:var(--sp-paper-ink);}',
    '#agent-root .sp-fb-tag{margin-left:auto;font-size:12px;color:var(--sp-paper-muted);white-space:nowrap;}',
    '#agent-root .sp-fb-card.wrong .sp-fb-tag{color:var(--sp-warn-ink);}',
    '#agent-root .sp-fb-card.correct .sp-fb-tag{color:var(--sp-pass-ink);}',
    '#agent-root .sp-fb-attr{font-size:12px;color:var(--sp-paper-muted);margin-bottom:5px;}',
    '#agent-root .sp-fb-attr b{color:var(--sp-paper-soft);font-weight:600;}',
    '#agent-root .sp-fb-body{font-size:13.5px;line-height:1.65;color:var(--sp-paper-soft);overflow-wrap:anywhere;}',
    '#agent-root .sp-fb-next{margin-top:6px;font-size:12px;color:var(--sp-paper-muted);}',
    '#agent-root .sp-fb-actions{display:flex;align-items:center;gap:8px;margin-top:10px;flex-wrap:wrap;}',
    '#agent-root .pg-btn{display:inline-flex;align-items:center;justify-content:center;gap:6px;height:36px;padding:0 13px;border-radius:10px;border:1px solid rgba(73,54,32,.24);background:rgba(255,252,245,.65);color:var(--sp-paper-ink);font:inherit;font-size:12.5px;font-weight:500;white-space:nowrap;cursor:pointer;}',
    '#agent-root .pg-btn:hover{border-color:#2E6F84;color:#2E6F84;}',
    '#agent-root .pg-btn.primary{background:#1F2A30;border-color:transparent;color:#F5F7F8;box-shadow:0 6px 16px rgba(31,42,48,.22);}',
    '#agent-root .pg-btn.primary:hover{background:#2A3A42;}',
    '#agent-root .pg-btn.ghost{border-color:transparent;background:transparent;color:var(--sp-paper-muted);}',
    '#agent-root .pg-btn .ic{width:15px;height:15px;}',
    '#agent-root .pg-btn:disabled{opacity:.45;cursor:not-allowed;}',
    /* host fallback full page (paper) */
    '#agent-root .ag-host-fallback{position:absolute;inset:0;overflow:auto;padding:24px 26px;background:linear-gradient(160deg,#F4EDE0 0%,#EFE6D5 52%,#E7DAC5 100%);color:var(--sp-paper-ink);z-index:10;}',
    '#agent-root .ag-host-fallback[hidden]{display:none;}',
    '#agent-root .ag-host-fallback h2{margin:6px 0 6px;font-size:20px;font-weight:640;color:var(--sp-paper-ink);}',
    '#agent-root .ag-host-fallback textarea{width:100%;min-height:78px;background:rgba(255,252,245,.8);color:var(--sp-paper-ink);border:1px solid var(--sp-paper-line-strong);border-radius:10px;padding:9px 11px;font:inherit;font-size:14px;margin-top:8px;}',
    '#agent-root .ag-host-fallback .ag-fb-card{border:1px solid var(--sp-paper-line);border-radius:12px;padding:12px 14px;background:rgba(255,252,245,.62);font-size:13.5px;line-height:1.65;margin-top:9px;color:var(--sp-paper-soft);}',
    '#agent-root .ag-host-fallback .ag-fb-note{color:var(--sp-warn-ink);font-size:12px;}',
    '#agent-root .ag-host-fallback .ag-btn{color:var(--sp-paper-ink);border-color:var(--sp-paper-line-strong);}',
    '#agent-root .ag-host-fallback .ag-btn:hover{border-color:#2E6F84;color:#2E6F84;background:rgba(46,111,132,.08);}',
    '#agent-root .ag-host-fallback .ag-btn.primary{background:#1F2A30;border-color:transparent;color:#F5F7F8;}',
    '#agent-root .ag-host-fallback .ag-note{color:var(--sp-paper-muted);}',
    /* review drawer (paper, right slide) */
    '#agent-root .ag-review-panel{position:absolute;right:10px;top:10px;bottom:10px;width:min(320px,86%);overflow-y:auto;padding:14px 16px;border-radius:16px;border:1px solid var(--sp-paper-line-strong);background:rgba(255,253,248,.97);box-shadow:0 16px 44px rgba(73,54,32,.26);font-size:13px;line-height:1.65;color:var(--sp-paper-soft);z-index:9;}',
    '#agent-root .ag-review-panel[hidden]{display:none;}',
    '#agent-root .ag-review-panel .ag-kicker{color:var(--sp-paper-muted);margin-bottom:6px;display:flex;align-items:center;justify-content:space-between;gap:8px;}',
    '#agent-root .ag-kicker{font-size:11px;letter-spacing:.06em;text-transform:uppercase;color:var(--sp-paper-muted);}',
    /* local revision sheet */
    '#agent-root .sp-rev-scrim{position:absolute;inset:0;z-index:7;background:linear-gradient(180deg,rgba(240,232,218,.06) 0%,rgba(52,42,28,.16) 100%);}',
    '#agent-root .sp-rev-scrim[hidden]{display:none;}',
    '#agent-root .sp-rev-sheet{position:absolute;left:50%;bottom:16px;transform:translateX(-50%);width:min(720px,calc(100% - 32px));z-index:8;border-radius:16px;border:1px solid rgba(73,54,32,.26);background:rgba(255,253,248,.96);box-shadow:0 16px 40px rgba(73,54,32,.24);padding:13px 16px 11px;display:flex;flex-direction:column;gap:8px;color:var(--sp-paper-ink);}',
    '#agent-root .sp-rev-sheet[hidden]{display:none;}',
    '#agent-root .sp-rev-head{display:flex;align-items:center;gap:8px;}',
    '#agent-root .sp-rev-head .title{font-size:13.5px;font-weight:650;color:var(--sp-paper-ink);display:flex;align-items:center;gap:7px;}',
    '#agent-root .sp-rev-head .title .ic{width:16px;height:16px;color:var(--sp-paper-muted);}',
    '#agent-root .sp-rev-keep{margin-left:auto;font-size:11px;color:var(--sp-paper-muted);display:inline-flex;align-items:center;gap:5px;white-space:nowrap;}',
    '#agent-root .sp-rev-keep .ic{width:12px;height:12px;}',
    '#agent-root .sp-rev-chips{display:flex;gap:6px;flex-wrap:wrap;}',
    '#agent-root .rev-chip{height:29px;padding:0 11px;border-radius:999px;border:1px solid rgba(73,54,32,.20);background:rgba(255,255,255,.55);font:inherit;font-size:12.5px;color:var(--sp-paper-soft);display:inline-flex;align-items:center;cursor:pointer;}',
    '#agent-root .rev-chip.on{background:#1F2A30;color:#F5F7F8;border-color:transparent;box-shadow:0 4px 10px rgba(31,42,48,.2);}',
    '#agent-root .sp-rev-input-row{display:flex;gap:8px;align-items:center;}',
    '#agent-root .sp-rev-input{flex:1;min-width:0;height:38px;border-radius:10px;border:1px solid rgba(46,111,132,.55);background:#FFFEFA;padding:0 12px;font-size:12.5px;color:var(--sp-paper-ink);outline:none;box-shadow:0 0 0 3px rgba(46,111,132,.12);}',
    '#agent-root .sp-rev-note{font-size:11.5px;color:var(--sp-paper-muted);display:flex;align-items:center;gap:5px;}',
    '#agent-root .sp-rev-busy{display:flex;flex-direction:column;gap:8px;}',
    '#agent-root .sp-rev-busy .line{height:2px;border-radius:2px;background:rgba(73,54,32,.10);overflow:hidden;}',
    '#agent-root .sp-rev-busy .line i{display:block;width:38%;height:100%;background:linear-gradient(90deg,transparent,#2E6F84,transparent);animation:spLine 3.2s ease-in-out infinite;}',
    '#agent-root .sp-rev-error{font-size:12px;color:var(--sp-danger-ink);line-height:1.55;}',
    '@media (max-width:1000px){#agent-root .sp-rev-sheet{bottom:10px;width:calc(100% - 20px);padding:11px 12px 9px;}#agent-root .sp-rev-keep{display:none;}#agent-root .sp-shell-bar{gap:4px;}#agent-root .sp-seg button{padding:0 7px;}#agent-root .sp-shell-btn{padding:0 7px;font-size:12px;}}',
    /* toast */
    '#agent-root .sp-toast{position:absolute;left:50%;bottom:22px;transform:translateX(-50%);z-index:20;padding:8px 14px;border-radius:999px;border:1px solid var(--sp-line-strong);background:rgba(16,22,29,.92);color:var(--sp-text-soft);font-size:12px;box-shadow:var(--sp-shadow-pop,0 16px 44px rgba(0,0,0,.46));white-space:nowrap;opacity:0;pointer-events:none;transition:opacity .18s ease;}',
    '#agent-root .sp-toast.show{opacity:1;}',
    /* offline / direction / states */
    '#agent-root .sp-offline-body{flex:1;min-height:0;display:flex;flex-direction:column;padding:14px 24px 16px;gap:12px;overflow-y:auto;}',
    '#agent-root .sp-off-banner{flex:none;display:flex;align-items:center;gap:12px;padding:12px 14px;border-radius:13px;border:1px solid var(--sp-warn-line);background:linear-gradient(180deg,var(--sp-warn-soft),rgba(255,255,255,.012));}',
    '#agent-root .sp-off-banner .bi{width:34px;height:34px;border-radius:10px;background:rgba(232,161,93,.14);color:var(--sp-warn);display:grid;place-items:center;flex:none;}',
    '#agent-root .sp-off-banner .bi .ic{width:18px;height:18px;}',
    '#agent-root .sp-off-banner .bt{min-width:0;flex:1;}',
    '#agent-root .sp-off-banner .bt b{display:block;font-size:13px;font-weight:600;color:var(--sp-text);line-height:1.45;}',
    '#agent-root .sp-off-banner .bt span{display:block;font-size:11.5px;color:var(--sp-muted);line-height:1.55;margin-top:2px;}',
    '#agent-root .sp-off-banner .ba{display:flex;align-items:center;gap:8px;flex:none;flex-wrap:wrap;justify-content:flex-end;}',
    '#agent-root .sp-off-main{flex:1;min-height:0;display:flex;align-items:center;justify-content:center;}',
    '#agent-root .sp-off-card{width:100%;max-width:620px;border-radius:16px;border:1px solid var(--sp-line);background:rgba(255,255,255,.022);padding:18px 20px;display:flex;flex-direction:column;gap:10px;}',
    '#agent-root .sp-off-card h2{margin:0;font-family:var(--sp-font-display,var(--sp-font));font-size:19px;font-weight:640;line-height:1.4;color:var(--sp-text);}',
    '#agent-root .sp-off-card p{margin:0;font-size:12.5px;line-height:1.68;color:var(--sp-muted);}',
    '#agent-root .sp-center-body{flex:1;min-height:0;display:flex;align-items:center;justify-content:center;padding:22px 26px;overflow-y:auto;}',
    '#agent-root .sp-state-card{width:100%;max-width:660px;border-radius:15px;border:1px solid var(--sp-line);background:rgba(255,255,255,.02);padding:16px 18px;display:flex;flex-direction:column;gap:9px;}',
    '#agent-root .sp-state-card.warn{border-color:rgba(232,161,93,.28);background:linear-gradient(180deg,rgba(232,161,93,.065),rgba(255,255,255,.012));}',
    '#agent-root .sp-state-card.pass{border-color:var(--sp-pass-line);background:linear-gradient(180deg,var(--sp-pass-soft),rgba(255,255,255,.012));}',
    '#agent-root .sp-state-card.info{border-color:rgba(156,198,210,.26);background:linear-gradient(180deg,rgba(156,198,210,.065),rgba(255,255,255,.012));}',
    '#agent-root .sp-state-head{display:flex;align-items:center;gap:10px;}',
    '#agent-root .sp-state-ic{width:34px;height:34px;border-radius:10px;display:grid;place-items:center;flex:none;background:rgba(196,212,224,.07);color:var(--sp-text-soft);}',
    '#agent-root .sp-state-ic .ic{width:18px;height:18px;}',
    '#agent-root .sp-state-card.warn .sp-state-ic{background:var(--sp-warn-soft);color:var(--sp-warn);}',
    '#agent-root .sp-state-card.pass .sp-state-ic{background:var(--sp-pass-soft);color:var(--sp-pass);}',
    '#agent-root .sp-state-card.info .sp-state-ic{background:var(--sp-accent-soft);color:var(--sp-accent);}',
    '#agent-root .sp-state-card h1{margin:0;font-family:var(--sp-font-display,var(--sp-font));font-size:18px;font-weight:640;line-height:1.35;color:var(--sp-text);}',
    '#agent-root .sp-state-card p{margin:0;font-size:13px;line-height:1.68;color:var(--sp-muted);overflow-wrap:anywhere;}',
    '#agent-root .sp-state-card .ag-actions{display:flex;align-items:center;gap:8px;flex-wrap:wrap;margin-top:4px;}',
    '#agent-root .ag-title{margin:0;font-family:var(--sp-font-display,var(--sp-font));font-size:20px;font-weight:640;line-height:1.35;color:var(--sp-text);}',
    '#agent-root .ag-card{border:1px solid var(--sp-line);border-radius:14px;background:rgba(255,255,255,.02);padding:13px 15px;}',
    '#agent-root .ag-card.soft{background:rgba(255,255,255,.014);}',
    '#agent-root .ag-plan-body{padding:16px 24px 20px;display:grid;gap:14px;overflow-y:auto;}',
    '#agent-root .ag-dir-items{display:flex;flex-direction:column;gap:5px;margin-top:8px;font-size:12.5px;color:var(--sp-muted);}',
    '#agent-root .ag-dir-item{display:flex;gap:7px;align-items:flex-start;}',
    '#agent-root .ag-dir-item .mk{color:var(--sp-accent);font-family:var(--sp-mono);flex:none;}',
    '#agent-root .ag-dir-item.done .mk{color:var(--sp-pass);}',
    '#agent-root .ag-done{padding:16px 24px 20px;display:grid;gap:12px;overflow-y:auto;}',
    '#agent-root .ag-items{display:grid;gap:5px;}',
    '#agent-root .ag-item{font-size:13px;display:flex;gap:8px;align-items:flex-start;color:var(--sp-text);}',
    '#agent-root .ag-item .mk{color:var(--sp-accent);font-family:var(--sp-mono);flex:none;}',
    '#agent-root .ag-item.done .mk{color:var(--sp-pass);}',
    '#agent-root .ag-item.skip{color:var(--sp-muted);}'
  ].join('\n');

  function esc(s) {
    return String(s === null || s === undefined ? '' : s).replace(/[&<>"']/g, function (c) {
      return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c];
    });
  }
  function escAttr(s) { return esc(s).replace(/"/g, '&quot;'); }
  function cut(s, n) { s = String(s == null ? '' : s).replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n) + '…' : s; }
  function icon(name, cls) {
    if (window.F && typeof window.F.icon === 'function') return window.F.icon(name, cls);
    return '';
  }
  function calmResearchText(raw) {
    var t = String(raw == null ? '' : raw);
    ['没有抓取到网上的信息', '没有抓取到网络信息', '未抓取到网上的信息', '未抓取到网络信息', '没有抓取到任何网上信息', '联网抓取失败', '网络抓取失败', '抓取失败'].forEach(function (w) { t = t.split(w).join('已基于模型知识整理（未联网检索）'); });
    return t.split('没有抓取到').join('已基于模型知识归纳（未联网检索）');
  }
  function currentStateView() { try { return (A && A.opts && A.opts.state && A.opts.state()) || {}; } catch (e) { return {}; } }
  function brandSvg() { return icon('spark'); }
  function modeBadgeHtml() {
    var st = currentStateView();
    var online = !!(st.has_key && !st.offline);
    if (online) return '<span class="mode-badge online" data-agent-mode="online"><span class="sp-dot"></span>' + esc(st.provider_name || 'DeepSeek') + ' · 在线</span>';
    return '<span class="mode-badge offline" data-agent-mode="offline">离线模式</span>';
  }
  function hideBoardBtn() {
    return '<button type="button" class="sp-iconbtn ag-btn ghost" data-agent-act="hide-board" title="收起课堂（可从桌宠圆点或托盘恢复）" aria-label="收起课堂">' + icon('minus') + '</button>';
  }
  function logBtn() {
    return '<button type="button" class="sp-iconbtn" data-agent-act="open-log" title="学习记录 / 错因本 / 报告" aria-label="学习记录">' + icon('clock') + '</button>';
  }
  function settingsBtn() {
    return '<button type="button" class="sp-iconbtn" data-agent-act="open-providers" title="设置" aria-label="设置">' + icon('settings') + '</button>';
  }
  function topbarHtml(ctxHtml, actionsHtml) {
    return '<header class="ag-topbar"><div class="sp-brand">' + icon('spark') + '<span>Sparky</span></div>'
      + (ctxHtml ? '<div class="sp-ctx">' + ctxHtml + '</div>' : '')
      + '<div class="sp-top-actions">' + (actionsHtml || '') + '</div></header>';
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
      theme: 'paper', lastFeedback: null, ackTimer: null, pendingAttempt: null,
      grading: false, revBusy: false, busy: false, inlineProgress: null,
      review: null, reviewOpen: false, reviewBusy: false,
      hostFallback: null, repairAttempts: 0, currentStepOpts: null,
      phaseListenerBound: false, toast: '', toastTimer: null, errorRetry: null, flowGen: 0,
      entryText: '', direction: '', resumeFallback: null,
      planBusy: false, planError: '', planFeedbackText: '',
      revSheet: null, stepSizeMode: 'standard', progressTimer: null, progressStarted: 0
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
    A.revSheet = null;
    if (A.opts.setAgentMode) A.opts.setAgentMode(false);
    if (A.root) A.root.hidden = true;
    if (A.opts.activateRoot) A.opts.activateRoot(false);
  }
  function clearTimers() {
    if (A.readyTimer) { clearTimeout(A.readyTimer); A.readyTimer = null; }
    if (A.ackTimer) { clearTimeout(A.ackTimer); A.ackTimer = null; }
    if (A.toastTimer) { clearTimeout(A.toastTimer); A.toastTimer = null; }
    if (A.progressTimer) { clearInterval(A.progressTimer); A.progressTimer = null; }
  }
  function runToast(msg, ms) {
    A.toast = msg || '';
    var el = A.root ? A.root.querySelector('#ag-toast') : null;
    if (!el) return;
    el.textContent = A.toast;
    el.classList.toggle('show', !!A.toast);
    if (A.toastTimer) clearTimeout(A.toastTimer);
    if (A.toast) {
      A.toastTimer = setTimeout(function () {
        var e2 = A.root && A.root.querySelector('#ag-toast');
        if (e2) e2.classList.remove('show');
      }, ms || 3000);
    }
  }
  function toast(msg) { runToast(msg, 2400); }

  function setRootHtml(html) {
    activate();
    A.root.innerHTML = html + '<div class="sp-toast" id="ag-toast" role="status" aria-live="polite"></div>';
    A.root.hidden = false;
    fit();
  }
  function viewShellSize() {
    var vw = window.innerWidth || 1280, vh = window.innerHeight || 800;
    var sizes = { entry: [1040, 620], progress: [920, 636], plan: [1180, 688], step: [1240, 700], offline: [980, 636], direction: [1040, 620], cancelled: [1120, 660], error: [1120, 660], done: [1120, 660] };
    var s = sizes[A.view] || [1120, 660];
    var w = s[0], h = s[1];
    if (A.view === 'step') {
      var m = A.stepSizeMode || 'standard';
      if (m === 'compact') w = 780;
      else if (m === 'fullscreen') { w = Math.min(1600, vw); h = Math.min(960, vh); }
    }
    if (vw <= 1000) h = Math.min(h, 588);
    return { w: w, h: h };
  }
  function fit() {
    if (!A || !A.active) return;
    var s = viewShellSize();
    // Window includes 52px transparent shadow/safe margin around the shell.
    var w = s.w + 52, h = s.h + 52;
    try { safeCall('resize_board', { w: w, h: h }).catch(function () {}); } catch (e) {}
  }

  // ---------------------------------------------------------------- single-track home views
  function renderEntry() {
    clearTimers();
    A.view = 'entry';
    A.error = null; A.cancelledInfo = null; A.revSheet = null;
    var st = currentStateView();
    var dirs = Array.isArray(st.directions) ? st.directions : [];
    var activeName = String(st.active || '');
    var activeDir = null;
    for (var i = 0; i < dirs.length; i++) if (dirs[i] && String(dirs[i].name || '') === activeName) activeDir = dirs[i];
    if (!activeDir && dirs.length) activeDir = dirs[0];
    var quick = ['围棋入门', '电路基础', '摄影构图', '吉他和弦', 'Excel 函数'];
    var resumeHtml = '';
    if (activeDir) {
      var doneN = Number(activeDir.done || st.done || 0);
      var totalN = Number(activeDir.total || st.total || 0);
      var title = String(activeDir.name || activeName || '继续上次学习');
      resumeHtml = '<div class="sp-resume-card">'
        + '<div class="sp-resume-top">' + icon('book') + '继续上次学习</div>'
        + '<div class="sp-resume-title">' + esc(st.goal || title) + '</div>'
        + '<div class="sp-resume-meta"><span class="sp-ticks">' + [0, 1, 2, 3].map(function (k) { return '<i class="' + (k < doneN ? 'done' : (k === Math.min(doneN, 3) ? 'now' : '')) + '"></i>'; }).join('') + '</span>'
        + '<span>' + esc(title) + (totalN ? ' · 已完成 ' + doneN + ' / ' + totalN + ' 步' : '') + '</span></div>'
        + '<div class="sp-dock-row"><span class="sp-note">' + esc(st.last_note ? cut(st.last_note, 26) : '继续当前学习进度') + '</span><span class="sp-grow"></span>'
        + '<button type="button" class="ag-btn soft sm" data-agent-act="open-direction">继续学习' + icon('arrow-right') + '</button></div></div>';
    } else {
      resumeHtml = '<div class="sp-resume-card">'
        + '<div class="sp-resume-top">' + icon('spark') + '第一次来？</div>'
        + '<div class="sp-resume-title">从一个 15 分钟的小目标开始</div>'
        + '<div class="sp-resume-meta"><span>说一句想学什么，Sparky 会先排好计划，再一步步做成一页能动手练的课堂。</span></div></div>';
    }
    var recentHtml = '<div class="sp-recent-card"><div class="rt">最近的方向</div>';
    if (dirs.length) {
      dirs.slice(0, 5).forEach(function (d) {
        d = d || {};
        var name = String(d.name || '');
        if (!name) return;
        var on = name === activeName;
        recentHtml += '<button type="button" class="sp-recent-row" data-agent-act="open-direction" data-name="' + escAttr(name) + '">'
          + icon('bookmark') + '<span class="nm">' + esc(name) + '</span>'
          + '<span style="font-size:11px;color:' + (on ? 'var(--sp-accent)' : 'var(--sp-faint)') + '">' + (on ? '学习中' : '已保存') + '</span>'
          + '<span class="time">' + (d.total ? (Number(d.done || 0) + '/' + Number(d.total || 0)) : '') + '</span></button>';
      });
    } else {
      recentHtml += '<div class="sp-note" style="padding:6px 2px">还没有历史方向，先说说你今天想学什么。</div>';
    }
    recentHtml += '</div>';
    var html = '<div class="ag-app" data-agent-view="entry" data-agent-entry><div class="ag-shell">'
      + topbarHtml('<span>今天想学点什么</span><b>' + esc(st.active || '新方向') + '</b>', modeBadgeHtml() + logBtn() + settingsBtn() + hideBoardBtn())
      + '<div class="sp-entry-body"><div class="sp-entry-inner">'
      + '<div class="sp-entry-head"><h1>今天想学点什么？</h1><p>说一句话就行。Sparky 会先梳理知识脉络、排出学习计划，再把每一步做成一页能动手练的课堂。</p></div>'
      + '<div class="sp-composer"><input class="sp-composer-input" data-field="ask" id="agent-entry-input" placeholder="比如：用两周入门围棋，能看懂对局、知道什么时候该吃子" value="' + escAttr(A.entryText || '') + '" spellcheck="false" aria-label="想学什么">'
      + '<div class="sp-composer-foot"><span class="sp-composer-hint">' + icon('spark') + '不用写得很完整，计划出来后可以随时用自然语言改</span>'
      + '<button type="button" class="ag-btn primary" data-agent-act="start-plan">生成学习计划' + icon('arrow-right') + '</button></div></div>'
      + '<div class="sp-quickrow"><span class="lbl">或者试试</span>'
      + quick.map(function (q) { return '<button type="button" class="qchip" data-agent-act="entry-chip" data-text="' + escAttr(q) + '">' + esc(q) + '</button>'; }).join('')
      + '</div>'
      + '<div class="sp-lower-grid">' + resumeHtml + recentHtml + '</div>'
      + '</div></div></div></div>';
    setRootHtml(html);
    var input = A.root.querySelector('#agent-entry-input');
    if (input) { try { input.focus(); } catch (e) {} }
  }

  function renderOffline() {
    clearTimers();
    A.view = 'offline';
    A.error = null; A.cancelledInfo = null; A.revSheet = null;
    var st = currentStateView();
    A.direction = String(st.active || '');
    var html = '<div class="ag-app" data-agent-view="offline" data-agent-offline><div class="ag-shell">'
      + topbarHtml('<span>离线学习</span><b>' + esc(st.active || '离线简化模式') + '</b>', modeBadgeHtml() + '<span class="ag-badge warn">离线简化模式 · 非 Agent</span>' + hideBoardBtn())
      + '<div class="sp-offline-body">'
      + '<div class="sp-off-banner"><span class="bi">' + icon('wifi-off') + '</span><div class="bt"><b>暂时连不上 DeepSeek，已切换到离线简化练习</b>'
      + '<span>你的学习计划与记录都还在本机，不会丢失。离线模式不会调用 Agent、不会生成新课堂，也不会写入错因本；恢复网络后可继续完整互动课堂。</span></div>'
      + '<div class="ba"><button type="button" class="ag-btn soft sm" data-agent-act="reconnect">' + icon('refresh') + '重新连接</button>'
      + '<button type="button" class="ag-btn ghost sm" data-agent-act="open-providers">' + icon('key') + '检查 Key</button></div></div>'
      + '<div class="sp-off-main"><div class="sp-off-card"><span class="ag-badge warn" style="align-self:flex-start">' + icon('wifi-off') + '离线简化模式 · 非 Agent</span>'
      + '<h2>离线模式 · 先把已保存的内容接着用</h2>'
      + '<p>当前没有可用的模型连接。已有的学习计划、历史记录、错因本与报告都保留在本机；配置 API Key（或本地模型端点，如 Ollama）后即可继续完整 Agent 课堂。</p>'
      + '<div class="sp-dock-row" style="flex-wrap:wrap"><button type="button" class="ag-btn primary" data-agent-act="open-providers">' + icon('key') + '配置模型 / 粘贴 API Key</button>'
      + (st.has_direction ? '<button type="button" class="ag-btn" data-agent-act="open-direction">查看当前方向记录</button><button type="button" class="ag-btn" data-agent-act="open-log">学习记录 / 报告</button>' : '')
      + '</div><span class="sp-note">密钥只保存在这台电脑上，不会上传到 Sparky 服务器，也不会写入日志或导出包。</span></div></div>'
      + '</div></div></div>';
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
    A.error = null; A.cancelledInfo = null; A.revSheet = null;
    A.direction = String(st.active || '');
    var online = !!(st.has_key && !st.offline);
    var items = Array.isArray(st.items) ? st.items : [];
    var done = Number(st.done || 0);
    var total = Number(st.total || items.length || 0);
    var itemLines = items.slice(0, 12).map(function (it) {
      it = it || {};
      var s = String(it.state || ' ');
      var mk = s === 'x' ? '✓' : (s === 's' ? '↷' : (s === '·' || s === '*' ? '•' : '○'));
      var cls = s === 'x' ? ' done' : '';
      return '<div class="ag-dir-item' + cls + '"><span class="mk">' + esc(mk) + '</span><span>' + esc(it.text || '') + '</span></div>';
    }).join('');
    var summary = (st.context && st.context.summary) || '该方向的历史记录已保留；在线 Agent 流程不会展示旧版双栏教学画面。';
    var html = '<div class="ag-app" data-agent-view="direction" data-agent-direction><div class="ag-shell">'
      + topbarHtml('<span>旧方向 · 只读 / 迁移</span><b>' + esc(st.active || '') + '</b>', modeBadgeHtml() + '<span class="ag-badge info">旧版记录已保留</span>' + hideBoardBtn())
      + '<div class="ag-plan-body">'
      + '<div class="ag-card"><div class="ag-kicker">旧方向 · 只读记录</div><h1 class="ag-title">' + esc(st.goal || st.active || '旧方向') + '</h1>'
      + '<p class="sp-note" style="margin-top:6px">方向：' + esc(st.active || '') + ' · 进度 ' + done + '/' + total + ' · ' + esc(summary) + '</p>'
      + (itemLines ? '<div class="ag-dir-items">' + itemLines + '</div>' : '<p class="sp-note" style="margin-top:8px">该方向暂无地图项记录。</p>')
      + '<div class="sp-dock-row" style="margin-top:12px;flex-wrap:wrap"><span class="sp-note" style="flex:1;min-width:200px">'
      + (online ? '可交给 Agent 重新调研并生成可协商学习计划；旧 md 日志、错因本与报告仍保留。' : '离线模式仅可查看旧记录；配置模型后可迁移到 Agent 流程。')
      + '</span><button type="button" class="ag-btn" data-agent-act="open-log">查看完整记录</button>'
      + (online
        ? '<button type="button" class="ag-btn" data-agent-act="new-direction-entry">新建方向</button><button type="button" class="ag-btn primary" data-agent-act="agent-start-direction">用 Agent 重新规划</button>'
        : '<button type="button" class="ag-btn primary" data-agent-act="open-providers">配置模型</button>')
      + '</div></div></div></div></div>';
    setRootHtml(html);
  }

  async function startFromEntry() {
    if (A.busy) return;
    var input = A.root.querySelector('#agent-entry-input') || A.root.querySelector('input[data-field="ask"]');
    var raw = String((input && input.value) || A.entryText || '').replace(/\s+/g, ' ').trim();
    if (!raw) { toast('先说说你想学什么'); return; }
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
      if (g === A.flowGen) renderError('开始规划失败：' + errText(e), startFromEntry, { title: '这次没准备好，记录不会丢' });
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

  // ---------------------------------------------------------------- calm progress UI (03 / 05)
  var STEPS = [
    { key: 'goal', name: '理解你的目标', desc: '弄清你想学什么、现在的起点与目标' },
    { key: 'research', name: '梳理领域脉络', desc: '整理核心概念、学习顺序与常见误区' },
    { key: 'plan', name: '设计学习单元', desc: '由浅入深的小单元，每单元配一页互动课堂' },
    { key: 'generate', name: '生成互动课堂', desc: '编排练习、图示与提交逻辑' },
    { key: 'review', name: '专家审校', desc: '独立检查版式、可读性与可操作性' }
  ];
  function lessonStepsFor() {
    return [
      { key: 'goal', name: '学习计划已确认', desc: '目标与单元已锁定，可以随时回来调整' },
      { key: 'research', name: '提取本步要点', desc: '明确本步核心概念与练习目标' },
      { key: 'plan', name: '生成互动课堂', desc: '正在编排页面、题目与提交逻辑' },
      { key: 'generate', name: '专家审校', desc: '检查版式、字号、对比度与首屏可操作' },
      { key: 'review', name: '准备批改与错因分析', desc: '让反馈落在同一页里，答错可重试' }
    ];
  }
  function stageFromMessage(msg) {
    var s = String(msg || '');
    if (/调研完成|整理.*计划|基于模型知识生成|生成学习计划/.test(s)) return 'plan';
    if (/调研|检索|抓取|来源|模型知识|联网/.test(s)) return 'research';
    if (/计划/.test(s)) return 'plan';
    if (/批改|评分/.test(s)) return 'review';
    if (/复盘/.test(s)) return 'review';
    if (/审校/.test(s)) return 'review';
    if (/理解你的反馈|按你的反馈|调整本页|修订/.test(s)) return 'revise';
    if (/修复|版式|重新渲染/.test(s)) return 'repair';
    if (/生成第|生成教案|准备下一步/.test(s)) return 'generate';
    if (/超时|重试/.test(s)) return 'timeout';
    return 'generate';
  }
  function startProgress(opts) {
    clearTimers();
    opts = opts || {};
    // Local revision from the in-page sheet: keep the lesson page visible and show progress in the sheet.
    if (A.revSheet && A.revSheet.open && A.revBusy && A.view === 'step') {
      A.progress = {
        stage: opts.stage || 'revise', kind: 'lesson', title: opts.title || '正在按你的反馈调整本页',
        message: opts.message || '正在按你的反馈调整这一页…', retry: !!opts.retry,
        stepLabel: opts.stepLabel || '第 1 步', history: [], cancelable: true, startedAt: nowMs()
      };
      addProgressHistory(A.progress.message || A.progress.title);
      paintReviseSheet();
      return;
    }
    A.view = 'progress';
    A.error = null; A.cancelledInfo = null; A.revSheet = null;
    A.progressStarted = nowMs();
    A.progress = {
      stage: opts.stage || 'research',
      kind: opts.kind || 'plan',
      title: opts.title || '正在准备…',
      message: opts.message || '',
      retry: !!opts.retry,
      stepLabel: opts.stepLabel || '第 1 步',
      history: [],
      cancelable: true,
      startedAt: nowMs()
    };
    addProgressHistory(A.progress.message || A.progress.title);
    renderProgress();
    if (A.progressTimer) clearInterval(A.progressTimer);
    A.progressTimer = setInterval(function () {
      if (!A || !A.progress || A.view !== 'progress') return;
      var el = A.root && A.root.querySelector('[data-agent-elapsed]');
      if (el) el.textContent = '已用时 ' + Math.max(0, Math.round((Date.now() - (A.progress.startedAt || Date.now())) / 1000)) + ' 秒';
    }, 1000);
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
    if (A.revSheet && A.revSheet.open && A.revBusy && A.view === 'step') { paintReviseSheet(); return; }
    if (A.view === 'progress') renderProgress();
  }
  function progressRowState(idx, cur, kind) {
    if (cur === 'ready' || cur === 'done') return 'done';
    var ci;
    if (kind === 'lesson') {
      ci = cur === 'generate' ? 2 : (cur === 'revise' || cur === 'repair' || cur === 'timeout' || cur === 'review') ? 3 : (cur === 'plan' ? 2 : 1);
    } else {
      ci = cur === 'research' ? 1 : cur === 'plan' ? 2 : (cur === 'generate' || cur === 'revise' || cur === 'repair' || cur === 'timeout') ? 3 : cur === 'review' ? 4 : 1;
    }
    if (idx < ci) return 'done';
    if (idx === ci) return (cur === 'revise' || cur === 'repair' || cur === 'timeout') ? 'retry' : 'active';
    return 'pending';
  }
  function progressTitleOf(p, cur) {
    if (cur === 'timeout') return '这一步准备得比预期久';
    if (p.retry) return kindOfProgress(p) === 'lesson' ? '正在微调版式与内容…' : (p.title || '正在整理计划…');
    return p.title || '正在准备…';
  }
  function kindOfProgress(p) { return (p && p.kind === 'lesson') ? 'lesson' : 'plan'; }
  function progressTimelineHtml(p, cur) {
    var kind = kindOfProgress(p);
    var list = kind === 'lesson' ? lessonStepsFor() : STEPS;
    return list.map(function (st, idx) {
      var cls = progressRowState(idx, cur, kind);
      var mark = cls === 'done' ? '<span class="done-ic">' + icon('check') + '</span>'
        : cls === 'active' || cls === 'retry' ? '<span class="ag-spinner"></span>'
        : '<span class="st-idx">' + (idx + 1) + '</span>';
      var right = cls === 'done' ? '已完成' : cls === 'retry' ? '自动修订中' : cls === 'active' ? '进行中' : '等待中';
      return '<div class="ag-tstep sp-stage-row ' + cls + '" data-stage="' + esc(st.key) + '">'
        + '<span class="st-mark">' + mark + '</span>'
        + '<span class="st-text"><b>' + esc(st.name) + '</b><small>' + esc(st.desc) + '</small></span>'
        + '<span class="st-right">' + right + '</span>'
        + ((cls === 'active' || cls === 'retry') ? '<span class="row-progress"><i></i></span>' : '')
        + '</div>';
    }).join('');
  }
  function progressHistoryHtml(p) {
    return (p.history || []).slice(-4).map(function (h) {
      return '<div class="ag-hrow"><span>' + esc(cut(h.message || '', 74)) + '</span><span>' + esc(fmtTime(h.at) || '') + '</span></div>';
    }).join('');
  }
  function progressBubbleHtml(cur, p) {
    if (!(cur === 'revise' || cur === 'repair' || cur === 'timeout')) return '';
    var kind = kindOfProgress(p);
    var title = cur === 'timeout' ? '超时重试' : (cur === 'repair' ? '版式自动修复' : (kind === 'lesson' ? '专家审校发现一处问题，正在自动修订' : '正在整理你的反馈'));
    return '<div class="sp-repair-note" role="status">' + icon(cur === 'timeout' ? 'clock' : 'refresh')
      + '<div><b>' + esc(title) + '</b> · ' + esc(p.message || '不会把未通过的页面给你；修订后会重新审校。') + '</div></div>';
  }
  function renderProgress() {
    var p = A.progress || {};
    var cur = p.stage || 'research';
    var kind = kindOfProgress(p);
    var title = progressTitleOf(p, cur);
    var rootApp = A.root && A.root.querySelector('[data-agent-view="progress"]');
    if (rootApp && A.view === 'progress') {
      var q = function (s) { return rootApp.querySelector(s); };
      var te = q('[data-agent-progress-title]'); if (te) te.textContent = title;
      var me = q('[data-agent-progress-msg]'); if (me) me.textContent = p.message || '';
      var ph = q('[data-agent-phase]');
      if (ph) { ph.setAttribute('data-agent-phase', cur); ph.className = 'ag-badge ' + (p.retry ? 'warn' : 'accent'); ph.textContent = p.retry ? '自动修订中' : (kind === 'lesson' ? '正在搭建课堂' : '正在规划'); }
      var sl = q('[data-agent-step-label]'); if (sl) sl.textContent = p.stepLabel || '第 1 步';
      var tl = q('[data-agent-timeline]'); if (tl) tl.innerHTML = progressTimelineHtml(p, cur);
      var cu = q('[data-agent-progress-current]'); if (cu) cu.textContent = '当前：' + (p.message || title);
      var bub = q('[data-agent-progress-bubble]'); if (bub) bub.innerHTML = progressBubbleHtml(cur, p);
      var hi = q('[data-agent-history]'); if (hi) hi.innerHTML = progressHistoryHtml(p);
      var sub = q('[data-agent-progress-sub]');
      if (sub) sub.textContent = kind === 'lesson'
        ? '先生成互动课堂，再由独立审校检查版式、可读性与可操作性，通过后才会出现在你面前。'
        : '先弄清要学什么、按什么顺序学，再把每一步做成一页可以动手练的互动课堂。';
      var tip = q('[data-agent-progress-tip]');
      if (tip) tip.innerHTML = kind === 'lesson'
        ? icon('refresh') + '<div><b>正在微调版式：</b>让练习在你的窗口里完整显示。若审校发现问题会自动修复，不会把未通过的页面给你。</div>'
        : icon('info') + '<div>暂时无法联网核对资料也没关系：Sparky 会<b>基于模型知识继续生成计划</b>，并在计划中如实注明资料来源。</div>';
      var cancelTxt = q('[data-agent-cancel-text]'); if (cancelTxt) cancelTxt.textContent = kind === 'lesson' ? '取消这一步' : '先停一下';
      return;
    }
    var orb = '<div class="sp-think-orb" aria-hidden="true"><svg viewBox="0 0 64 64"><circle cx="32" cy="32" r="30" fill="rgba(156,198,210,.05)"/><circle cx="32" cy="32" r="21" fill="none" stroke="#9CC6D2" stroke-opacity=".18"/><circle cx="32" cy="32" r="13" fill="none" stroke="#9CC6D2" stroke-opacity=".34"/><circle cx="32" cy="32" r="5" fill="#9CC6D2"/><circle cx="50" cy="22" r="2" fill="#BEE3EC"/><circle cx="15" cy="40" r="1.5" fill="#9CC6D2" opacity=".6"/></svg></div>';
    var heading = title;
    var subDefault = kind === 'lesson'
      ? '先生成互动课堂，再由独立审校检查版式、可读性与可操作性，通过后才会出现在你面前。'
      : '先弄清要学什么、按什么顺序学，再把每一步做成一页可以动手练的互动课堂。';
    var html = '<div class="ag-app" data-agent-view="progress" data-agent-progress-page><div class="ag-shell">'
      + topbarHtml('<span>' + (kind === 'lesson' ? '互动课堂' : '新方向') + '</span><b>' + esc((A.direction || currentStateView().active || '学习计划')) + '</b>',
        '<span class="ag-badge accent" data-agent-step-label>' + esc(p.stepLabel || '第 1 步') + '</span>'
        + '<span class="ag-badge ' + (p.retry ? 'warn' : 'accent') + '" data-agent-phase="' + esc(cur) + '">' + esc(p.retry ? '自动修订中' : (kind === 'lesson' ? '正在搭建课堂' : '正在规划')) + '</span>'
        + hideBoardBtn())
      + '<div class="sp-progress-body"><div class="sp-progress-inner">'
      + orb
      + '<h1 data-agent-progress-title>' + esc(heading) + '</h1>'
      + '<p class="sub" data-agent-progress-msg>' + esc(p.message || subDefault) + '</p>'
      + '<div class="sp-progress-card ag-progress-card" role="status" aria-live="polite">'
      + '<div class="st-list" data-agent-timeline>' + progressTimelineHtml(p, cur) + '</div>'
      + '<div class="sp-progress-current" data-agent-progress-current>当前：' + esc(p.message || title) + '</div>'
      + '</div>'
      + '<div data-agent-progress-bubble>' + progressBubbleHtml(cur, p) + '</div>'
      + '<div class="sp-reassure" data-agent-progress-tip>' + (kind === 'lesson'
        ? icon('refresh') + '<div><b>正在微调版式：</b>让练习在你的窗口里完整显示。若审校发现问题会自动修复，不会把未通过的页面给你。</div>'
        : icon('info') + '<div>暂时无法联网核对资料也没关系：Sparky 会<b>基于模型知识继续生成计划</b>，并在计划中如实注明资料来源。</div>') + '</div>'
      + '<div class="sp-progress-history" data-agent-history>' + progressHistoryHtml(p) + '</div>'
      + '<div class="sp-progress-foot"><button type="button" class="ag-btn ghost sm" data-agent-act="cancel">' + icon('stop') + '<span data-agent-cancel-text>' + (kind === 'lesson' ? '取消这一步' : '先停一下') + '</span></button>'
      + '<span class="sp-note" style="margin-left:auto"><span data-agent-elapsed>已用时 0 秒</span> · ' + (kind === 'lesson' ? '通常 30–90 秒' : '通常 20–60 秒') + ' · 页面准备好后会直接出现</span></div>'
      + '</div></div></div></div>';
    setRootHtml(html);
  }

  // ---------------------------------------------------------------- plan negotiation UI (04)
  function unitDiffMap(diff) {
    var map = {};
    if (!diff) return map;
    (diff.kept_unit_ids || []).forEach(function (id) { map[id] = 'kept'; });
    (diff.modified_units || []).forEach(function (x) { if (x && x.id) map[x.id] = 'mod'; });
    (diff.added_units || []).forEach(function (x) { if (x && x.id) map[x.id] = 'add'; });
    return map;
  }
  function diffReasonMap(diff) {
    var m = {};
    if (!diff) return m;
    (diff.modified_units || []).forEach(function (x) { if (x && x.id) m[x.id] = x.reason || ''; });
    (diff.added_units || []).forEach(function (x) { if (x && x.id) m[x.id] = x.reason || ''; });
    return m;
  }
  function renderPlanDiffBanner(diff, plan, feedback) {
    if (!diff) return '';
    var stats = [
      ['kept', '保留', (diff.kept_unit_ids || []).length],
      ['mod', '修改', (diff.modified_units || []).length],
      ['added', '新增', (diff.added_units || []).length],
      ['removed', '移除', (diff.removed_unit_ids || []).length]
    ];
    return '<div class="sp-diff-banner" data-agent-diff>'
      + icon('refresh')
      + '<div class="txt">' + (feedback ? '已按你的反馈修订：<b>“' + esc(cut(feedback, 52)) + '”</b>' : esc(diff.summary || '计划已更新')) + '</div>'
      + '<div class="sp-diff-counts">' + stats.map(function (s) {
        return '<span class="sp-dc ' + s[0] + ' ag-chip ' + s[0] + '">' + s[1] + ' <b>' + s[2] + '</b></span>';
      }).join('') + '</div></div>';
  }
  function renderPlan(view) {
    clearTimers();
    A.view = 'plan';
    A.stateView = view;
    A.planView = view.payload || {};
    A.error = null; A.revSheet = null;
    var pl = A.planView;
    var plan = pl.plan || {};
    var dm = unitDiffMap(pl.diff);
    var reasons = diffReasonMap(pl.diff);
    var unitIndex = 0;
    var stageHtml = (plan.stages || []).map(function (st) {
      var unitsHtml = (st.units || []).map(function (u) {
        unitIndex++;
        var dcls = dm[u.id] || '';
        var cls = dcls === 'add' ? 'added' : (dcls || '');
        var tag = dcls === 'mod' ? '<span class="sp-utag mod">' + icon('refresh') + '已调整</span>'
          : dcls === 'add' ? '<span class="sp-utag added">' + icon('spark') + '新增</span>'
          : dcls === 'kept' ? '<span class="sp-utag kept">保留</span>'
          : '<span class="sp-utag">单元</span>';
        var change = dcls === 'mod' ? '<div class="sp-uchange">' + icon('refresh') + '改动：' + esc(reasons[u.id] || '按你的反馈调整了讲解顺序与练习重点') + '</div>'
          : dcls === 'add' ? '<div class="sp-uchange" style="color:var(--sp-diff-added)">' + icon('spark') + '新增：' + esc(reasons[u.id] || '补充本步缺失的练习') + '</div>' : '';
        return '<article class="sp-unit ag-unit ' + cls + '" data-unit-id="' + esc(u.id) + '" data-agent-diff-state="' + esc(cls) + '">'
          + '<div class="sp-unit-top"><span class="sp-unum">' + String(unitIndex).padStart(2, '0') + '</span>'
          + '<span class="sp-utitle">' + esc(u.title || '') + '</span>' + tag + '</div>'
          + '<div class="sp-udesc">' + esc(u.what || '') + (u.estimated_minutes ? ' <b>约 ' + esc(u.estimated_minutes) + ' 分钟</b>' : '') + '</div>'
          + change
          + '<div class="sp-umeta"><span>约 ' + esc(u.estimated_minutes || 8) + ' 分钟</span><span>前置：' + esc((u.prerequisites || []).join('、') || '无') + '</span>'
          + (u.teaching_approach ? '<span>方式：' + esc(cut(u.teaching_approach, 30)) + '</span>' : '') + '</div>'
          + '</article>';
      }).join('');
      return '<section class="sp-plan-stage"><div class="sp-stage-head"><span>' + esc(st.id || '') + '</span><b>' + esc(st.title || '') + '</b>' + (st.goal ? '<span>· ' + esc(cut(st.goal, 46)) + '</span>' : '') + '</div>' + unitsHtml + '</section>';
    }).join('');
    var removedHtml = ((pl.diff && pl.diff.removed_unit_ids) || []).map(function (id) {
      return '<article class="sp-unit-removed" data-removed-unit="' + esc(id) + '"><span class="sp-unum">' + esc(id) + '</span>'
        + '<span class="sp-removed-title">已从计划中移除的单元</span>'
        + '<span class="sp-utag removed">已移除</span>'
        + '<span class="ag-chip removed">已移除 · ' + esc(id) + '</span>'
        + '<span class="sp-removed-note">原计划 · 其他单元不受影响</span></article>';
    }).join('');
    var latest = Number(pl.latest_version || pl.version || 1);
    var viewing = Number(pl.viewing_version || pl.version || 1);
    var isLatest = viewing === latest;
    var confirmed = !!pl.confirmed_version && Number(pl.confirmed_version) === viewing;
    var versionChips = (pl.versions || []).map(function (v) {
      var on = Number(v.version) === viewing;
      var lbl = 'v' + v.version;
      if (on) lbl += ' · 当前'; else if (Number(v.version) === 1 && !v.confirmed) lbl += ' · 初稿';
      return '<button type="button" class="ag-vbtn' + (on ? ' on' : '') + '" data-agent-act="plan-version" data-version="' + esc(v.version) + '">' + esc(lbl) + '</button>';
    }).join('');
    if (!versionChips) versionChips = '<button type="button" class="ag-vbtn on" data-agent-act="plan-version" data-version="' + esc(viewing) + '">v' + esc(viewing) + ' · 当前</button>';
    var pr = plan.research || {};
    var netUsed = !!pr.network_used;
    var allSources = (pl.sources && pl.sources.length) ? pl.sources : ((plan.sources && plan.sources.length) ? plan.sources : (pr.sources_used || []));
    var researchStatus = netUsed
      ? ('已参考联网来源生成计划' + (allSources.length ? '（' + allSources.length + ' 个来源）' : ''))
      : '已基于模型知识生成计划（未联网检索）';
    var researchLabel = netUsed ? '真实抓取来源' : '模型参考（未联网核验）';
    var sources = allSources.map(function (s) {
      return '<div class="sp-src">' + icon('external') + '<div class="sbody"><b>' + esc(s.title || '参考来源') + '</b>'
        + (s.url ? '<span class="surl">' + esc(s.url) + '</span>' : '') + '</div></div>';
    }).join('');
    if (!sources) sources = '<div class="sp-note" data-agent-no-sources>已基于模型知识整理，未引用外部来源。</div>';
    var research = calmResearchText(pl.research_md || pr.summary || '');
    if (!research) research = researchStatus;
    var reply = pl.reply || pl.negotiation_md || '';
    var confirmedLabel = confirmed ? '已确认 · 开始学习' : '等待确认';
    var feedbackVal = A.planFeedbackText !== undefined ? A.planFeedbackText : (pl.feedback || '');
    var quickChips = ['太基础', '太深入', '跳过这节', '换个顺序', '缩短到 3 步'];
    var html = '<div class="ag-app" data-agent-view="plan"><div class="ag-shell">'
      + topbarHtml('<span>学习计划</span><b>' + esc(plan.domain_label || plan.domain || pl.domain_label || '学习计划') + '</b>',
        '<span class="ag-badge ' + (netUsed ? 'accent' : 'info') + '" data-agent-research-status data-network-used="' + (netUsed ? 'true' : 'false') + '">' + esc(researchStatus) + '</span>'
        + '<span class="ag-badge ' + (confirmed ? 'pass' : 'warn') + '" data-agent-plan-status>' + esc(confirmedLabel) + '</span>'
        + '<span class="ag-badge">v' + esc(viewing) + ' · ' + (plan.stages || []).reduce(function (n, st) { return n + (st.units || []).length; }, 0) + ' 单元</span>'
        + (pl.degraded ? '<span class="ag-badge warn">安全降级计划</span>' : '')
        + logBtn() + settingsBtn() + hideBoardBtn())
      + '<div class="sp-plan-body">'
      + '<div class="sp-plan-head"><div class="sp-grow"><h1>' + esc(plan.goal || pl.goal || '学习计划') + '</h1>'
      + '<div class="sp-plan-meta">'
      + (plan.learner_profile ? '<span class="ag-badge plain">' + esc(cut(plan.learner_profile, 26)) + '</span>' : '')
      + '<span class="ag-badge plain">目标：' + esc(cut(plan.goal || pl.goal || '按计划逐步练习', 30)) + '</span>'
      + '<span class="ag-badge plain">' + esc(researchLabel) + '</span>'
      + '</div></div>'
      + '<div class="sp-plan-head-right"><div class="version-seg" role="group" aria-label="计划版本">' + versionChips + '</div>'
      + '<span class="sp-note" style="font-size:11px">' + (isLatest ? (confirmed ? '已确认该版本' : '等待你确认') : '历史版本 · 只读') + '</span></div></div>'
      + '<div class="sp-plan-grid">'
      + '<div class="sp-plan-main' + (A.planBusy ? ' is-revising' : '') + '">'
      + (A.planBusy ? '<div class="sp-plan-progress"><i></i></div><div class="sp-note">正在按你的反馈修订计划…（原计划暂时保留）</div>' : '')
      + (A.planError ? '<div class="sp-repair-note" role="alert">' + icon('info') + '<div>' + esc(A.planError) + '</div></div>' : '')
      + (!isLatest ? '<div class="sp-hist-banner">' + icon('clock') + '<span>正在查看历史版本 v' + esc(viewing) + '（只读）</span><span class="sp-grow"></span>'
        + '<button type="button" class="ag-btn sm" data-agent-act="plan-back-latest" data-version="' + esc(latest) + '">回到当前版本 v' + esc(latest) + '</button></div>' : '')
      + renderPlanDiffBanner(pl.diff, plan, pl.feedback)
      + stageHtml + removedHtml
      + '</div>'
      + '<aside class="sp-plan-rail" aria-label="调研与修订说明">'
      + '<div class="sp-rail-card"><div class="sp-rail-title">' + icon('search') + '调研摘要与来源 · ' + esc(researchLabel) + '</div>'
      + '<div class="sp-rail-p" data-agent-research-body>' + esc(research) + '</div>'
      + '<div class="sp-src-list" data-agent-research-sources>' + sources + '</div></div>'
      + '<div class="sp-rail-card"><div class="sp-rail-title">' + icon('spark') + 'Sparky 的修订说明</div>'
      + '<div class="sp-conductor-note" data-agent-plan-reply>' + esc(reply || '每个单元都能变成一个自包含互动页面；已写入前置、验收标准与练习形式。') + '</div></div>'
      + '<div class="sp-rail-card"><div class="sp-rail-title">' + icon('clock') + '版本记录</div>'
      + (pl.versions || []).slice().reverse().map(function (v) {
        var on = Number(v.version) === viewing;
        return '<div class="sp-hist-line' + (on ? ' now' : '') + '"><span>v' + esc(v.version) + (Number(v.version) === latest ? ' · 当前' : ' · 历史') + '</span><span>' + esc(v.confirmed ? '已确认' : (v.created_at || '')) + '</span></div>';
      }).join('') + '</div>'
      + '</aside>'
      + '</div>'
      + '<div class="ag-plan-feedback sp-plan-dock" data-agent-plan-feedback>'
      + '<div class="sp-dock-row"><div class="sp-fb-input">' + icon('send')
      + '<input id="agent-plan-feedback-input" data-agent-field="plan-feedback" placeholder="继续用自然语言调整：例如「第二单元太深，先练提子」或「拆成 6 步」" value="' + escAttr(feedbackVal) + '" spellcheck="false"></div>'
      + '<button type="button" class="ag-btn" data-agent-act="send-plan-feedback"' + (A.planBusy ? ' disabled' : '') + '>发送反馈</button>'
      + '<button type="button" class="ag-btn primary" data-agent-act="confirm-plan" data-version="' + esc(viewing) + '"' + ((!isLatest || A.planBusy) ? ' disabled' : '') + '>' + esc(confirmed ? '已确认 · 开始学习' : '确认计划，开始学习') + icon('arrow-right') + '</button></div>'
      + '<div class="sp-dock-row"><div class="sp-dock-chips"><span class="lbl">快捷反馈</span>'
      + quickChips.map(function (t) { return '<button type="button" class="fchip" data-agent-act="plan-chip" data-text="' + escAttr(t) + '">' + esc(t) + '</button>'; }).join('')
      + '</div><span class="sp-dock-note">确认后才开始第 1 步 · 之后也能随时回来调整</span></div>'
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
    // Mirror the displayed artboard iframe geometry for audit renders (see CSS above).
    var vw = window.innerWidth || 1280, vh = window.innerHeight || 800;
    var shellW = Math.min(1240, vw - 52);
    if (A && A.stepSizeMode === 'compact') shellW = Math.min(780, vw - 52);
    var shellH = vw <= 1000 ? Math.min(588, vh - 52) : Math.min(700, vh - 52);
    var w = Math.max(320, shellW - 28);
    var h = Math.max(300, shellH - 54 - 40 - 26 - 36);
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

  function stepTicksHtml(progress, passed) {
    var total = Math.max(1, Number(progress.total || 4));
    var doneN = Number(progress.done || 0);
    var ticks = '';
    for (var i = 0; i < total; i++) {
      var cls = i < doneN ? 'done' : (i === doneN ? (passed ? 'done' : 'now') : '');
      if (passed && i === doneN && doneN < total) cls = 'done';
      ticks += '<i class="' + cls + '"></i>';
    }
    return ticks;
  }
  function reviseSheetHtml() {
    return '<div class="sp-rev-scrim" id="ag-rev-scrim" hidden></div>'
      + '<section class="sp-rev-sheet" id="ag-rev-sheet" hidden aria-label="本地修订"></section>';
  }
  function paintReviseSheet() {
    var sheet = A.root && A.root.querySelector('#ag-rev-sheet');
    var scrim = A.root && A.root.querySelector('#ag-rev-scrim');
    if (!sheet || !scrim) return;
    var rs = A.revSheet;
    if (!rs || !rs.open) { sheet.hidden = true; scrim.hidden = true; return; }
    sheet.hidden = false; scrim.hidden = false;
    if (rs.busy) {
      var msg = (A.progress && A.progress.message) || rs.busyMsg || '正在按你的反馈调整这一页…';
      sheet.innerHTML = '<div class="sp-rev-head"><div class="title">' + icon('message') + esc(rs.busyTitle || '正在换一种讲法…') + '</div>'
        + '<span class="sp-rev-keep">' + icon('lock') + '只重讲这一页，学习计划不变</span></div>'
        + '<div class="sp-rev-busy"><div class="line"><i></i></div><div class="sp-note">' + esc(msg) + '</div></div>'
        + '<div class="sp-rev-note">' + icon('info', 'xs') + 'Sparky 会保留本步要点，只换一种讲法；已生成的其他步骤不受影响。</div>';
      return;
    }
    var chips = ['没听懂', '换个例子', '太简单', '换个图', '讲慢一点'];
    var chip = rs.chip || '没听懂';
    sheet.innerHTML = '<div class="sp-rev-head"><div class="title">' + icon('message') + '想怎么调整这一页？</div>'
      + '<span class="sp-rev-keep">' + icon('lock') + '只重讲这一页，学习计划不变</span></div>'
      + '<div class="sp-rev-chips">' + chips.map(function (c) {
        return '<button type="button" class="rev-chip' + (c === chip ? ' on' : '') + '" data-agent-act="rev-chip" data-text="' + escAttr(c) + '">' + esc(c) + '</button>';
      }).join('') + '</div>'
      + '<div class="sp-rev-input-row"><input id="agent-revise-input" class="sp-rev-input" placeholder="没听懂，能用生活里的例子讲讲这一页吗？" value="' + escAttr(rs.text || '') + '" spellcheck="false">'
      + '<button type="button" class="pg-btn primary" data-agent-act="rev-submit">重新讲这一页' + icon('send') + '</button>'
      + '<button type="button" class="pg-btn ghost" data-agent-act="rev-cancel">先不用</button></div>'
      + (rs.error ? '<div class="sp-rev-error" role="alert">' + esc(rs.error) + '</div>' : '')
      + '<div class="sp-rev-note">' + icon('info', 'xs') + 'Sparky 会保留本步要点，只换一种讲法；已生成的其他步骤不受影响。</div>';
    var inp = sheet.querySelector('#agent-revise-input');
    if (inp && rs.focus) { try { inp.focus(); } catch (e) {} rs.focus = false; }
  }
  function openReviseSheet() {
    if (!A.step) return;
    A.revSheet = { open: true, busy: false, chip: '没听懂', text: '', error: '', focus: true };
    paintReviseSheet();
  }
  function closeReviseSheet() {
    if (!A.revSheet) return;
    if (A.revSheet.busy) { try { safeCall('cancel_request', {}).catch(function () {}); } catch (e) {} A.flowGen = (A.flowGen || 0) + 1; A.revBusy = false; }
    A.revSheet = null;
    paintReviseSheet();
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
    A.revBusy = false;
    A.revSheet = null;
    var manifest = step.manifest || {};
    var prefs = window.F && window.F.prefsGet ? window.F.prefsGet() : { sizeMode: 'standard' };
    A.stepSizeMode = ['compact', 'standard', 'fullscreen'].indexOf(step.size_mode) >= 0 ? step.size_mode
      : (['compact', 'standard', 'fullscreen'].indexOf(manifest.size_mode) >= 0 ? manifest.size_mode : (prefs.sizeMode || 'standard'));
    var sizeMode = A.stepSizeMode;
    var domainLabel = manifest.domain || step.direction || '学习内容';
    var directionLabel = step.direction || A.direction || domainLabel;
    var stepId = step.step_id || manifest.step_id || '';
    var unitId = step.unit_id || manifest.unit_id || '';
    var stepSeq = Number(step.step_seq || manifest.step_seq || 1);
    var progress = step.progress || {};
    var totalN = Number(progress.total || 0);
    var doneN = Number(progress.done || 0);
    var attemptsN = A.attempts.length;
    var lastVerdict = A.lastFeedback && (A.lastFeedback.verdict || (A.lastFeedback.correct ? 'pass' : 'retry'));
    var passed = !!(A.lastFeedback && (A.lastFeedback.verdict === 'pass' || A.lastFeedback.correct));
    var statusText = step.degraded ? '已降级为简版页面（通过基础可用性检查）' : '页面已就绪 · 已通过独立专家审校';
    var stepLabel = '第 ' + stepSeq + ' 步' + (totalN ? ' / 共 ' + totalN + ' 步' : '');
    var modeLabels = { compact: '专注', standard: '标准', fullscreen: '全屏' };
    var html = '<div class="ag-app" data-agent-view="step"><div class="ag-shell size-' + esc(sizeMode) + '" data-size="' + esc(sizeMode) + '">'
      + topbarHtml('<span data-agent-domain>' + esc(directionLabel) + '</span><b>' + esc(stepLabel) + ' · <span data-agent-step-title>' + esc(step.title || manifest.title || '学习步骤') + '</span></b>',
        '<span class="sp-step-progress"><span class="sp-ticks">' + stepTicksHtml(progress, passed) + '</span><span data-agent-progress-badge>' + esc(doneN + '/' + Math.max(totalN, 1)) + '</span>'
        + (passed ? ' · 已通过' : '') + '</span>'
        + '<span class="ag-badge" data-agent-step-id title="步骤标识">' + esc(unitId + ' · ' + stepId) + '</span>'
        + (step.degraded ? '<span class="ag-badge warn" data-agent-degraded>已降级 · 简版页面</span>' : '<span class="ag-badge pass" data-agent-reviewed>Reviewer 通过</span>')
        + logBtn() + settingsBtn() + hideBoardBtn())
      + '<div class="sp-lesson-shell">'
      + '<div class="sp-shell-bar">'
      + '<button type="button" class="sp-shell-btn" data-agent-act="back-plan">' + icon('chevron-left') + '返回计划</button>'
      + '<span class="sp-grow"></span>'
      + '<div class="sp-seg" role="group" aria-label="页面尺寸">'
      + ['compact', 'standard', 'fullscreen'].map(function (m) { return '<button type="button" data-agent-act="size-mode" data-mode="' + m + '" class="' + (m === sizeMode ? 'on' : '') + '">' + modeLabels[m] + '</button>'; }).join('')
      + '</div>'
      + '<span class="sp-grow"></span>'
      + '<div class="sp-tool-group">'
      + '<button type="button" class="sp-shell-btn" id="ag-hint-btn" data-agent-act="hint">' + icon('lightbulb') + '提示<span class="count"> ' + Math.max(0, A.hints.length - A.hintsUsed) + ' / ' + A.hints.length + '</span></button>'
      + '<button type="button" class="sp-shell-btn" data-agent-act="reset">' + icon('refresh') + '重置</button>'
      + '<button type="button" class="sp-shell-btn soft" data-agent-act="revise">' + icon('message') + '换种讲法</button>'
      + '<button type="button" class="sp-shell-btn" id="ag-review-btn" data-agent-act="review"' + (attemptsN > 0 ? '' : ' hidden') + '>复盘</button>'
      + '<button type="button" class="ag-btn primary sm" id="ag-next-btn" data-agent-act="next"' + (passed ? '' : ' disabled') + '>下一步 →</button>'
      + '</div></div>'
      + '<div class="sp-artboard" id="ag-frame-wrap">'
      + '<iframe id="agent-frame" title="学习互动页面" sandbox="allow-scripts" referrerpolicy="no-referrer"></iframe>'
      + '<div class="ag-overlay" id="ag-page-loading"><span class="sp-loading-line"><i></i></span><span class="sp-loading-text">正在载入学习页面…</span></div>'
      + '<div class="ag-overlay" id="ag-inline-progress" hidden></div>'
      + '<aside class="sp-hint-panel ag-hint-panel" id="ag-hint-panel" hidden></aside>'
      + '<div class="ag-fb-fallback" id="ag-fb-fallback" hidden></div>'
      + '<div class="ag-host-fallback" id="ag-host-fallback" hidden></div>'
      + '<aside class="ag-review-panel" id="ag-review-panel"' + (A.reviewOpen && A.review ? '' : ' hidden') + '></aside>'
      + reviseSheetHtml()
      + '</div>'
      + '<div class="sp-statusbar"><div class="sp-statusleft"><span class="ag-dot" id="ag-status-dot"></span><span id="ag-status-text">' + esc(statusText) + '</span></div>'
      + '<div class="sp-statusright"><span id="ag-attempt-text" data-agent-attempts>' + attemptsN + ' 次提交 · 最近：' + (lastVerdict === 'pass' ? '通过' : (lastVerdict ? (lastVerdict === 'partial' ? '部分正确' : '待改进') : '未提交')) + '</span>'
      + '<span id="ag-render-check"></span></div></div>'
      + '</div></div></div>';
    setRootHtml(html);
    mountStepIframe(step, opts);
    if (A.reviewOpen) renderReviewPanel();
    if (A.hintsRevealed > 0 && step.hints_revealed) {} // hints stay closed until requested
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
    var badge = A.root && A.root.querySelector('[data-agent-progress-badge]');
    if (badge && A.step && A.step.progress) badge.textContent = (A.step.progress.done || 0) + '/' + Math.max(A.step.progress.total || 1, 1);
  }
  function updateHintButton() {
    var btn = A.root && A.root.querySelector('#ag-hint-btn');
    if (!btn) return;
    var rem = Math.max(0, A.hints.length - A.hintsUsed);
    btn.innerHTML = icon('lightbulb') + '提示<span class="count"> 剩余 ' + rem + ' / ' + A.hints.length + '</span>';
    btn.disabled = A.hints.length === 0 || rem <= 0;
  }
  function renderHintsPanel() {
    var panel = A.root && A.root.querySelector('#ag-hint-panel');
    if (!panel) return;
    if (!A.hintsOpen) { panel.hidden = true; return; }
    panel.hidden = false;
    var items = A.hints.slice(0, A.hintsRevealed).map(function (h) { return '<li>' + esc(h) + '</li>'; }).join('');
    panel.innerHTML = '<div class="ag-hint-head"><span>提示 · 本步教案提示</span><span><button type="button" class="ag-btn ghost sm" data-agent-act="hint-close" aria-label="关闭提示">' + icon('x') + '</button></span></div>'
      + '<ol class="ag-hint-list" data-agent-hint-list>' + (items || '<li>点击“下一条”逐级显示提示。</li>') + '</ol>'
      + '<div class="ag-hint-foot"><span data-agent-hint-progress>已显示 ' + A.hintsRevealed + ' / ' + A.hints.length + '</span>'
      + '<button type="button" class="ag-btn sm" data-agent-act="hint-next"' + (A.hints.length === 0 || A.hintsRevealed >= A.hints.length ? ' disabled' : '') + '>' + (A.hintsRevealed >= A.hints.length ? '已全部显示' : '下一条') + '</button></div>';
  }
  function sendHost(type, payload) {
    if (!A.frame || !A.frame.contentWindow) return;
    try { A.frame.contentWindow.postMessage({ source: 'sparky-host', type: type, payload: payload || {} }, '*'); } catch (e) {}
  }
  function feedbackCardInner(attempt, opts) {
    opts = opts || {};
    var verdict = attempt.verdict || (attempt.correct ? 'pass' : 'retry');
    var isPass = verdict === 'pass' || attempt.correct;
    var isPartial = verdict === 'partial';
    var cls = isPass ? 'correct' : 'wrong';
    var title = isPass ? '答对了 · 做得好' : (isPartial ? '再想想 · 差一点' : '再想想 · 还差一点');
    var zh = attempt.error_attribution_zh || attempt.error_attribution || (isPass ? '无（回答正确）' : '待改进');
    var attemptTag = attempt.attempt_index ? ('第 ' + attempt.attempt_index + ' 次提交') : (opts.attemptTag || '教练反馈');
    return '<div class="sp-fb-card ' + cls + '" data-verdict="' + esc(verdict) + '">'
      + '<div class="sp-fb-head"><span class="sp-fb-badge">' + icon(isPass ? 'check' : 'x') + '</span>'
      + '<span class="sp-fb-verdict">' + esc(title) + '</span><span class="sp-fb-tag">' + esc(attemptTag) + '</span></div>'
      + '<div class="sp-fb-attr">归因：<b>' + esc(zh) + '</b></div>'
      + '<div class="sp-fb-body">' + esc(attempt.feedback || (isPass ? '回答正确。' : '回答还不正确，请修改后再提交。')) + '</div>'
      + (attempt.next_step ? '<div class="sp-fb-next">下一步：' + esc(attempt.next_step) + '</div>' : '')
      + '</div>';
  }
  function showFallbackFeedback(attempt) {
    var box = A.root && A.root.querySelector('#ag-fb-fallback');
    if (!box) return;
    box.hidden = false;
    box.setAttribute('data-verdict', attempt.verdict || 'retry');
    box.innerHTML = feedbackCardInner(attempt, { attemptTag: '教练反馈' });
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
    box.innerHTML = '<span class="ag-badge warn">已降级 · 可读教学卡</span>'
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
          try { iframe.contentWindow.postMessage({ source: 'sparky-host', type: 'init', payload: { theme: 'paper', contract: 'agent-page-1' } }, '*'); iframe.contentWindow.postMessage({ source: 'sparky-host', type: 'probe', payload: {} }, '*'); } catch (e) {}
          clearTimeout(finishTimer);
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
    opts = opts || {};
    var isLocal = !!opts.localRevision;
    var rev = roundInfo && Number(roundInfo.total_revisions || candidate.total_revisions || 0);
    var msg = opts.message || (isLocal ? '正在按你的反馈调整本页…' : (candidate.unit_id ? '正在生成第 ' + (A.stateView && A.stateView.payload && A.stateView.payload.step_seq ? A.stateView.payload.step_seq : 1) + ' 步教案…' : '正在准备学习步骤…'));
    var stage = opts.stage || (isLocal ? 'revise' : 'generate');
    if (roundInfo && roundInfo.reviewer_called === false && /版式/.test(roundInfo.summary || '')) { stage = 'repair'; msg = roundInfo.summary; }
    if (roundInfo && Number(roundInfo.issues_count || 0) > 0 && roundInfo.reviewer_called !== false) {
      stage = 'revise';
      msg = '专家提出 ' + Number(roundInfo.issues_count || 0) + ' 条修改意见，正在自动修订（第 ' + Math.max(1, rev) + ' 轮）…';
    }
    var kind = opts.kind || (A.progress && A.progress.kind) || (isLocal || A.view === 'step' ? 'lesson' : 'plan');
    if (!A.progress || A.progress.stepLabel !== (opts.stepLabel || A.progress.stepLabel)) {
      startProgress({ stage: stage, kind: kind, title: opts.title || '正在准备学习步骤', message: msg, stepLabel: opts.stepLabel || '第 1 步', retry: stage === 'revise' || stage === 'repair' });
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
      progressForAudit(cur, opts, opts.reviewInfo);
      var stLabel = opts.stepLabel || (A.progress && A.progress.stepLabel) || '第 1 步';
      var localFlag = !!opts.localRevision || !!cur.local_revision;
      var stageForReview = localFlag ? 'revise' : (cur.review_round > 0 ? 'revise' : 'review');
      var msg = '专家正在审校页面内容、答案键与首屏版式…';
      if (localFlag) msg = '专家正在审校修订后的页面…';
      if (cur.review_round > 0) msg = '专家正在审校修订后的页面（第 ' + (cur.review_round + 1) + ' 轮）…';
      if (opts.reviewInfo && opts.reviewInfo.reviewer_called !== false && Number(opts.reviewInfo.issues_count || 0) > 0) {
        msg = '专家提出 ' + Number(opts.reviewInfo.issues_count || 1) + ' 条修改意见，正在自动修订（第 ' + Math.max(1, Number(opts.reviewInfo.total_revisions || cur.review_round || 1)) + ' 轮）…';
      }
      updateProgress(msg, stageForReview, { retry: false });
      var audited = await renderCandidateInHiddenIframe(cur);
      if (g !== A.flowGen) return null;
      var probe = audited.probe || {};
      var rc = evalRenderChecks(probe, audited.ready, audited.loadError);
      var view;
      try {
        if (!audited.ready || audited.loadError || rc.hard.length > 0) {
          var reasonText = rc.hard.join('; ') || audited.loadError || '页面加载异常';
          progressForAudit(cur, Object.assign({}, opts, { stage: 'repair', title: '正在微调版式', message: '版式/渲染检查未通过（' + cut(reasonText, 80) + '），正在自动修订…' }), { reviewer_called: false, summary: reasonText });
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
        if (reviewInfo && reviewInfo.summary) addProgressHistory(reviewInfo.summary);
        continue;
      }
      if (view.kind === 'step') {
        var wasRev = !!opts.localRevision;
        renderStep(view.payload, { resume: !!opts.resume });
        if (wasRev) runToast('已换用新讲法重新讲这一页 · 本步要点不变', 3000);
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
    startProgress({ stage: 'research', kind: 'plan', title: '正在梳理「' + cut(currentStateView().goal || currentStateView().active || '新方向', 18) + '」的学习路线', message: '正在联网检索可靠来源（不可用时基于模型知识）并生成计划…', stepLabel: '准备学习计划' });
    try {
      var view = await safeCall('agent_start', {});
      if (g !== A.flowGen) return;
      if (!view || !view.exists) { throw new Error('未生成学习计划'); }
      if (view.kind === 'plan') renderPlan(view);
      else showView(view);
    } catch (e) {
      if (g !== A.flowGen) return;
      if (isCancelled(e)) { renderCancelled('已取消本次计划生成。'); return; }
      renderError('生成学习计划失败：' + errText(e), startFlow, { title: '这次没准备好，记录不会丢' });
    }
  }

  async function sendPlanFeedback() {
    if (A.busy) return;
    var input = A.root.querySelector('#agent-plan-feedback-input');
    var text = String((input && input.value) || A.planFeedbackText || '').trim();
    if (!text) { toast('请先写下你对计划的反馈'); return; }
    A.planFeedbackText = text;
    A.busy = true;
    A.planBusy = true;
    A.planError = '';
    renderPlan(A.stateView);
    try {
      var view = await safeCall('agent_plan_feedback', { feedback: text });
      A.busy = false; A.planBusy = false;
      A.planFeedbackText = '';
      if (view && view.kind === 'plan') {
        renderPlan(view);
      } else { showView(view); }
    } catch (e) {
      A.busy = false; A.planBusy = false;
      if (isCancelled(e)) { renderCancelled('已取消计划修订。'); return; }
      A.planError = '这次修订没有成功，原计划仍然保留。可以再试一次或换个说法。';
      renderPlan(A.stateView);
    }
  }

  async function selectPlanVersion(ver) {
    if (A.busy) return;
    A.busy = true;
    try {
      var view = await safeCall('agent_plan_view', { version: Number(ver) });
      A.busy = false;
      if (view && view.kind === 'plan') { A.planError = ''; renderPlan(view); }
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
      renderError('确认计划失败：' + errText(e), function () { renderPlan(A.stateView); }, { title: '这次没准备好，记录不会丢' });
    }
  }

  async function generateStepFlow() {
    clearTimers();
    var g = (A.flowGen = (A.flowGen || 0) + 1);
    A.busy = true;
    var stepLabel = '第 1 步';
    startProgress({ stage: 'generate', kind: 'lesson', title: '正在搭建第 1 步课堂', message: '正在生成第 1 步教案…', stepLabel: stepLabel });
    try {
      var view = await safeCall('agent_generate_step', {});
      if (g !== A.flowGen) return;
      A.busy = false;
      if (!view) throw new Error('后端没有返回步骤');
      if (view.kind === 'needs_audit') {
        var payload = view.payload || {};
        var cand = payload.candidate || {};
        var sl = '第 ' + (payload.step_seq || 1) + ' 步';
        await auditAndReviewLoop(cand, { stepLabel: sl, stage: 'generate', kind: 'lesson', title: '正在搭建' + sl + '课堂', message: '正在生成第 ' + (payload.step_seq || 1) + ' 步教案…' });
      } else if (view.kind === 'step') {
        renderStep(view.payload, {});
      } else if (view.kind === 'done') {
        renderDone(view.payload);
      } else {
        showView(view);
      }
    } catch (e) {
      if (g !== A.flowGen) { A.busy = false; return; }
      A.busy = false;
      if (isCancelled(e)) { renderCancelled('已取消本次生成。'); return; }
      renderError('生成学习步骤失败：' + errText(e), generateStepFlow, { title: '这一步准备得比预期久' });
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
    var nextN = ((A.step && A.step.step_seq) || 1) + 1;
    var nextLabel = '第 ' + nextN + ' 步';
    startProgress({ stage: 'generate', kind: 'lesson', title: '正在搭建' + nextLabel + '课堂', message: '正在生成' + nextLabel + '教案…', stepLabel: nextLabel });
    try {
      var view = await safeCall('agent_generate_step', {});
      if (g !== A.flowGen) return;
      A.busy = false;
      if (!view) throw new Error('后端没有返回步骤');
      if (view.kind === 'needs_audit') {
        var payload = view.payload || {};
        await auditAndReviewLoop(payload.candidate || {}, { stepLabel: '第 ' + (payload.step_seq || nextN) + ' 步', stage: 'generate', kind: 'lesson', title: '正在搭建第 ' + (payload.step_seq || nextN) + ' 步课堂', message: '正在生成第 ' + (payload.step_seq || nextN) + ' 步教案…' });
      } else if (view.kind === 'step') renderStep(view.payload, {});
      else if (view.kind === 'done') renderDone(view.payload);
      else showView(view);
    } catch (e) {
      if (g !== A.flowGen) { A.busy = false; return; }
      A.busy = false;
      if (isCancelled(e)) { renderCancelled('已取消下一步生成。'); return; }
      renderError('生成下一步失败：' + errText(e), nextStepFlow, { title: '这一步准备得比预期久' });
    }
  }

  // ---------------------------------------------------------------- step interactions
  function onAuditOrDisplayProbe(probe) {
    A.probe = probe;
    var rc = evalRenderChecks(probe, true, '');
    var pt = A.root && A.root.querySelector('#ag-render-check');
    if (pt) pt.textContent = rc.ok ? (rc.warnings.length ? rc.warnings.length + ' 项版式提示' : '') : ('渲染警告：' + rc.hard.join(', '));
    if (!rc.ok && A.step && !A.hostFallback && !A.revBusy && !A.busy) {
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
    else if (d.type === 'resize') { /* host keeps stable first-screen frame */ }
  }
  function onPageReady(payload) {
    if (A.frameReady) return;
    A.frameReady = true;
    if (A.readyTimer) { clearTimeout(A.readyTimer); A.readyTimer = null; }
    var loading = A.root && A.root.querySelector('#ag-page-loading');
    if (loading) loading.hidden = true;
    setStatus('ready', A.step && A.step.degraded ? '已降级为简版页面 · 已就绪' : '页面已就绪 · 已通过独立专家审校');
    sendHost('init', { theme: 'paper', contract: 'agent-page-1' });
    sendHost('probe', {});
    if (A.currentStepOpts && A.currentStepOpts.resume && A.lastFeedback) {
      sendGraderFeedback(A.lastFeedback);
    }
  }
  function sendGraderFeedback(fb) {
    if (!fb) return;
    hideFallbackFeedback();
    var attempt = {
      attempt_id: fb.attempt_id || '',
      attempt_index: fb.attempt_index || A.attempts.length || undefined,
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
    } else if (name === 'request_revision') {
      openReviseSheet();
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
      if (pb && res.progress) pb.textContent = (res.progress.done || 0) + '/' + Math.max(res.progress.total || 1, 1);
      setStatus(attempt.correct ? 'ready' : 'warn', attempt.correct ? '批改完成 · 通过（反馈已渲染在页面内）' : '批改完成 · 再试一次（反馈已渲染在页面内）');
      updateAttemptsUi();
      sendGraderFeedback(attempt);
    } catch (e) {
      A.grading = false;
      if (isCancelled(e)) { setStatus('warn', '已取消批改'); toast('已取消批改'); updateAttemptsUi(); return; }
      setStatus('warn', '批改暂时没有响应，可以稍后再试');
      toast('批改暂时没有响应');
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

  function openReviseBusy(text, title) {
    A.revSheet = A.revSheet || { open: true, chip: '没听懂', text: text || '', error: '' };
    A.revSheet.open = true;
    A.revSheet.busy = true;
    A.revSheet.busyTitle = title || '正在按你的反馈调整这一页…';
    A.revSheet.busyMsg = text || '正在理解你的反馈…';
    A.revBusy = true;
    paintReviseSheet();
  }
  async function handleLearnerFeedback(text) {
    if (A.revBusy || A.busy || A.grading) return;
    A.revBusy = true;
    A.attemptsBeforeRev = A.attempts.slice();
    openReviseBusy('正在理解你的反馈…');
    try {
      var view = await safeCall('agent_revise_page', { feedback: text });
      if (!view) throw new Error('修订返回为空');
      if (view.kind === 'needs_audit') {
        var payload = view.payload || {};
        var ack = payload.ack || '已收到你的反馈，正在调整本页…';
        A.revSheet.busyMsg = ack;
        paintReviseSheet();
        startProgress({ stage: 'revise', kind: 'lesson', title: '正在按你的反馈调整本页', message: ack, stepLabel: '第 ' + ((A.step && A.step.step_seq) || 1) + ' 步', retry: true });
        var stepLabel = '第 ' + ((A.step && A.step.step_seq) || 1) + ' 步';
        await auditAndReviewLoop(payload.candidate || {}, { localRevision: true, stepLabel: stepLabel, stage: 'revise', kind: 'lesson', title: '正在按你的反馈调整本页', message: ack });
      } else if (view.kind === 'step') {
        A.revBusy = false;
        renderStep(view.payload, { resume: false });
        runToast('已换用新讲法重新讲这一页 · 本步要点不变', 3000);
      } else {
        A.revBusy = false;
        showView(view);
      }
    } catch (e) {
      A.revBusy = false;
      if (isCancelled(e)) {
        A.revSheet = { open: true, busy: false, chip: (A.revSheet && A.revSheet.chip) || '没听懂', text: text, error: '' };
        paintReviseSheet();
        setStatus('warn', '已取消本页修订');
      } else {
        A.revSheet = { open: true, busy: false, chip: (A.revSheet && A.revSheet.chip) || '没听懂', text: text, error: '这次没换成，原页面还在。可以再试一次或换个说法。' };
        paintReviseSheet();
        setStatus('warn', '这次没换成，原页面还在');
      }
    }
  }
  async function repairDisplayedPage(rc, probe) {
    if (!A.step || A.revBusy || A.busy) return;
    A.revBusy = true;
    A.busy = true;
    var stepLabel = '第 ' + ((A.step && A.step.step_seq) || 1) + ' 步';
    var msg = '版式/渲染检查未通过：' + cut((rc.hard || []).join('；'), 120);
    startProgress({ stage: 'repair', kind: 'lesson', title: '正在微调版式', message: msg, stepLabel: stepLabel, retry: true });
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
        await auditAndReviewLoop(p.candidate || {}, { stepLabel: stepLabel, stage: 'repair', kind: 'lesson', title: '正在微调版式', message: msg, localRevision: false });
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
    el.innerHTML = '<span class="sp-loading-line"><i></i></span><span class="ag-spinner"></span><span>' + esc(msg) + '</span>';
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
      A.hintsRevealed = Math.max(A.hintsRevealed, Number(r.index || next));
      A.hintsUsed = Math.max(A.hintsUsed, Number(r.used || A.hintsRevealed));
      if (r.text && !A.hints[A.hintsRevealed - 1]) A.hints[A.hintsRevealed - 1] = r.text;
      if (r.label) A.hintLabel = r.label;
      renderHintsPanel();
      var panel = A.root && A.root.querySelector('#ag-hint-panel');
      if (panel && r.label) {
        var head = panel.querySelector('.ag-hint-head span');
        if (head) head.textContent = '提示 · ' + r.label;
      }
      updateHintButton();
      sendHost('hint', { index: r.index, text: r.text, total: r.total, source: r.source, offline: !!r.offline });
    } catch (e) {
      toast('提示暂时不可用：' + cut(errText(e), 50));
    }
  }
  function toggleTheme() {
    A.theme = A.theme === 'light' ? 'paper' : 'light';
    sendHost('theme', { theme: A.theme });
    sendHost('probe', {});
  }
  function resetPage() {
    hideFallbackFeedback();
    sendHost('reset', {});
    sendHost('probe', {});
    setStatus(A.frameReady ? 'ready' : 'loading', A.frameReady ? '已重置本步作答，可重新尝试' : '正在载入学习页面…');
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
      else toast('复盘暂时不可用：' + cut(errText(e), 50));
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
    panel.innerHTML = '<div class="ag-kicker"><span>判后复盘 · ' + esc(src) + '</span><button type="button" class="ag-btn ghost sm" data-agent-act="review-close" aria-label="关闭复盘">' + icon('x') + '</button></div>'
      + '<div style="white-space:pre-wrap;overflow-wrap:anywhere">' + esc(r.text || '') + '</div>';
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
        out.innerHTML = feedbackCardInner(A.lastFeedback, { attemptTag: '教练反馈' });
      }
      updateAttemptsUi();
    } catch (e) {
      if (out) out.textContent = '批改暂时没有响应：' + errText(e);
    }
  }

  // ---------------------------------------------------------------- error/cancelled/done views
  function renderCancelled(msg) {
    clearTimers();
    A.view = 'cancelled';
    A.revSheet = null;
    var html = '<div class="ag-app" data-agent-view="cancelled"><div class="ag-shell">'
      + topbarHtml('<span>已取消</span><b>学习进度仍保留</b>', modeBadgeHtml() + hideBoardBtn())
      + '<div class="sp-center-body"><div class="sp-state-card info">'
      + '<div class="sp-state-head"><span class="sp-state-ic">' + icon('stop') + '</span><h1 class="ag-title">已取消这一步</h1></div>'
      + '<p>' + esc(msg || '已取消本次生成。') + '计划已保存，随时可以从第 1 步重新开始。取消不会留下半成品课堂，也不会产生残缺的学习记录。</p>'
      + '<div class="ag-actions"><button type="button" class="ag-btn primary" data-agent-act="retry-flow">重新开始</button>'
      + '<button type="button" class="ag-btn" data-agent-act="home-entry">回到计划 / 入口</button>'
      + '<button type="button" class="ag-btn ghost" data-agent-act="open-log">看记录</button></div>'
      + '</div></div></div></div>';
    setRootHtml(html);
  }
  function renderError(msg, retryFn, opts) {
    clearTimers();
    opts = opts || {};
    A.view = 'error';
    A.error = msg;
    A.errorRetry = retryFn || null;
    A.errorOpts = opts;
    var isTimeout = /超时|timeout/i.test(String(msg || '') + ' ' + String(opts.title || ''));
    var title = isTimeout ? '这一步准备得比预期久' : (opts.title || '这次没准备好，记录不会丢');
    var html = '<div class="ag-app" data-agent-view="error"><div class="ag-shell">'
      + topbarHtml('<span>状态</span><b>' + esc(title) + '</b>', '<span class="ag-badge warn">需要处理</span>' + modeBadgeHtml() + hideBoardBtn())
      + '<div class="sp-center-body"><div class="sp-state-card warn" role="alert">'
      + '<div class="sp-state-head"><span class="sp-state-ic">' + icon(isTimeout ? 'clock' : 'info') + '</span><h1 class="ag-title">' + esc(title) + '</h1></div>'
      + '<p>可能是网络波动或模型比较忙。已确认的计划与学习记录不会丢；你可以重试，或先回到入口 / 计划。' + (isTimeout ? '超时不会生成不完整的页面。' : '') + '</p>'
      + '<p class="sp-note" data-agent-error-text style="margin-top:2px">' + esc(msg) + '</p>'
      + '<div class="ag-actions"><button type="button" class="ag-btn primary" data-agent-act="retry-flow">' + (isTimeout ? '继续等待' : '再试一次') + '</button>'
      + '<button type="button" class="ag-btn" data-agent-act="home-entry">回到入口</button>'
      + '<button type="button" class="ag-btn ghost" data-agent-act="open-log">看记录</button></div>'
      + '</div></div></div></div>';
    setRootHtml(html);
  }
  function renderDone(payload) {
    clearTimers();
    A.view = 'done';
    A.done = payload || {};
    A.revSheet = null;
    var prog = payload.progress || {};
    var items = (prog.items || []).map(function (it) {
      var cls = it.state === 'x' ? 'done' : (it.state === 's' ? 'skip' : '');
      var mk = it.state === 'x' ? '✓' : (it.state === 's' ? '↷' : (it.state === '·' ? '•' : '○'));
      return '<div class="ag-item ' + cls + '"><span class="mk">' + esc(mk) + '</span><span>' + esc(it.text || '') + '</span></div>';
    }).join('');
    var html = '<div class="ag-app" data-agent-view="done"><div class="ag-shell">'
      + topbarHtml('<span>学习完成</span><b>' + esc(currentStateView().active || '本轮计划') + '</b>', '<span class="ag-badge pass">计划完成</span>' + modeBadgeHtml() + hideBoardBtn())
      + '<div class="ag-done"><div class="sp-state-card pass">'
      + '<div class="sp-state-head"><span class="sp-state-ic">' + icon('check') + '</span><h1 class="ag-title">这一轮学习计划已完成</h1></div>'
      + '<p>' + esc(payload.summary || '可以查看记录 / 报告，或回到计划继续反馈调整。') + '</p>'
      + '<div class="ag-card"><div class="ag-kicker">进度 ' + esc((prog.done || 0) + '/' + (prog.total || 0)) + '</div><div class="ag-items">' + (items || '<div class="sp-note">暂无地图项</div>') + '</div></div>'
      + '<div class="ag-actions"><button type="button" class="ag-btn primary" data-agent-act="open-log">查看记录 / 报告 / 导出</button><button type="button" class="ag-btn" data-agent-act="open-providers">模型设置</button></div>'
      + '</div></div></div></div>';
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
      startProgress({ stage: 'generate', kind: 'lesson', title: '正在搭建第 ' + (p.step_seq || 1) + ' 步课堂', message: '正在继续未完成的页面审校…', stepLabel: '第 ' + (p.step_seq || 1) + ' 步' });
      auditAndReviewLoop(p.candidate || {}, { stepLabel: '第 ' + (p.step_seq || 1) + ' 步', resume: true, localRevision: !!p.local_revision });
    }
    else if (view.kind === 'confirmed') {
      startProgress({ stage: 'generate', kind: 'lesson', title: '正在搭建第 1 步课堂', message: '计划已确认，正在生成第 1 步教案…', stepLabel: '第 1 步' });
      generateStepFlow();
    } else if (view.kind === 'planning') {
      startFlow();
    } else if (view.kind === 'done') renderDone(view.payload || {});
    else if (view.kind === 'none' || !view.exists) {
      var st = currentStateView();
      if (st.has_direction) renderDirectionHome();
      else if (st.has_key && !st.offline) renderEntry();
      else renderOffline();
    } else renderError('未知的 Agent 状态：' + view.kind, startFlow, {});
  }
  function deactivateAndLegacy() {
    var st = currentStateView();
    if (st.has_direction) renderDirectionHome();
    else if (st.has_key && !st.offline) renderEntry();
    else renderOffline();
  }

  async function backToPlan() {
    if (A.busy) return;
    A.busy = true;
    try {
      var ver = (A.planView && (A.planView.viewing_version || A.planView.version)) || 1;
      var view = await safeCall('agent_plan_view', { version: Number(ver) });
      A.busy = false;
      if (view && view.kind === 'plan') { A.planError = ''; renderPlan(view); }
      else {
        var sv = await safeCall('agent_state', {});
        if (sv && sv.kind === 'plan') renderPlan(sv); else showView(sv);
      }
    } catch (e) { A.busy = false; toast(errText(e)); }
  }

  // ---------------------------------------------------------------- click/input handlers
  function onClick(ev) {
    var el = ev.target && ev.target.closest ? ev.target.closest('[data-agent-act]') : null;
    if (!el || !A.root.contains(el)) return;
    ev.stopPropagation();
    ev.preventDefault();
    var act = el.getAttribute('data-agent-act');
    if (act === 'entry-chip') {
      var txt = el.getAttribute('data-text') || '';
      var inp = A.root.querySelector('#agent-entry-input');
      if (inp) { inp.value = txt; A.entryText = txt; try { inp.focus(); } catch (e) {} }
      return;
    }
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
    if (act === 'reconnect') {
      var pr = A.opts.refreshState ? A.opts.refreshState() : Promise.resolve();
      Promise.resolve(pr).then(function () { restoreFromState(true); toast('已尝试重新连接'); }, function () { toast('暂时仍连不上，稍后再试'); });
      return;
    }
    if (act === 'plan-chip') {
      var t = el.getAttribute('data-text') || '';
      var input = A.root.querySelector('#agent-plan-feedback-input');
      if (input) {
        var cur = String(input.value || '').trim();
        input.value = cur ? (cur.indexOf(t) >= 0 ? cur : cur + '，' + t) : t;
        A.planFeedbackText = input.value;
        input.focus();
      }
      return;
    }
    if (act === 'plan-version' || act === 'plan-back-latest') { selectPlanVersion(el.getAttribute('data-version')); return; }
    if (act === 'send-plan-feedback') { sendPlanFeedback(); return; }
    if (act === 'confirm-plan') { if (!el.disabled) confirmPlan(el.getAttribute('data-version') || (A.planView && A.planView.viewing_version) || 1); return; }
    if (act === 'back-plan') { backToPlan(); return; }
    if (act === 'size-mode') {
      var m = el.getAttribute('data-mode') || 'standard';
      if (['compact', 'standard', 'fullscreen'].indexOf(m) < 0) return;
      A.stepSizeMode = m;
      if (window.F && F.prefsSet) F.prefsSet({ sizeMode: m });
      var sh = A.root.querySelector('.ag-shell');
      if (sh) {
        sh.classList.remove('size-compact', 'size-standard', 'size-fullscreen');
        sh.classList.add('size-' + m);
        sh.setAttribute('data-size', m);
      }
      var segs = A.root.querySelectorAll('[data-agent-act="size-mode"]');
      for (var si = 0; si < segs.length; si++) segs[si].classList.toggle('on', segs[si].getAttribute('data-mode') === m);
      fit();
      return;
    }
    if (act === 'revise') { openReviseSheet(); return; }
    if (act === 'rev-chip') {
      if (!A.revSheet) return;
      var chipTxt = el.getAttribute('data-text') || '';
      A.revSheet.chip = chipTxt;
      var rin = A.root.querySelector('#agent-revise-input');
      if (rin && !String(rin.value || '').trim()) { rin.value = chipTxt; A.revSheet.text = chipTxt; }
      paintReviseSheet();
      return;
    }
    if (act === 'rev-cancel') { closeReviseSheet(); return; }
    if (act === 'rev-submit') {
      if (!A.revSheet || A.revSheet.busy) return;
      var rinp = A.root.querySelector('#agent-revise-input');
      var rtext = String((rinp && rinp.value) || A.revSheet.text || A.revSheet.chip || '').trim();
      if (!rtext) { toast('先说说想怎么调整这一页'); return; }
      A.revSheet.text = rtext;
      handleLearnerFeedback(rtext);
      return;
    }
    if (act === 'hint') { requestHint(); return; }
    if (act === 'hint-next') { requestHint(); return; }
    if (act === 'hint-close') { A.hintsOpen = false; renderHintsPanel(); return; }
    if (act === 'review-close') { A.reviewOpen = false; renderReviewPanel(); return; }
    if (act === 'theme') { toggleTheme(); return; }
    if (act === 'reset') { resetPage(); toast('已重置本步作答'); return; }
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
    } else if (t.id === 'agent-revise-input') {
      if (A.revSheet) A.revSheet.text = t.value;
    } else if (t.getAttribute('data-field') === 'ask') {
      A.entryText = t.value;
    }
  }
  function handleEscape() {
    if (!A || !A.active) return false;
    if (A.revSheet && A.revSheet.open) { closeReviseSheet(); return true; }
    if (A.reviewOpen) { A.reviewOpen = false; renderReviewPanel(); return true; }
    if (A.hintsOpen) { A.hintsOpen = false; renderHintsPanel(); return true; }
    return false;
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
      if (ev.key === 'Escape') {
        if (handleEscape()) { ev.preventDefault(); ev.stopPropagation(); return; }
      }
      if (ev.key === 'Enter' && !ev.shiftKey && ev.target && ev.target.getAttribute && ev.target.getAttribute('data-field') === 'ask') {
        ev.preventDefault();
        startFromEntry();
      }
      if (ev.key === 'Enter' && ev.target && ev.target.id === 'agent-plan-feedback-input') {
        ev.preventDefault();
        sendPlanFeedback();
      }
      if (ev.key === 'Enter' && ev.target && ev.target.id === 'agent-revise-input') {
        ev.preventDefault();
        if (A.revSheet && !A.revSheet.busy) {
          var txt = String(ev.target.value || '').trim();
          if (txt) { A.revSheet.text = txt; handleLearnerFeedback(txt); }
        }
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
      handleEscape: handleEscape,
      __state: function () { return A; }
    };
  }

  window.AgentUI = { init: init };
})();

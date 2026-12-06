pub const PAGE: &str = r####"<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>Cavo 虚拟设备控制台</title>
  <style>
    *{box-sizing:border-box}body{margin:0;background:#f6f6f7;color:#25292b;font:13px/1.5 "Avenir Next","PingFang SC","Microsoft YaHei",sans-serif}body[data-mode=dark]{background:#181c1e;color:#eaf0f1;color-scheme:dark}button,input,select{font:inherit}button,select{cursor:pointer}button{touch-action:manipulation}button:disabled{cursor:not-allowed;opacity:.38}button:focus-visible,input:focus-visible,select:focus-visible{outline:3px solid var(--accent-ink,#4e57bd);outline-offset:3px}button:not(:disabled):active{transform:translateY(2px);box-shadow:none!important}
    .stage{min-height:100vh;padding:24px;display:grid;place-items:center;overflow:auto}.console{--paper:#f6f6f7;--surface:#ffffff;--inset:#f1f3f4;--workspace:#edf0f1;--ink:#25292b;--muted:#687275;--line:#e1e5e7;--accent:#6c8cff;--action-fill:linear-gradient(90deg,#6c8cff 0%,#b18cff 100%);--on-accent:#141827;--accent-ink:#4e57bd;--brand:#6c8cff;--soft:#eff0ff;--good:#236444;--bad:#b5373d;--warn:#8a591c;--machine:#bac6b8;--metal:#dde3d8;--bed:#e8e5dc;--grid:#c9c9ba;--wood:#d3b284;--engrave:#684b2d;--screen:#e7edef;--shadow:#152b3218;width:min(1400px,100%);min-height:760px;display:flex;flex-direction:column;overflow:hidden;border:1px solid var(--line);border-radius:18px;background:var(--paper);color:var(--ink);box-shadow:0 18px 50px #1c30251a;position:relative}.console[data-mode=dark]{--paper:#181c1e;--surface:#22282b;--inset:#2b3236;--workspace:#15191b;--ink:#eaf0f1;--muted:#a3b0b5;--line:#3a4448;--good:#92d4aa;--bad:#ffadb2;--warn:#ebc48b;--machine:#4b5f50;--metal:#6b7b68;--bed:#74776b;--grid:#535c50;--screen:#1b272b;--shadow:#0005}
    .product-header{display:flex;align-items:center;gap:18px;padding:21px 26px;border-bottom:1px solid var(--line);background:var(--surface)}.identity{min-width:0}.eyebrow{font-size:10px;letter-spacing:.14em;color:var(--muted);font-weight:600}.name{color:var(--ink);font-size:22px;letter-spacing:-.04em;font-weight:600;overflow-wrap:anywhere}.identity small{display:block;color:var(--muted);font-size:11px}.status-led{display:inline-block;width:7px;height:7px;border-radius:50%;background:var(--muted);margin-right:7px;vertical-align:1px}.status-led.on{background:var(--good);box-shadow:0 0 0 3px color-mix(in srgb,var(--good) 13%,transparent)}.status-led.warn{background:var(--warn)}.status-led.error{background:var(--bad)}.connections{margin-left:auto;display:flex;gap:22px}.connections b{font-size:12px;font-weight:500}.connections small{font-size:10px;display:block;color:var(--muted);padding-left:14px}.button{border:1px solid var(--line);background:var(--surface);color:var(--ink);padding:9px 13px;border-radius:8px;font-weight:500;white-space:nowrap;transition:transform 110ms ease,background 140ms ease,box-shadow 140ms ease}.button.primary{background:var(--action-fill,var(--accent));border-color:var(--accent-ink);color:var(--on-accent)}.button.danger{background:var(--bad);border-color:var(--bad);color:var(--surface)}.button.quiet{background:transparent}.binding-strip{display:flex;gap:22px;padding:9px 26px;border-bottom:1px solid var(--line);align-items:center;color:var(--muted);font-size:11px}.binding-strip b{color:var(--ink);font-weight:500}.binding-strip .simulated{margin-left:auto;color:var(--accent-ink);font-size:10px;letter-spacing:.06em}
    .workspace{display:grid;grid-template-columns:minmax(420px,1fr) 335px;flex:1;min-height:0}.machine-room{min-height:0;position:relative;display:flex;flex-direction:column;padding:20px 28px 12px;background:radial-gradient(ellipse at 45% 20%,color-mix(in srgb,var(--surface) 80%,transparent),transparent 70%),var(--inset);overflow:hidden}.section-heading{display:flex;align-items:center;gap:9px;font-size:12px;font-weight:600;margin:0}.section-heading small{margin-left:auto;font-size:10px;color:var(--muted);font-weight:400}.machine-stage{position:relative;flex:1;min-height:390px;display:grid;place-items:center}.machine{width:min(100%,510px);max-height:100%;aspect-ratio:1.12;position:relative;filter:drop-shadow(0 14px 12px var(--shadow))}.machine-frame{position:absolute;inset:6% 2% 6%;border:13px solid var(--machine);border-radius:13px;background:var(--metal);box-shadow:inset 0 0 0 2px color-mix(in srgb,var(--ink) 16%,transparent),0 2px 0 var(--line)}.machine-frame:before,.machine-frame:after{content:"";position:absolute;width:6px;top:5%;bottom:5%;background:repeating-linear-gradient(0deg,var(--machine) 0 3px,var(--line) 3px 5px);border-radius:5px;left:10px}.machine-frame:after{left:auto;right:10px}.machine-bed{position:absolute;inset:10% 10% 13%;width:80%;height:77%;overflow:visible}.bed-fill{fill:var(--bed)}.grid-line{stroke:var(--grid);stroke-width:.6}.frame-line{fill:none;stroke:var(--ink);stroke-opacity:.2;stroke-width:1}.machine-bed text{font-family:"Avenir Next","PingFang SC",sans-serif;fill:var(--muted);font-size:9px}.workpiece{fill:var(--wood);stroke:#a88658;stroke-width:1}.wood-grain{fill:none;stroke:#9b784b;stroke-width:.4;opacity:.3}.engraving{fill:none;stroke:var(--engrave);stroke-width:1.3}.art-title{font-family:"Songti SC",serif!important;font-size:12px!important;fill:var(--engrave)!important;font-weight:600}.travel-guide{stroke:var(--accent);stroke-width:.7;stroke-dasharray:3 4;opacity:.45}.carriage{fill:var(--machine);stroke:var(--line);stroke-width:1}.head-block{fill:var(--ink)}.head-light{fill:var(--accent)}.head-target{stroke:var(--accent);stroke-width:1;fill:none}.axis-labels{position:absolute;bottom:1%;left:11%;right:11%;display:flex;justify-content:space-between;color:var(--muted);font-size:10px}.camera-unit{position:absolute;right:3%;top:0;border:1px solid var(--line);border-radius:8px;background:var(--surface);width:50px;height:32px;display:grid;place-items:center;transform:rotate(-8deg);box-shadow:0 4px 8px var(--shadow)}.camera-unit:before{content:"";width:17px;height:17px;border:4px solid var(--ink);background:var(--accent);border-radius:50%;opacity:.35}.camera-unit[data-online=true]:before{opacity:1}.camera-unit:after{content:"";position:absolute;top:30px;width:5px;height:20px;background:var(--machine)}.bed-caption{display:flex;gap:16px;align-items:center;padding:4px 0;color:var(--muted);font-size:11px}.bed-caption b{color:var(--ink);font-weight:500}.bed-caption span:last-child{margin-left:auto}
    .control-panel{padding:22px 24px 15px;border-left:1px solid var(--line);background:var(--surface);overflow:auto;min-height:0}.readout{background:var(--screen);border:1px solid var(--line);border-radius:8px;padding:12px 15px;margin:12px 0 10px;box-shadow:inset 0 2px 5px var(--shadow);font-variant-numeric:tabular-nums}.coord{display:flex;align-items:baseline;gap:12px}.coord+.coord{margin-top:3px}.coord label{color:var(--muted);font-size:12px;width:13px}.coord output{font:30px/1.32 "SFMono-Regular",Menlo,Consolas,monospace;letter-spacing:-.06em;flex:1;text-align:right}.coord small{font-size:9px;color:var(--muted)}.home-row{display:flex;align-items:center;justify-content:space-between;gap:10px;font-size:11px}.home-row output{color:var(--warn)}.home-row output[data-home=homed]{color:var(--good)}.home-row output[data-home=failed]{color:var(--bad)}.home-row .button{padding:6px 12px}.motion-controls{display:grid;grid-template-columns:1fr 56px;gap:18px;margin:18px auto 12px;max-width:260px}.dpad{display:grid;grid-template-columns:repeat(3,1fr);gap:6px}.jog-key{border:1px solid var(--line);border-bottom-width:3px;border-radius:9px;background:linear-gradient(var(--surface),var(--inset));color:var(--ink);font-weight:600;font-size:14px;min-height:46px;box-shadow:0 2px 3px var(--shadow);user-select:none;touch-action:none}.jog-key:disabled{box-shadow:none}.jog-key[data-held=true]{transform:translateY(2px);border-bottom-width:1px;background:var(--soft);color:var(--accent);box-shadow:inset 0 2px 3px var(--shadow)}.dpad .north{grid-column:2}.dpad .west{grid-column:1}.dpad .center{display:grid;place-items:center;color:var(--muted);font-size:10px}.dpad .south{grid-column:2}.z-pad{border-left:1px solid var(--line);padding-left:14px;display:grid;grid-template-rows:1fr 22px 1fr;gap:2px;text-align:center;align-items:center}.z-pad .jog-key{height:46px;min-width:42px}.z-pad small{color:var(--muted);font-size:10px}.speed-label{display:flex;align-items:baseline;justify-content:space-between;margin-top:12px;font-size:11px;color:var(--muted)}.speed-label output{color:var(--ink);font-variant-numeric:tabular-nums}input[type=range]{width:100%;accent-color:var(--accent);margin:10px 0 0}.control-hint{font-size:10px;color:var(--muted);margin:8px 0 0;min-height:30px}.separator{height:1px;background:var(--line);margin:17px 0}.camera-status{font-size:11px;display:flex;align-items:center;justify-content:space-between;color:var(--muted)}.camera-status b{color:var(--ink);font-weight:500}
    .job-dock{border-top:1px solid var(--line);background:var(--surface);padding:17px 26px 16px;display:grid;grid-template-columns:minmax(250px,.9fr) minmax(250px,1fr) auto;gap:24px;align-items:center}.job-file strong{font-size:13px;font-weight:600;display:block}.job-url{width:100%;margin-top:7px;border:1px solid var(--line);border-radius:7px;background:var(--paper);color:var(--ink);padding:7px 9px;font:10px/1.4 Menlo,Consolas,monospace}.job-state-head{display:flex;align-items:center;justify-content:space-between;font-size:12px;gap:8px;margin-bottom:9px}.job-state-head output{font:11px Menlo,Consolas,monospace;color:var(--muted)}progress{display:block;width:100%;height:5px;border:0;border-radius:4px;overflow:hidden;background:var(--inset);accent-color:var(--accent)}progress[data-visible=false]{opacity:.28}progress::-webkit-progress-bar{background:var(--inset)}progress::-webkit-progress-value{background:var(--accent)}.job-fine{display:flex;justify-content:space-between;gap:12px;font-size:10px;color:var(--muted);margin-top:7px;min-height:15px}.job-fine span:last-child{font-family:Menlo,Consolas,monospace;overflow-wrap:anywhere;text-align:right}.job-actions{display:flex;gap:7px;align-items:center;flex-wrap:wrap}.job-actions button{min-height:38px}.product-footer{padding:8px 26px;background:var(--paper);border-top:1px solid var(--line);display:flex;align-items:center;gap:12px;font-size:10px;color:var(--muted);min-height:38px}.product-footer output{flex:1}.product-footer .button{padding:3px 8px;font-size:10px}.live-dot{width:5px;height:5px;border-radius:50%;background:var(--muted)}.live-dot.on{background:var(--good)}
    .sheet-backdrop{position:absolute;inset:0;background:#11251b45;z-index:10;display:grid;place-items:center;padding:22px;backdrop-filter:blur(3px)}[hidden]{display:none!important}.claim-sheet{width:405px;max-width:100%;max-height:100%;overflow:auto;background:var(--surface);border:1px solid var(--line);border-radius:18px;padding:28px;box-shadow:0 20px 70px #0003}.sheet-header{display:flex;justify-content:space-between;gap:12px;align-items:flex-start}.claim-sheet h2{font-size:22px;margin:6px 0 0;letter-spacing:-.04em}.claim-sheet p{font-size:12px;color:var(--muted);margin:12px 0}.close-button{border:0;background:var(--inset);color:var(--ink);font-size:18px;border-radius:50%;width:30px;height:30px}.claim-qr{display:block;width:180px;height:180px;margin:18px auto 8px;border:1px solid var(--line);border-radius:10px;background:#fff}.pin-label{text-align:center;color:var(--muted);font-size:11px;margin-top:16px}.pin{display:block;text-align:center;font:32px/1.8 Menlo,Consolas,monospace;letter-spacing:.2em;color:var(--ink);padding-left:.2em}.expiry{text-align:center;color:var(--warn);font-size:11px}.claim-name{padding:10px 0;border-top:1px solid var(--line);display:flex;justify-content:space-between;gap:12px;font-size:11px}.claim-name+.claim-name{border-bottom:1px solid var(--line);margin-bottom:16px}.claim-name b{font-weight:600;overflow-wrap:anywhere;text-align:right}.claim-sheet .button{width:100%;margin-top:7px}.claim-note{font-size:10px!important;text-align:center}.diagnostics{border-top:1px solid var(--line);background:var(--inset);padding:8px 26px;color:var(--muted);font-size:10px}.diagnostics summary{cursor:pointer}.diagnostics pre{max-height:210px;overflow:auto;white-space:pre-wrap;color:var(--ink);font:10px/1.55 Menlo,Consolas,monospace}.sr-only{position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0,0,0,0)}
    @media(max-width:1000px){.stage{padding:14px}.workspace{grid-template-columns:minmax(350px,1fr) 300px}.control-panel{padding:20px}.job-dock{grid-template-columns:1fr 1fr}.job-actions{grid-column:1/-1;justify-content:flex-end}.connections{gap:12px}.product-header{gap:12px}.machine-room{padding:20px}}
    @media(max-width:680px){.stage{padding:0;display:block}.console{min-height:100vh;border:0;border-radius:0}.product-header{flex-wrap:wrap;padding:16px}.identity{flex:1}.name{font-size:19px}.connections{order:3;width:100%;margin:0}.binding-strip{padding:8px 16px;gap:12px;flex-wrap:wrap}.binding-strip .simulated{width:100%;margin:0}.workspace{display:block}.machine-room{height:390px;min-height:390px;padding:15px}.machine-stage{min-height:300px}.machine{height:auto;width:min(100%,345px);aspect-ratio:1.12}.control-panel{border:0;border-top:1px solid var(--line);overflow:visible;padding:16px}.job-dock{display:block;padding:14px 16px}.job-state{margin:15px 0}.job-actions{justify-content:stretch}.job-actions .button{flex:1}.bed-caption{font-size:9px}.product-footer{padding:8px 16px;align-items:flex-start}.diagnostics{padding:8px 16px}.sheet-backdrop{position:fixed}}
    .binding-strip .simulated,.jog-key[data-held=true]{color:var(--accent-ink)}.settings-entry{background:var(--inset);min-height:40px}.appearance-dialog{width:min(420px,calc(100% - 32px));max-height:calc(100dvh - 48px);margin:auto;padding:24px;border:1px solid var(--line);border-radius:18px;background:var(--surface);color:var(--ink);box-shadow:0 20px 70px #0003;overflow:auto}.appearance-dialog::backdrop{background:#10181c45;backdrop-filter:blur(8px)}.appearance-dialog h2{font-size:21px;line-height:1.3;margin:4px 0 0}.appearance-fields{display:grid;gap:12px;margin:24px 0 16px}.appearance-field{display:flex;align-items:center;justify-content:space-between;gap:16px;padding:12px 14px;border-radius:8px;background:var(--paper);font-size:13px}.appearance-field select{min-width:164px;min-height:40px;padding:7px 32px 7px 10px;border:1px solid var(--line);border-radius:8px;background:var(--surface);color:var(--ink)}.appearance-summary{display:flex;align-items:center;gap:10px;padding:12px 14px;border:1px solid var(--line);border-radius:8px}.appearance-swatch{width:18px;height:18px;border-radius:50%;background:var(--brand);box-shadow:inset 0 0 0 1px var(--line)}.appearance-note{margin:14px 0 0;color:var(--muted);font-size:11px}.machine-room{background:radial-gradient(ellipse at 45% 20%,color-mix(in srgb,var(--surface) 80%,transparent),transparent 70%),var(--workspace)}.travel-guide{stroke:var(--accent-ink)}input[type=range]{accent-color:var(--accent-ink)}
    @media(max-width:680px){.connections{order:4}.settings-entry{margin-left:auto}}
    @media(prefers-reduced-motion:reduce){*,*::before,*::after{animation:none!important;transition:none!important;scroll-behavior:auto!important}}
  </style>
</head>
<body>
<main class="stage"><article class="console" id="console" data-mode="light" aria-label="虚拟设备控制台">
  <header class="product-header">
    <div class="identity"><div class="eyebrow">CAVO / VIRTUAL DEVICE</div><div class="name" id="device-name">Cavo Virtual Device</div><small id="device-detail">设备身份读取中</small></div>
    <div class="connections"><div><b id="main-state"><i class="status-led"></i>连接中</b><small>主机链路</small></div><div><b id="camera-state"><i class="status-led"></i>状态未知</b><small>相机运行时</small></div></div>
    <button class="button" id="register" type="button" disabled>读取注册状态</button><button class="button quiet settings-entry" id="open-settings" type="button" aria-haspopup="dialog">设置</button>
  </header>
  <output id="registration-feedback" role="status" aria-live="polite" hidden style="padding:12px 24px;overflow-wrap:anywhere"></output>
  <div class="binding-strip"><span>注册 <b id="registration">读取中</b></span><span>归属 <b id="ownership">读取中</b></span><span>在线 <b id="presence">读取中</b></span><span class="simulated" id="simulation">SIMULATED</span></div>
  <div class="workspace">
    <section class="machine-room" aria-label="设备工作区"><h2 class="section-heading">工作区 <small>400 × 400 mm · 运行时坐标</small></h2><div class="machine-stage"><div class="machine"><div class="machine-frame"></div><div class="camera-unit" id="camera-unit" data-online="false" aria-hidden="true"></div>
      <svg class="machine-bed" viewBox="-30 -18 450 445" role="img" aria-label="虚拟运动台俯视图，设备头位置对应权威坐标">
        <defs><pattern id="bed-grid" width="20" height="20" patternUnits="userSpaceOnUse"><path d="M20 0H0V20" fill="none" class="grid-line"/></pattern></defs><rect width="400" height="400" rx="4" class="bed-fill"/><rect width="400" height="400" fill="url(#bed-grid)"/><path d="M0 0V400H400" class="frame-line"/>
        <g id="ticks"></g><rect x="80" y="260" width="120" height="60" rx="6" class="workpiece"/><path d="M83 272Q116 268 145 273T196 270M83 303Q120 308 150 303T196 305M83 315Q122 312 150 316T195 315" class="wood-grain"/><rect x="85" y="265" width="110" height="50" rx="3" class="engraving"/><path d="M105 306Q110 290 103 275M107 299l-9-4m11-2 7-7m-8 0-9-3m6-2 6-4" class="engraving"/><text x="119" y="293" class="art-title">山野工作室</text><text x="122" y="304" style="font-size:4px;fill:var(--engrave)">MAKE SOMETHING GOOD</text>
        <line id="x-guide" class="travel-guide"/><line id="y-guide" class="travel-guide"/><g id="gantry"><rect x="-12" y="-5" width="424" height="10" rx="3" class="carriage"/><path d="M0 0H400" class="frame-line"/></g><g id="tool-head"><ellipse id="tool-shadow" cx="0" cy="4" rx="13" ry="6" fill="#000" opacity=".12"/><rect x="-13" y="-19" width="26" height="30" rx="4" class="head-block"/><rect x="-7" y="-14" width="14" height="3" rx="1" class="head-light"/><path d="M-3 11h6l-1 6h-4z" class="head-block"/><circle r="21" class="head-target"/><path d="M-26 0h7M19 0h7M0-26v7M0 19v7" class="head-target"/></g>
        <text x="0" y="426">原点 (0, 0)</text><text x="340" y="426">X +</text><text x="-24" y="10">Y +</text>
      </svg><div class="axis-labels"><span id="machine-id">VIRTUAL DEVICE</span><span id="motion-state">等待快照</span></div></div></div><div class="bed-caption"><span>材料 <b>木质铭牌</b></span><span>120 × 60 mm</span><span>设备示意 · 非 CAM 预览</span></div>
    </section>
    <aside class="control-panel" aria-label="轴控与坐标"><h2 class="section-heading">手动轴控 <small>按住移动，松开停止</small></h2><div class="readout" aria-label="设备权威坐标"><div class="coord"><label for="x">X</label><output id="x">0.000</output><small>mm</small></div><div class="coord"><label for="y">Y</label><output id="y">0.000</output><small>mm</small></div><div class="coord"><label for="z">Z</label><output id="z">0.000</output><small>mm</small></div></div>
      <div class="home-row"><output id="home-state" data-home="unknown">未回零</output><button class="button" type="button" id="home" disabled>模拟回零</button></div><div class="motion-controls"><div class="dpad"><button class="jog-key north" type="button" data-axis="y" data-direction="+" aria-label="按住 Y 正向移动">Y+</button><button class="jog-key west" type="button" data-axis="x" data-direction="-" aria-label="按住 X 负向移动">X−</button><span class="center">XY</span><button class="jog-key" type="button" data-axis="x" data-direction="+" aria-label="按住 X 正向移动">X+</button><button class="jog-key south" type="button" data-axis="y" data-direction="-" aria-label="按住 Y 负向移动">Y−</button></div><div class="z-pad"><button class="jog-key" type="button" data-axis="z" data-direction="+" aria-label="按住 Z 正向移动">Z+</button><small>Z</small><button class="jog-key" type="button" data-axis="z" data-direction="-" aria-label="按住 Z 负向移动">Z−</button></div></div>
      <div><label class="speed-label" for="feed">点动速度 <output id="feed-label">1200 mm/min</output></label><input id="feed" type="range" min="300" max="2400" value="1200" step="300"></div><p class="control-hint" id="control-hint">坐标为零不代表已回零；请以回零状态为准。</p><div class="separator"></div><div class="camera-status"><span>材料相机</span><b id="camera-detail">读取中</b></div><p class="control-hint">相机显示 C runtime 状态；当前接口不把能力标记冒充 MQTT 在线证据。</p>
    </aside>
  </div>
  <section class="job-dock" aria-label="当前设备唯一作业"><div class="job-file"><div class="eyebrow">CURRENT JOB / REAL ARTIFACT</div><strong id="job-file-name">等待真实 G-code 下载地址</strong><label class="sr-only" for="job-url">G-code 下载地址</label><input class="job-url" id="job-url" type="url" placeholder="http://127.0.0.1:9000/job.gcode" autocomplete="off"></div><div class="job-state"><div class="job-state-head"><strong id="job-phase">尚无作业</strong><output id="job-value">—</output></div><progress id="job-progress" max="100" value="0" data-visible="false" aria-label="当前设备作业进度"></progress><div class="job-fine"><span id="job-meta">等待下载</span><span id="job-id">无作业</span></div></div><div class="job-actions"><button type="button" class="button" id="download" disabled>下载</button><button type="button" class="button" id="load" disabled>装载</button><button type="button" class="button primary" id="start" disabled>启动作业</button><button type="button" class="button danger" id="stop" disabled>停止</button></div></section>
  <footer class="product-footer"><span class="live-dot" id="live-dot" aria-hidden="true"></span><output id="command-status" role="status" aria-live="polite">正在连接本机面板…</output><button type="button" class="button quiet" id="snapshot">刷新状态</button></footer>
  <details class="diagnostics"><summary>权威快照与能力诊断</summary><pre id="raw">{}</pre></details>
  <dialog class="appearance-dialog" id="appearance-dialog" aria-labelledby="appearance-title" aria-describedby="appearance-note"><div class="sheet-header"><div><div class="eyebrow">设置</div><h2 id="appearance-title">外观</h2></div><button class="close-button" type="button" id="close-settings" aria-label="关闭设置">×</button></div><div class="appearance-fields"><label class="appearance-field" for="mode"><span>明暗模式</span><select id="mode"><option value="light">浅色 · Light</option><option value="dark">深色 · Dark</option></select></label><label class="appearance-field" for="palette"><span>主题色</span><select id="palette"><option value="laser">蓝紫激光渐变 · 默认</option><option value="gradient">蓝紫红激光渐变</option><option value="lavender">柔紫</option><option value="tiffany">蒂芙尼蓝</option><option value="orange">亮暖橙</option><option value="apricot">透亮杏橙</option><option value="yellow">琥珀黄</option><option value="cabernet">赤霞珠红</option><option value="glacier">冰川蓝 · V1</option><option value="blue">清蓝</option><option value="teal">湖青</option><option value="green">松绿</option><option value="coral">莓红</option></select></label></div><div class="appearance-summary"><span class="appearance-swatch" aria-hidden="true"></span><output id="appearance-summary" aria-live="polite"></output></div><p class="appearance-note" id="appearance-note">更改立即生效并保存在本机。浅色与深色分别记住各自的主题色。</p></dialog>
  <div id="claim-overlay" class="sheet-backdrop" hidden><section class="claim-sheet" role="dialog" aria-modal="true" aria-labelledby="claim-title"><div class="sheet-header"><div><div class="eyebrow">DEVICE CLAIM</div><h2 id="claim-title">用手机认领设备</h2></div><button class="close-button" type="button" id="close-claim" aria-label="关闭认领面板">×</button></div><p>在 Maker 的“设备”中扫描 Cloud 认领码，或输入同一响应签发的 PIN，并核对设备名称。</p><img class="claim-qr" id="claim-qr" alt="设备 Cloud 认领二维码"><div class="pin-label">认领 PIN</div><output class="pin" id="claim-pin">—</output><div class="expiry" id="claim-expiry"></div><div class="claim-name"><span>设备 ID</span><b id="claim-device-id"></b></div><div class="claim-name"><span>设备名称</span><b id="claim-device-name"></b></div><button type="button" class="button" id="refresh-claim">重新签发 PIN 与二维码</button><p class="claim-note">二维码只含 Cloud origin、设备 ID、短期 token 与有效期；不含 PIN、JWT 或长期设备密钥。</p></section></div>
</article></main>
<script>
(() => {
  const $ = id => document.getElementById(id);
  const phaseNames = {empty:'尚无作业',downloading:'下载中',downloaded:'已下载',loading:'装载中',loaded:'已装载',running:'运行中',finished:'已完成',cancelled:'已停止',failed:'失败'};
  const homeNames = {unknown:'未回零',homing:'回零中',homed:'已模拟回零',failed:'回零失败'};
  const cameraNames = {idle:'空闲',capturing:'拍摄中',uploading:'上传中',ready:'图像就绪',cancelled:'已取消',failed:'失败'};
  const paletteNames = {laser:'蓝紫激光渐变',gradient:'蓝紫红激光渐变',lavender:'柔紫',tiffany:'蒂芙尼蓝',orange:'亮暖橙',apricot:'透亮杏橙',yellow:'琥珀黄',cabernet:'赤霞珠红',glacier:'冰川蓝 · V1',blue:'清蓝',teal:'湖青',green:'松绿',coral:'莓红'};
  const palettes={"laser":{"light":{"brand":"#6C8CFF","accent":"#4E57BD","button":"#6C8CFF","onButton":"#141827","tint":"#EFF0FF","fill":"linear-gradient(90deg,#6C8CFF 0%,#B18CFF 100%)"},"dark":{"brand":"#6C8CFF","accent":"#9CAFFF","button":"#6C8CFF","onButton":"#141827","tint":"#293249","fill":"linear-gradient(90deg,#6C8CFF 0%,#B18CFF 100%)"}},"gradient":{"light":{"brand":"#6C8CFF","accent":"#4E57BD","button":"#6C8CFF","onButton":"#141827","tint":"#EFF0FF","fill":"linear-gradient(90deg,#6C8CFF 0%,#B18CFF 55%,#FB7185 100%)"},"dark":{"brand":"#6C8CFF","accent":"#9CAFFF","button":"#6C8CFF","onButton":"#141827","tint":"#293249","fill":"linear-gradient(90deg,#6C8CFF 0%,#B18CFF 55%,#FB7185 100%)"}},"lavender":{"light":{"brand":"#B18CFF","accent":"#7250B2","button":"#B18CFF","onButton":"#241735","tint":"#F3EEFC"},"dark":{"brand":"#B18CFF","accent":"#B18CFF","button":"#B18CFF","onButton":"#241735","tint":"#322B43"}},"tiffany":{"light":{"brand":"#81D8D0","accent":"#146E69","button":"#81D8D0","onButton":"#173F3C","tint":"#E5F7F4"},"dark":{"brand":"#81D8D0","accent":"#91E1D9","button":"#81D8D0","onButton":"#173F3C","tint":"#203E3C"}},"orange":{"light":{"brand":"#F28B61","accent":"#A8431B","button":"#F28B61","onButton":"#252A26","tint":"#FFF0E8"},"dark":{"brand":"#F28B61","accent":"#FFB58F","button":"#F28B61","onButton":"#252A26","tint":"#483126"}},"apricot":{"light":{"brand":"#F4A078","accent":"#994216","button":"#F4A078","onButton":"#252A26","tint":"#FFF3E9"},"dark":{"brand":"#F4A078","accent":"#FFD0B6","button":"#F4A078","onButton":"#252A26","tint":"#443129"}},"yellow":{"light":{"brand":"#E5BE3A","accent":"#786008","button":"#E5BE3A","onButton":"#252A26","tint":"#FBF3D8"},"dark":{"brand":"#E5BE3A","accent":"#EBD16C","button":"#E5BE3A","onButton":"#252A26","tint":"#38321D"}},"cabernet":{"light":{"brand":"#75313E","accent":"#75313E","button":"#7A3B42","onButton":"#FFFFFF","tint":"#F6ECEE"},"dark":{"brand":"#E6ABB6","accent":"#E6ABB6","button":"#D28D9A","onButton":"#2A171D","tint":"#3E2B30"}},"glacier":{"light":{"brand":"#276678","accent":"#276678","button":"#4A9DB0","onButton":"#04212A","tint":"rgba(74,157,176,.14)"},"dark":{"brand":"#72D7FF","accent":"#72D7FF","button":"#72D7FF","onButton":"#061016","tint":"rgba(114,215,255,.14)"}},"blue":{"light":{"brand":"#3366ee","accent":"#3366ee","button":"#3366ee","onButton":"#FFFFFF","tint":"#edf2ff"},"dark":{"brand":"#8baaff","accent":"#8baaff","button":"#3366ee","onButton":"#FFFFFF","tint":"#2a3758"}},"teal":{"light":{"brand":"#087e8b","accent":"#087e8b","button":"#087e8b","onButton":"#FFFFFF","tint":"#e7f4f5"},"dark":{"brand":"#61c9d2","accent":"#61c9d2","button":"#087e8b","onButton":"#FFFFFF","tint":"#213f46"}},"green":{"light":{"brand":"#16784b","accent":"#16784b","button":"#16784b","onButton":"#FFFFFF","tint":"#eaf5ee"},"dark":{"brand":"#72cda1","accent":"#72cda1","button":"#16784b","onButton":"#FFFFFF","tint":"#263e32"}},"coral":{"light":{"brand":"#c44458","accent":"#c44458","button":"#c44458","onButton":"#FFFFFF","tint":"#fceef1"},"dark":{"brand":"#ff95a6","accent":"#ff95a6","button":"#c44458","onButton":"#FFFFFF","tint":"#492e38"}}};
  let panel = null, runtime = null, ws = null, serial = 0, activeJog = null, retry = null, previousFocus = null, registrationBusy = false;
  const number = value => Number.isFinite(Number(value)) ? Number(value) : 0;
  const reasonText = reason => typeof reason === 'string' ? reason : reason?.message || reason?.kind || '';
  const supports = method => panel?.supported_methods?.includes(method) === true;
  const socketLive = () => ws?.readyState === WebSocket.OPEN;
  const mainLive = () => socketLive() && panel?.connection_status === 'connected';
  function setLed(element, label, state) { const dot = document.createElement('i'); dot.className = `status-led ${state}`; dot.setAttribute('aria-hidden','true'); element.replaceChildren(dot, document.createTextNode(label)); }
  function tell(text) { $('command-status').textContent = text; }
  function registrationFeedback(text) { const output = $('registration-feedback'); output.hidden = false; output.textContent = text; tell(text); }
  const appearanceKey = 'cavo-panel-appearance-v1';
  const appearance = {mode:'light',colors:{light:'laser',dark:'laser'}};
  let savedAppearance = null, legacyMode = null;
  try { savedAppearance = JSON.parse(localStorage.getItem(appearanceKey)); } catch {}
  try { legacyMode = localStorage.getItem('cavo-panel-theme'); } catch {}
  appearance.mode = [savedAppearance?.mode,legacyMode,matchMedia('(prefers-color-scheme:dark)').matches ? 'dark' : 'light'].find(mode => ['light','dark'].includes(mode)) || 'light';
  for (const mode of ['light','dark']) { const key = savedAppearance?.colors?.[mode] === 'pine' ? 'green' : savedAppearance?.colors?.[mode]; if (Object.prototype.hasOwnProperty.call(palettes,key)) appearance.colors[mode] = key; }
  function setAppearance(save = false) {
    const mode = appearance.mode, key = appearance.colors[mode], theme = palettes[key][mode], root = $('console');
    root.dataset.mode = mode; root.dataset.palette = key; document.body.dataset.mode = mode; $('mode').value = mode; $('palette').value = key;
    for (const [name,value] of [['accent',theme.button],['action-fill',theme.fill||theme.button],['on-accent',theme.onButton],['accent-ink',theme.accent],['brand',theme.brand],['soft',theme.tint]]) root.style.setProperty(`--${name}`,value);
    $('appearance-summary').textContent = `${mode === 'light' ? '浅色' : '深色'} · ${paletteNames[key]}`;
    if (save) try { localStorage.setItem(appearanceKey,JSON.stringify(appearance)); } catch {}
  }
  function acceptRuntime(next) { if (!next?.state) return; if (!runtime || next.runtime_id !== runtime.runtime_id || (number(next.seq) >= number(runtime.seq) && number(next.camera_seq) >= number(runtime.camera_seq))) runtime = next; }
  function refreshRaw() { const diagnostic = panel ? JSON.parse(JSON.stringify(panel)) : null; if (diagnostic?.claim?.token) diagnostic.claim.token = '[redacted]'; if (diagnostic?.claim?.qr_uri) diagnostic.claim.qr_uri = '[redacted]'; $('raw').textContent = JSON.stringify({panel:diagnostic, runtime}, null, 2); }
  async function refreshPanel() {
    try {
      const response = await fetch('/api/state', {cache:'no-store'});
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      panel = await response.json();
      if (panel.runtime) acceptRuntime({v:1,type:'snapshot',runtime_id:panel.runtime.runtime_id,seq:panel.runtime.seq,camera_seq:panel.runtime.camera_seq,state:panel.runtime.state});
      render();
    } catch (error) { tell(`面板状态读取失败：${error.message}`); render(); }
  }
  function renderIdentity() {
    $('device-name').textContent = panel?.device_name || 'Cavo Virtual Device';
    $('device-detail').textContent = panel ? `设备 ${panel.device_id} · ${panel.broker || '等待 Cloud 注册'}` : '设备身份读取中';
    $('machine-id').textContent = panel ? `VIRTUAL ${panel.device_id} / ${runtime?.runtime_id || '—'}` : 'VIRTUAL DEVICE';
    const main = mainLive();
    setLed($('main-state'), main ? '已连接' : panel?.connection_status === 'awaiting_registration' ? '待注册' : socketLive() ? '未连接' : '面板断开', main ? 'on' : panel?.connection_status === 'awaiting_registration' ? 'warn' : 'error');
    const camera = runtime?.state?.camera || {};
    const cameraCapable = panel?.camera_mqtt_supported === true;
    const cameraLabel = cameraCapable ? cameraNames[camera.phase] || camera.phase || '状态未知' : '未配置';
    setLed($('camera-state'), cameraLabel, cameraCapable && camera.phase && camera.phase !== 'failed' ? 'on' : camera.phase === 'failed' ? 'error' : '');
    $('camera-unit').dataset.online = String(cameraCapable && camera.phase && camera.phase !== 'failed');
    $('camera-detail').textContent = cameraCapable ? `${cameraLabel} · ${camera.camera_id || '相机运行时'}` : '当前注册模式未配置相机身份';
    const registrationNames = {ready:'已注册',unregistered:'未注册'};
    const claimNames = {ready:'已绑定',pending:'正在建立授权',unclaimed:'待认领',unsupported:'归属未知'};
    $('registration').textContent = panel?.provisioning_mode === 'preprovisioned' ? '预置云资源' : registrationNames[panel?.registration_state] || panel?.registration_state || '读取中';
    $('ownership').textContent = claimNames[panel?.claim_state] || panel?.claim_state || '读取中';
    $('presence').textContent = panel?.presence?.state || '未提供';
    $('simulation').textContent = `${panel?.simulated === true ? 'SIMULATED' : 'RUNTIME'} · ${runtime?.runtime_id || '等待运行时'}`;
    const register = $('register');
    if (registrationBusy) { register.textContent = '正在注册…'; register.disabled = true; }
    else if (!panel) { register.textContent = '读取注册状态'; register.disabled = true; }
    else if (!panel.claim_supported) { register.textContent = '预置模式'; register.disabled = true; }
    else if (panel.claim_state === 'ready') { register.textContent = '已绑定'; register.disabled = true; }
    else if (panel.claim_state === 'pending') { register.textContent = '正在建立授权'; register.disabled = true; }
    else if (panel.claim) { register.textContent = '查看认领 PIN'; register.disabled = false; }
    else { register.textContent = panel.registration_state === 'ready' ? '重新签发认领码' : '云端上报注册'; register.disabled = false; }
  }
  function renderPosition() {
    const position = runtime?.state?.position || {};
    for (const axis of ['x','y','z']) $(axis).textContent = number(position[axis]).toFixed(3);
    const x = Math.max(0, Math.min(400, number(position.x))), y = 400 - Math.max(0, Math.min(400, number(position.y)));
    $('tool-head').setAttribute('transform', `translate(${x} ${y})`); $('gantry').setAttribute('transform', `translate(0 ${y})`); $('tool-shadow').setAttribute('ry', String(6 + Math.max(0, number(position.z)) * .08));
    for (const [id,attrs] of [['x-guide',{x1:x,x2:x,y1:0,y2:400}],['y-guide',{x1:0,x2:400,y1:y,y2:y}]]) for (const [key,value] of Object.entries(attrs)) $(id).setAttribute(key,value);
    const homing = position.homing || 'unknown', jobPhase = runtime?.state?.job?.phase || 'empty';
    $('home-state').textContent = homeNames[homing] || homing; $('home-state').dataset.home = homing;
    $('motion-state').textContent = activeJog ? `${activeJog.axis.toUpperCase()} 点动请求中` : homing === 'homing' ? '模拟回零中' : jobPhase === 'running' ? '作业运行中' : '静止';
  }
  function renderJob() {
    const job = runtime?.state?.job || {}, position = runtime?.state?.position || {}, progress = job.progress || {}, phase = job.phase || 'empty';
    const startReady = Boolean(job.readiness?.ready_seq) && job.readiness.reason === null;
    const active = ['downloading','loading','running'].includes(phase) || position.homing === 'homing', motionBusy = active || Boolean(activeJog);
    const determinate = progress.mode === 'determinate' && Number.isFinite(Number(progress.percent));
    $('job-phase').textContent = phaseNames[phase] || phase;
    $('job-value').textContent = determinate ? `${Math.max(0,Math.min(100,number(progress.percent)))}%` : '—';
    const bar = $('job-progress'); bar.dataset.visible = String(['downloading','running','finished'].includes(phase));
    if (determinate) bar.value = Math.max(0,Math.min(100,number(progress.percent))); else bar.removeAttribute('value');
    bar.setAttribute('aria-valuetext', `${phaseNames[phase] || phase}${determinate ? ` ${progress.percent}%` : '，无百分比计量'}`);
    let meta = '等待真实作业下载';
    if (phase === 'downloading') meta = progress.mode === 'determinate' ? `${number(progress.bytes_received)} / ${number(progress.bytes_total)} B` : `已接收 ${number(progress.bytes_received)} B · 总量未知`;
    else if (phase === 'downloaded') meta = '权威状态：已下载，等待装载';
    else if (phase === 'loading') meta = '设备正在装载 · 未提供百分比';
    else if (phase === 'loaded') meta = startReady ? '已装载并回零 · 可由用户启动' : ({homing:'已装载 · 正在回零',homing_failed:'已装载 · 回零失败',jog_active:'已装载 · 正在点动',home_required:'已装载 · 启动前请为此作业回零'})[job.readiness?.reason] || '已装载 · 等待设备就绪';
    else if (phase === 'running') meta = `段 ${progress.segment ?? '—'} · 预计 ${progress.eta_seconds ?? '—'} 秒`;
    else if (phase === 'finished') meta = '设备权威终态：已完成';
    else if (phase === 'cancelled') meta = '设备权威终态：已停止';
    else if (phase === 'failed') meta = reasonText(job.reason) || '设备权威终态：失败';
    $('job-meta').textContent = meta; $('job-id').textContent = job.job_id || '无作业';
    const ready = mainLive(), jobId = Boolean(job.job_id), canDownload = ['empty','finished','failed','cancelled'].includes(phase);
    $('download').disabled = !ready || !supports('device.job.download') || motionBusy || !canDownload;
    $('load').disabled = !ready || !supports('device.job.load') || phase !== 'downloaded' || !jobId;
    $('start').disabled = !ready || !supports('device.job.start') || !startReady || motionBusy || !jobId;
    $('stop').disabled = !ready || !supports('device.job.cancel') || phase !== 'running' || !jobId;
    $('home').disabled = !ready || !supports('device.device.home') || motionBusy;
    for (const key of document.querySelectorAll('.jog-key')) { key.disabled = !ready || !supports('device.jog.start') || motionBusy; key.dataset.held = String(activeJog?.button === key); }
    $('feed').disabled = !ready || motionBusy;
    $('control-hint').textContent = !ready ? '主机未连接，轴控与作业暂不可用。' : position.homing === 'failed' ? `模拟回零失败：${reasonText(position.reason) || '可重试'}` : phase === 'running' ? '作业运行中，手动轴控暂不可用。' : '坐标为零不代表已回零；请以回零状态为准。';
  }
  function render() { renderIdentity(); renderPosition(); renderJob(); $('live-dot').classList.toggle('on', socketLive()); refreshRaw(); }
  function send(method, params) {
    if (!socketLive()) { tell('WebSocket 不可用，命令未发送'); return null; }
    const id = `ui-${++serial}`; ws.send(JSON.stringify({v:1,type:'command',id,method,params})); tell(`已发送 ${method} · 等待 ACK`); return id;
  }
  function connect() {
    clearTimeout(retry); const scheme = location.protocol === 'https:' ? 'wss' : 'ws'; ws = new WebSocket(`${scheme}://${location.host}/api/ws`);
    ws.onopen = async () => { await refreshPanel(); tell('面板已连接，正在读取权威快照'); if (mainLive()) send('device.device.get_status', {}); render(); };
    ws.onmessage = event => { let message; try { message = JSON.parse(event.data); } catch { return; }
      if (message.type === 'snapshot' || message.type === 'state') { acceptRuntime(message); tell(`权威状态已更新 · 序号 ${message.seq ?? '—'}`); render(); }
      if (message.type === 'panel' && message.panel) { panel = message.panel; if (panel.runtime) acceptRuntime({v:1,type:'snapshot',runtime_id:panel.runtime.runtime_id,seq:panel.runtime.seq,camera_seq:panel.runtime.camera_seq,state:panel.runtime.state}); if (panel.claim_state === 'ready') { closeClaim(); tell('Cloud 已确认设备绑定完成'); } render(); }
      if (message.type === 'command_result') tell(message.ok ? `命令 ${message.id} 已受理（ACK ${message.accepted_seq ?? '—'}）· 等待权威状态，不代表完成` : `命令 ${message.id} 被拒绝：${message.error?.message || message.error?.kind || '错误'}`);
    };
    ws.onclose = () => { activeJog = null; tell('面板连接已断开，正在重连'); render(); retry = setTimeout(connect, 1000); };
    ws.onerror = () => ws.close();
  }
  function stopJog() { if (!activeJog) return; const axis = activeJog.axis; activeJog = null; send('device.jog.stop', {axis}); render(); }
  function beginJog(button) { if (button.disabled || activeJog) return; activeJog = {axis:button.dataset.axis,button}; send('device.jog.start', {axis:activeJog.axis,direction:button.dataset.direction,feedrate:Number($('feed').value)}); render(); }
  function guarded(method) { const jobId = runtime?.state?.job?.job_id; if (jobId) send(method, {job_id:jobId}); }
  function startJob() {
    const job = runtime?.state?.job;
    if ($('start').disabled || !job?.runtime_id || !job.job_id || !job.readiness?.ready_seq) return;
    send('device.job.start', {runtime_id:job.runtime_id, job_id:job.job_id, ready_seq:job.readiness.ready_seq});
  }
  async function registerDevice(forceRefresh = false) {
    if (registrationBusy) return;
    if (panel?.claim && !forceRefresh) { openClaim(); return; }
    if (!panel?.claim_supported) return;
    registrationBusy = true; render(); $('refresh-claim').disabled = true; registrationFeedback('正在由本机运行时向 Cloud 注册，请稍候…');
    try { const response = await fetch('/api/register',{method:'POST',headers:{'Content-Type':'application/json'},body:'{}',signal:AbortSignal.timeout(45000)}); const body = await response.json().catch(()=>({})); if (!response.ok) throw new Error(body.error || `HTTP ${response.status}`); await refreshPanel(); registrationFeedback('Cloud 注册响应已返回；主机与相机状态仍按各自来源显示'); if (panel?.claim) openClaim(); }
    catch (error) { registrationFeedback(error.name === 'TimeoutError' ? '注册请求等待超时；请先刷新状态确认结果，避免重复签发认领码。' : `设备注册失败：${error.message}`); await refreshPanel(); }
    finally { registrationBusy = false; $('refresh-claim').disabled = false; render(); }
  }
  function openClaim() { if (!panel?.claim) return; previousFocus = document.activeElement; $('claim-qr').src = '/api/claim-qr.svg'; $('claim-pin').textContent = panel.claim.pin || '—'; $('claim-expiry').textContent = panel.claim.expires_at ? `有效期至 ${panel.claim.expires_at}` : 'Cloud 未提供有效期'; $('claim-device-id').textContent = panel.device_id; $('claim-device-name').textContent = panel.device_name || panel.device_id; $('claim-overlay').hidden = false; $('close-claim').focus(); }
  function closeClaim() { if ($('claim-overlay').hidden) return; $('claim-overlay').hidden = true; $('claim-qr').removeAttribute('src'); previousFocus?.focus({preventScroll:true}); previousFocus = null; }
  for (let tick=0; tick<=400; tick+=100) { const ns='http://www.w3.org/2000/svg'; for (const [x,y,value] of [[tick,413,tick],[-22,400-tick,tick]]) { const text=document.createElementNS(ns,'text'); text.setAttribute('x',x); text.setAttribute('y',y); text.textContent=value; $('ticks').append(text); } }
  for (const button of document.querySelectorAll('.jog-key')) { button.addEventListener('pointerdown', event => { if (event.button !== 0 || button.disabled) return; event.preventDefault(); button.setPointerCapture(event.pointerId); beginJog(button); }); button.addEventListener('lostpointercapture', stopJog); button.addEventListener('keydown', event => { if (![' ','Enter'].includes(event.key) || event.repeat) return; event.preventDefault(); beginJog(button); }); button.addEventListener('keyup', event => { if ([' ','Enter'].includes(event.key)) { event.preventDefault(); stopJog(); } }); }
  for (const type of ['pointerup','pointercancel','blur']) window.addEventListener(type, stopJog); document.addEventListener('visibilitychange',()=>{if(document.hidden)stopJog();});
  $('feed').oninput = () => $('feed-label').textContent = `${$('feed').value} mm/min`;
  $('home').onclick = () => send('device.device.home', {});
  $('download').onclick = () => { const file_url = $('job-url').value.trim(); if (!/^https?:\/\//i.test(file_url)) { tell('请输入有效的 HTTP(S) G-code 下载地址'); return; } try { $('job-file-name').textContent = decodeURIComponent(new URL(file_url).pathname.split('/').filter(Boolean).at(-1) || '远程 JobArtifact'); } catch {} send('device.job.download', {file_url}); };
  $('load').onclick = () => guarded('device.job.load'); $('start').onclick = startJob; $('stop').onclick = () => guarded('device.job.cancel');
  $('snapshot').onclick = async () => { await refreshPanel(); send('device.device.get_status', {}); tell('已请求权威快照'); };
  $('register').onclick = () => registerDevice(false); $('refresh-claim').onclick = () => registerDevice(true); $('close-claim').onclick = closeClaim; $('claim-overlay').onclick = event => { if (event.target === $('claim-overlay')) closeClaim(); };
  document.addEventListener('keydown', event => { if (event.key === 'Escape') { stopJog(); closeClaim(); } });
  $('open-settings').onclick = () => { stopJog(); $('appearance-dialog').showModal(); };
  $('close-settings').onclick = () => $('appearance-dialog').close();
  $('mode').onchange = () => { appearance.mode = $('mode').value; setAppearance(true); };
  $('palette').onchange = () => { appearance.colors[appearance.mode] = $('palette').value; setAppearance(true); };
  setAppearance();
  refreshPanel().finally(connect);
})();
</script>
</body>
</html>"####;

#[cfg(test)]
mod tests {
    use super::PAGE;

    #[test]
    fn shared_theme_order_and_authoritative_controls_are_preserved() {
        let mut cursor = 0;
        for theme in [
            "laser", "gradient", "lavender", "tiffany", "orange", "apricot", "yellow", "cabernet",
            "glacier", "blue", "teal", "green", "coral",
        ] {
            let offset = PAGE[cursor..]
                .find(&format!("<option value=\"{theme}\""))
                .unwrap_or_else(|| panic!("missing or out-of-order theme {theme}"));
            cursor += offset + 1;
        }
        assert_eq!(PAGE.matches("· 默认</option>").count(), 1);
        assert!(PAGE.contains("<option value=\"laser\">蓝紫激光渐变 · 默认</option>"));
        assert!(PAGE.contains("colors:{light:'laser',dark:'laser'}"));
        assert!(PAGE.contains("savedAppearance?.colors?.[mode] === 'pine' ? 'green'"));
        assert!(PAGE.contains("Object.prototype.hasOwnProperty.call(palettes,key)"));
        assert!(PAGE.contains("appearance.colors[mode] = key"));
        assert!(PAGE.contains("appearance.colors[appearance.mode] = $('palette').value"));
        assert!(PAGE.contains("id=\"open-settings\""));
        assert!(PAGE.contains("<h2 id=\"appearance-title\">外观</h2>"));
        assert!(PAGE.contains("浅色与深色分别记住各自的主题色"));
        assert!(!PAGE.contains("id=\"theme\""));
        assert!(PAGE.contains("panel?.supported_methods?.includes(method)"));
        assert!(PAGE.contains("/api/claim-qr.svg"));
        assert!(PAGE.contains("重新签发 PIN 与二维码"));
        assert!(PAGE.contains("重新签发认领码"));
        assert!(PAGE.contains("message.type === 'panel'"));
        assert!(!PAGE.contains("这里不生成假二维码"));
        assert!(!PAGE.contains("device.job.pause"));
        assert!(!PAGE.contains("device.job.resume"));
    }

    #[test]
    fn gradient_fill_and_solid_theme_tokens_are_kept_separate() {
        assert!(PAGE.contains(".button.primary{background:var(--action-fill,var(--accent))"));
        assert!(PAGE.contains(
            ".appearance-swatch{width:18px;height:18px;border-radius:50%;background:var(--brand)"
        ));
        assert!(PAGE.contains("['action-fill',theme.fill||theme.button]"));
        assert!(PAGE.contains("['brand',theme.brand]"));
        assert!(PAGE.contains("linear-gradient(90deg,#6C8CFF 0%,#B18CFF 100%)"));
        assert!(PAGE.contains("linear-gradient(90deg,#6C8CFF 0%,#B18CFF 55%,#FB7185 100%)"));
        assert!(PAGE.contains("\"laser\":{\"light\":{\"brand\":\"#6C8CFF\",\"accent\":\"#4E57BD\""));
        assert!(PAGE.contains(
            "\"dark\":{\"brand\":\"#6C8CFF\",\"accent\":\"#9CAFFF\",\"button\":\"#6C8CFF\",\"onButton\":\"#141827\",\"tint\":\"#293249\""
        ));
        assert!(PAGE.contains(
            "\"lavender\":{\"light\":{\"brand\":\"#B18CFF\",\"accent\":\"#7250B2\",\"button\":\"#B18CFF\",\"onButton\":\"#241735\",\"tint\":\"#F3EEFC\""
        ));
        assert!(PAGE.contains("\"tiffany\":{\"light\":"));
    }
}

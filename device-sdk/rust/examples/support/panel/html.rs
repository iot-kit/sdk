pub const PAGE: &str = r####"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>iot-kit 设备控制台</title>
  <style>
    :root{--paper:#f5f0e6;--ink:#1f2924;--muted:#69736d;--line:#cfc6b4;--orange:#df5b2a;--green:#1f7052;--red:#a6372b;--panel:#fffdf7}
    *{box-sizing:border-box}body{margin:0;color:var(--ink);font-family:Georgia,"Times New Roman",serif;background:radial-gradient(circle at 15% 5%,#fff9e9 0 14%,transparent 34%),repeating-linear-gradient(90deg,rgba(38,55,45,.035) 0 1px,transparent 1px 28px),var(--paper)}
    button,input{font:inherit}.mast{padding:22px clamp(18px,5vw,70px);border-bottom:1px solid var(--line);display:flex;align-items:end;justify-content:space-between;gap:24px;background:rgba(255,253,247,.82);backdrop-filter:blur(9px)}
    h1{margin:0;font-size:clamp(27px,4vw,48px);font-weight:500;letter-spacing:-.04em}.kicker,.label{font-family:"Avenir Next",Futura,sans-serif;text-transform:uppercase;letter-spacing:.13em;font-size:11px;font-weight:700;color:var(--muted)}
    .badge{padding:7px 12px;border:1px solid var(--line);border-radius:99px;font-family:"Avenir Next",Futura,sans-serif;font-size:11px;text-transform:uppercase}.badge.live{color:var(--green);border-color:#80b49d;background:#edf8f1}.badge.off{color:var(--red);border-color:#d9a097;background:#fff0eb}
    main{max-width:1260px;margin:auto;padding:clamp(18px,4vw,52px);display:grid;grid-template-columns:minmax(300px,.85fr) minmax(360px,1.15fr);gap:22px}.card{border:1px solid var(--line);background:rgba(255,253,247,.94);box-shadow:5px 6px 0 rgba(70,63,49,.08)}
    .head{padding:15px 18px;border-bottom:1px solid var(--line);display:flex;justify-content:space-between;align-items:center}.head h2{margin:0;font-size:16px;font-weight:500}.body{padding:18px}.identity{font-family:"SFMono-Regular",Consolas,monospace;font-size:12px;overflow-wrap:anywhere;color:var(--muted)}
    .phase{font-size:34px;line-height:1;margin:9px 0 18px}.progress-track{height:12px;border:1px solid var(--line);background:#eee7d8;overflow:hidden}.progress-bar{height:100%;width:0;background:var(--orange);transition:width .12s linear}.progress-track.indeterminate .progress-bar{width:35%;animation:scan 1s infinite ease-in-out}@keyframes scan{from{transform:translateX(-110%)}to{transform:translateX(320%)}}
    .progress-copy{display:flex;justify-content:space-between;margin-top:8px;font-family:"SFMono-Regular",Consolas,monospace;font-size:12px;color:var(--muted)}
    .coordinates{display:grid;grid-template-columns:repeat(3,1fr);gap:10px;margin-top:22px}.coord{padding:13px;border:1px solid var(--line);background:#f7f2e8}.coord strong{display:block;margin-top:5px;font-family:"SFMono-Regular",Consolas,monospace;font-size:20px}
    .controls{display:grid;gap:20px}.jog{display:grid;grid-template-columns:repeat(3,1fr);gap:10px}.axis{border:1px solid var(--line);padding:12px;background:#f8f3e9}.axis-title{text-align:center;margin-bottom:9px}.axis-buttons{display:grid;grid-template-columns:1fr 1fr;gap:7px}
    button{border:1px solid #9b917e;background:#fffdf7;color:var(--ink);padding:10px 12px;cursor:pointer;box-shadow:2px 2px 0 #d8cfbd}button:hover{border-color:var(--orange)}button:active{transform:translate(1px,1px);box-shadow:1px 1px 0 #d8cfbd}button.primary{background:var(--orange);color:white;border-color:#b6421d}.job-row{display:flex;gap:8px;flex-wrap:wrap}.url{display:grid;grid-template-columns:1fr auto;gap:8px}.url input{min-width:0;border:1px solid var(--line);background:#fff;padding:10px 12px;font-family:"SFMono-Regular",Consolas,monospace;font-size:12px}
    .status{min-height:40px;border-top:1px solid var(--line);padding:12px 18px;font-family:"SFMono-Regular",Consolas,monospace;font-size:12px;color:var(--muted)}.raw{margin-top:22px;grid-column:1/-1}.raw pre{margin:0;max-height:230px;overflow:auto;padding:18px;background:#18211d;color:#d8e4dc;font:12px/1.55 "SFMono-Regular",Consolas,monospace}
    @media(max-width:800px){main{grid-template-columns:1fr}.raw{grid-column:1}.jog{grid-template-columns:1fr}.mast{align-items:start;flex-direction:column}.url{grid-template-columns:1fr}}
    @media(prefers-reduced-motion:reduce){.progress-track.indeterminate .progress-bar{animation:none}}
  </style>
</head>
<body>
  <header class="mast"><div><div class="kicker">C 运行时 / MQTT + WebSocket</div><h1>设备运动台</h1></div><span id="connection" class="badge off">设备A 状态：连接中</span></header>
  <main>
    <section class="card">
      <div class="head"><h2>运行状态</h2><span id="seq" class="identity">序号 0</span></div>
      <div class="body">
        <div class="label">作业阶段</div><div id="phase" class="phase">空闲</div>
        <div id="progressTrack" class="progress-track indeterminate"><div id="progressBar" class="progress-bar"></div></div>
        <div class="progress-copy"><span id="progressMode">等待进度</span><span id="progressValue">等待作业</span></div>
        <div class="coordinates">
          <div class="coord"><span class="label">X</span><strong id="x">0.000</strong></div>
          <div class="coord"><span class="label">Y</span><strong id="y">0.000</strong></div>
          <div class="coord"><span class="label">Z</span><strong id="z">0.000</strong></div>
        </div>
        <p id="runtimeId" class="identity">运行实例 -</p><p id="jobId" class="identity">作业 -</p>
      </div>
    </section>
    <section class="card">
      <div class="head"><h2>设备控制</h2><span class="label">按住点动，松开停止</span></div>
      <div class="body controls">
        <div class="jog">
          <div class="axis"><div class="axis-title label">X 轴</div><div class="axis-buttons"><button class="hold" data-axis="x" data-direction="-">X 负向</button><button class="hold" data-axis="x" data-direction="+">X 正向</button></div></div>
          <div class="axis"><div class="axis-title label">Y 轴</div><div class="axis-buttons"><button class="hold" data-axis="y" data-direction="-">Y 负向</button><button class="hold" data-axis="y" data-direction="+">Y 正向</button></div></div>
          <div class="axis"><div class="axis-title label">Z 轴</div><div class="axis-buttons"><button class="hold" data-axis="z" data-direction="-">Z 负向</button><button class="hold" data-axis="z" data-direction="+">Z 正向</button></div></div>
        </div>
        <div><div class="label" style="margin-bottom:8px">G-code 地址</div><div class="url"><input id="jobUrl" type="url" placeholder="http://127.0.0.1:9000/job.gcode"><button id="download">下载</button></div></div>
        <div class="job-row"><button id="load">加载</button><button id="start" class="primary">启动作业</button><button id="status">刷新快照</button></div>
      </div>
      <div id="commandStatus" class="status">WebSocket 正在连接...</div>
    </section>
    <section class="card raw"><div class="head"><h2>机器可读状态</h2><span class="label">C 运行时权威快照</span></div><pre id="raw">{}</pre></section>
  </main>
  <script>
    const $=id=>document.getElementById(id);let ws=null,serial=0,activeAxis=null,retry=null;
    function setConnection(live){$('connection').textContent=live?'设备A 状态：已连接':'设备A 状态：已断开';$('connection').className='badge '+(live?'live':'off')}
    function send(method,params){if(!ws||ws.readyState!==WebSocket.OPEN){$('commandStatus').textContent='WebSocket 不可用';return null}const id=String(++serial);ws.send(JSON.stringify({v:1,type:'command',id,method,params}));$('commandStatus').textContent=`已发送 ${method}（${id}）`;return id}
    function render(message){if(!message||!message.state)return;const job=message.state.job||{},pos=message.state.position||{},progress=job.progress||{},phases={empty:'空闲',downloading:'下载中',downloaded:'已下载',loading:'加载中',loaded:'已加载',running:'运行中',finished:'已完成',failed:'失败',cancelled:'已取消'};$('phase').textContent=phases[job.phase]||job.phase||'空闲';$('seq').textContent=`序号 ${message.seq??job.device_seq??0}`;$('runtimeId').textContent=`运行实例 ${message.runtime_id||job.runtime_id||'-'}`;$('jobId').textContent=`作业 ${job.job_id||'-'}`;$('x').textContent=Number(pos.x||0).toFixed(3);$('y').textContent=Number(pos.y||0).toFixed(3);$('z').textContent=Number(pos.z||0).toFixed(3);const determinate=progress.mode==='determinate';$('progressTrack').classList.toggle('indeterminate',!determinate);$('progressBar').style.width=determinate?`${progress.percent||0}%`:'';$('progressMode').textContent=determinate?'确定进度':'进度未知';$('progressValue').textContent=determinate?`${progress.percent||0}% · 段 ${progress.segment??'-'} · 预计 ${progress.eta_seconds??'-'} 秒`:`已接收 ${progress.bytes_received||0} 字节`;$('raw').textContent=JSON.stringify(message,null,2)}
    function connect(){clearTimeout(retry);const scheme=location.protocol==='https:'?'wss':'ws';ws=new WebSocket(`${scheme}://${location.host}/api/ws`);ws.onopen=()=>{setConnection(true);send('device.device.get_status',{})};ws.onmessage=event=>{let message;try{message=JSON.parse(event.data)}catch{return}if(message.type==='snapshot'||message.type==='state')render(message);if(message.type==='command_result')$('commandStatus').textContent=message.ok?`命令 ${message.id} 已受理，序号 ${message.accepted_seq}`:`命令 ${message.id} 被拒绝：${message.error?.message||'错误'}`};ws.onclose=()=>{setConnection(false);retry=setTimeout(connect,1000)};ws.onerror=()=>ws.close()}
    function stopJog(){if(activeAxis){send('device.jog.stop',{axis:activeAxis});activeAxis=null}}
    document.querySelectorAll('.hold').forEach(button=>button.addEventListener('pointerdown',event=>{event.preventDefault();stopJog();activeAxis=button.dataset.axis;button.setPointerCapture?.(event.pointerId);send('device.jog.start',{axis:activeAxis,direction:button.dataset.direction,feedrate:1200})}));
    for(const name of ['pointerup','pointercancel'])window.addEventListener(name,stopJog);window.addEventListener('blur',stopJog);document.addEventListener('visibilitychange',()=>{if(document.hidden)stopJog()});
    $('download').onclick=()=>{const file_url=$('jobUrl').value.trim();if(!file_url){$('commandStatus').textContent='请输入 HTTP(S) G-code 地址';return}send('device.job.download',{file_url})};$('load').onclick=()=>send('device.job.load',{});$('start').onclick=()=>send('device.job.start',{});$('status').onclick=()=>send('device.device.get_status',{});connect();
  </script>
</body>
</html>"####;

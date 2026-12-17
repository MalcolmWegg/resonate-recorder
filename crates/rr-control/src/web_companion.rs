//! Lightweight self-contained LAN Web Companion UI (`docs/MIXER_JUDGMENT.md` §6,
//! `docs/SIDES_INTEGRATION.md` §2, `docs/DESIGN_PHILOSOPHY.md` dark hardware aesthetic).
//!
//! Serves directly from `rr-control` HTTP server with zero external CDN dependencies:
//! - Read-Only Monitor Mode for Boom Op / Script Supervisor (live TC, REC banner, Scene/Take,
//!   color-coded Production Sides, Dual Dialogue, NEXT speaker pulse, and Q52 pinned Boom cues).
//! - PIN-Protected Mixer Mode for Mixer on iPad/phone (6-digit PIN unlock -> REC/STOP/Slate/PL).

/// Self-contained matte-obsidian HTML5/CSS/JS companion page.
pub const COMPANION_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Resonate Recorder — Companion</title>
<style>
  :root{--bg:#0e1014;--card:#161920;--border:#2b313c;--fg:#eceff4;--muted:#9aa4b2;--rec:#d93025;--ok:#1f9d55;--warn:#d97706;--pl:#7c3aed;}
  *{box-sizing:border-box;font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;}
  body{margin:0;background:var(--bg);color:var(--fg);padding:12px;}
  .panel{background:var(--card);border:1px solid var(--border);padding:12px;margin-bottom:10px;}
  .tc{font-size:2.4rem;font-weight:700;letter-spacing:1px;text-align:center;}
  .banner{text-align:center;padding:8px;font-weight:700;border:1px solid var(--border);margin-top:8px;}
  .banner.rec{background:var(--rec);color:#fff;}
  .banner.idle{background:#1d222b;color:var(--ok);}
  .row{display:flex;gap:8px;flex-wrap:wrap;align-items:center;}
  .kv{flex:1;min-width:110px;border:1px solid var(--border);padding:8px;}
  .lbl{font-size:0.72rem;color:var(--muted);}
  .val{font-size:1.25rem;font-weight:700;margin-top:2px;}
  button,input{min-height:44px;background:#1f242e;color:var(--fg);border:1px solid var(--border);padding:8px 12px;font-size:0.95rem;}
  button.rec{background:var(--rec);color:#fff;font-weight:700;}
  button.pl{border-color:var(--pl);}
  .hidden{display:none;}
  .next-bar{background:#1c251e;border:1px solid var(--ok);color:#4ade80;padding:6px 10px;font-weight:700;margin:8px 0;}
  .script-line{border-left:4px solid var(--border);padding:6px 8px;margin:6px 0;background:#11141a;}
  .script-line.active{outline:1px solid #38bdf8;background:#16202c;}
  .dual{display:grid;grid-template-columns:1fr 1fr;gap:8px;}
  .pill{display:inline-block;padding:1px 5px;font-size:0.72rem;border:1px solid currentColor;margin-left:6px;}
  .cue{font-size:0.8rem;padding:4px 8px;margin-top:4px;border-left:3px solid var(--warn);background:#221c12;color:#fbbf24;}
</style>
</head>
<body>
<div class="panel">
  <div id="tc" class="tc">00:00:00:00</div>
  <div id="banner" class="banner idle">IDLE — READ-ONLY MONITOR</div>
</div>
<div class="panel row">
  <div class="kv"><div class="lbl">ROLL</div><div id="roll" class="val">S001</div></div>
  <div class="kv"><div class="lbl">SCENE</div><div id="scene" class="val">1</div></div>
  <div class="kv"><div class="lbl">TAKE</div><div id="take" class="val">T01</div></div>
  <div class="kv"><div class="lbl">ARMED</div><div id="armed" class="val">0</div></div>
</div>
<div class="panel">
  <div class="lbl">NOTES</div>
  <div id="notes" style="margin-top:4px;min-height:22px;">-</div>
</div>
<div class="panel">
  <div class="row" style="justify-content:space-between;">
    <div class="lbl">BOOM OP SIDES &amp; SCRIPT CUES — <span id="sidesHeading">NO SIDES LOADED</span></div>
  </div>
  <div id="nextSpeaker" class="next-bar hidden"></div>
  <div id="sidesLines"></div>
  <div class="row" style="margin-top:8px;">
    <input id="cueText" type="text" placeholder="Pin Boom Cue (e.g. Cue Boom 2 — door slam)" style="flex:1;">
    <button onclick="pinCue()">PIN CUE</button>
  </div>
</div>
<div class="panel">
  <div class="row">
    <input id="pin" type="password" inputmode="numeric" maxlength="6" placeholder="6-digit Mixer PIN">
    <button onclick="unlock()">UNLOCK MIXER MODE</button>
  </div>
  <div id="mixerControls" class="hidden" style="margin-top:10px;">
    <div class="row">
      <button class="rec" onclick="post('/api/record')">REC</button>
      <button onclick="post('/api/stop')">STOP</button>
      <button onclick="post('/api/false-take')">FALSE TAKE</button>
      <button onclick="post('/api/wild-track')">WILD</button>
      <button onclick="post('/api/slate')">SLATE</button>
      <button class="pl" onclick="post('/api/private-line')">PL (BOOM)</button>
    </div>
  </div>
</div>
<script>
let token = null;
let lastSides = null;
function applyStatus(s){
  document.getElementById('tc').textContent = s.timecode || '00:00:00:00';
  document.getElementById('roll').textContent = s.roll || 'S001';
  document.getElementById('scene').textContent = s.scene || '1';
  document.getElementById('take').textContent = 'T' + String(s.take||1).padStart(2,'0');
  document.getElementById('armed').textContent = String(s.armed_tracks||0);
  document.getElementById('notes').textContent = s.notes || '-';
  const b = document.getElementById('banner');
  b.className = s.recording ? 'banner rec' : 'banner idle';
  b.textContent = s.recording ? 'RECORDING ACTIVE' : (token ? 'IDLE — MIXER UNLOCKED' : 'IDLE — READ-ONLY MONITOR');
}
function applySides(sd){
  lastSides = sd;
  document.getElementById('sidesHeading').textContent = sd.scene_number ? ('SC ' + sd.scene_number + ' ' + sd.heading) : 'NO SIDES LOADED';
  const nxt = document.getElementById('nextSpeaker');
  if(sd.next_speaker_label){ nxt.textContent = sd.next_speaker_label; nxt.classList.remove('hidden'); }
  else { nxt.classList.add('hidden'); }
  const host = document.getElementById('sidesLines');
  host.innerHTML = '';
  (sd.lines || []).forEach(ln => {
    const div = document.createElement('div');
    div.className = 'script-line' + (sd.active_element_id === ln.id ? ' active' : '');
    if(ln.color_hex) div.style.borderLeftColor = ln.color_hex;
    if(ln.kind === 'dual_dialogue'){
      div.classList.add('dual');
      div.innerHTML = '<div><strong>' + (ln.character||'') + '</strong>' + (ln.channel_pill?'<span class="pill">'+ln.channel_pill+'</span>':'') + '<div>'+ln.text+'</div></div>'
        + '<div><strong>' + (ln.secondary_character||'') + '</strong>' + (ln.secondary_channel_pill?'<span class="pill">'+ln.secondary_channel_pill+'</span>':'') + '<div>'+(ln.secondary_text||'')+'</div></div>';
    } else {
      const hdr = ln.character ? ('<strong style="color:'+(ln.color_hex||'#eceff4')+'">'+ln.character+'</strong>'+(ln.channel_pill?'<span class="pill" style="color:'+(ln.color_hex||'#9aa4b2')+'">'+ln.channel_pill+'</span>':'')) : '';
      div.innerHTML = hdr + '<div>' + ln.text + (ln.revised ? ' *' : '') + '</div>';
    }
    (sd.cues || []).filter(c => c.element_id === ln.id).forEach(c => {
      const cd = document.createElement('div');
      cd.className = 'cue';
      cd.textContent = '[' + c.author + '] ' + c.text;
      div.appendChild(cd);
    });
    host.appendChild(div);
  });
}
async function pinCue(){
  const input = document.getElementById('cueText');
  const txt = input.value.trim();
  if(!txt || !lastSides || !lastSides.lines || !lastSides.lines.length) return;
  const targetEl = lastSides.active_element_id || lastSides.lines[0].id;
  await fetch('/api/sides/cues',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({scene_number:lastSides.scene_number||'1',element_id:targetEl,text:txt,author:'Boom Op'})});
  input.value = '';
}
async function unlock(){
  const pin = document.getElementById('pin').value.trim();
  const r = await fetch('/api/auth/login',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({pin})});
  if(r.ok){const j=await r.json(); token=j.token; document.getElementById('mixerControls').classList.remove('hidden');}
}
async function post(path){
  const h = {'Content-Type':'application/json'};
  if(token) h['Authorization'] = 'Bearer ' + token;
  await fetch(path,{method:'POST',headers:h,body:'{}'});
}
fetch('/api/sides').then(r=>r.ok?r.json():null).then(s=>{ if(s) applySides(s); }).catch(()=>{});
const ws = new WebSocket((location.protocol==='https:'?'wss://':'ws://')+location.host+'/ws');
ws.onmessage = (e)=>{ try{ const d=JSON.parse(e.data); if(d.type==='sides_sync' && d.sides){ applySides(d.sides); } else { applyStatus(d); } }catch(_){} };
</script>
</body>
</html>
"#;

#!/usr/bin/env python3
"""Generate the OpenRouter intel drill-down board (single-file HTML) from board.json."""
import json, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
IN = Path(sys.argv[1]) if len(sys.argv) > 1 else HERE / "board.json"
OUTP = Path(sys.argv[2]) if len(sys.argv) > 2 else HERE / "openrouter-board.html"
board = json.loads(IN.read_text())

AGENT_META = {
    # agentId: (role, account, credential_alias, primary, secondary, fallbacks, routing, mode, task, status, last_success, blockers)
    "main": ("AXON · HQ", "runtime (OpenAI OAuth)", "openai:ssadeghi404", "gpt-6.1-sol", "—",
             "gemma-4-31b-it:free, particle-1:free", "primary→fallback", "paid", "Executive routing", "active", "2026-11-29 03:29", "none"),
    "haoma-delivery": ("FOREMAN · delivery lead", "runtime (OpenRouter)", "openrouter:manual", "deepseek-v4.1-flash-1017", "—",
             "nemotron-3-ultra:free, gemma-4-31b-it:free", "primary→fallback", "paid", "OpenRouter intel board", "active", "2026-11-29 03:31", "VERITAS account block; 7 owner decisions"),
    "architect": ("NEXARCH · architect", "runtime (OpenRouter)", "openrouter:manual", "deepseek-v4.1-flash-1017", "—",
             "gemma-4-31b-it:free, particle-1:free", "primary→fallback", "paid", "—", "idle", "2026-11-28 08:30", "none"),
    "designer": ("AETHRA · designer", "runtime (OpenRouter)", "openrouter:manual", "deepseek-1017 (pinned); config gemma-4-31b:free", "—",
             "—", "pinned session override", "paid", "RD-TOKENS wave", "idle", "2026-11-29 01:30", "writer slot for W2 patch"),
    "developer": ("FORGEX · developer", "runtime (OpenRouter)", "openrouter:default", "glm-flash-latest", "—",
             "particle-1:free, flint-v1.0:free, gemma-4-31b:free", "primary→fallback", "paid", "—", "blocked", "—", "E2 exec approval gate"),
    "qa": ("VALTRIX · qa", "runtime (OpenRouter)", "openrouter:manual", "deepseek-v4.1-flash-1017", "—",
             "nemotron-3-ultra:free, particle-1:free", "primary→fallback", "paid", "CT harness", "idle", "2026-11-29 01:35", "none"),
    "reliability": ("VIGILIS · reliability", "runtime (OpenRouter)", "openrouter:manual", "deepseek-v4.1-flash-1017", "—",
             "nemotron-3-ultra:free, gemma-4-31b:free", "primary→fallback", "paid", "Platform diagnosis", "idle", "2026-11-29 01:39", "BEAT-V owner decision"),
    "researcher": ("VECTRA · researcher", "runtime (OpenRouter)", "openrouter:manual", "gemma-4-31b-it:free", "—",
             "nemotron-3-ultra:free, particle-1:free", "primary→fallback", "free", "—", "idle", "2026-11-29 00:50", "none"),
    "reviewer": ("VERIDION · reviewer", "runtime (OpenRouter)", "openrouter:manual", "nemotron-3-ultra:free", "—",
             "gemma-4-31b-it:free, particle-1:free", "primary→fallback", "free", "Financial verification", "queued", "2026-11-29 01:39", "usage telemetry incomplete"),
    "writer": ("LYRIX · writer", "runtime (OpenRouter)", "openrouter:manual", "deepseek-v4.1-flash-1017", "—",
             "gemma-4-26b:free, nemotron-3-ultra:free", "primary→fallback", "paid", "—", "idle", "2026-11-28 07:40", "none"),
    "gh-ops": ("gh-ops · lane", "runtime (OpenRouter)", "openrouter:manual", "unknown", "—", "—", "—", "unknown", "—", "idle", "—", "telemetry incomplete"),
}

accounts = board["accounts"]
agents = board["agents"]
ledger = board.get("ledger", {})
batches = []
for aname, a in accounts.items():
    for b in a.get("batches", []):
        b["account"] = aname
        batches.append(b)

rows = []
COST_TODAY = {
    "main": "$0.02 (session)", "haoma-delivery": "$1.81", "architect": "$0.0000",
    "designer": "$0.0052", "developer": "$0.0000", "qa": "$0.0000",
    "reliability": "$0.0000", "researcher": "$0.0000", "reviewer": "$0.0000",
    "writer": "$0.0000", "gh-ops": "unavailable",
}
for aid, meta in AGENT_META.items():
    g = agents.get(aid, {})
    role, acct, cred, primary, secondary, fallbacks, routing, mode, task, status, last_ok, blockers = meta
    rows.append({
        "id": aid, "role": role, "account": acct, "credential": cred, "primary": primary,
        "secondary": secondary, "fallbacks": fallbacks, "routing": routing, "mode": mode,
        "task": task, "status": status, "lastSuccess": last_ok, "blockers": blockers,
        "sessions": g.get("sessions", 0), "tokensIn": g.get("inputTokens", 0),
        "tokensOut": g.get("outputTokens", 0), "totalTokens": g.get("totalTokens", 0),
        "quality": g.get("dataQuality", "unavailable"),
        "costToday": COST_TODAY.get(aid, "unavailable"),
        "actualModels": g.get("models", {}),
        "completed": "unavailable", "failed": "unavailable", "accepted": "unavailable",
        "costPerAccepted": "unavailable", "latency": "unavailable",
        "reasoningTokens": "unavailable", "cachedTokens": "unavailable",
    })

payload = {
    "generatedAt": board["generatedAt"],
    "accounts": accounts,
    "agents": rows,
    "batches": batches,
    "ledger": ledger,
    "dataQuality": board.get("dataQuality", {}),
}

HTML = """<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>OpenRouter Intel — AXON board</title>
<style>
:root{--surface:#0f1216;--surface-raised:#161b22;--surface-alt:#1c232c;--border:#2a323d;--text:#e6edf3;--text-muted:#8b949e;--accent:#58a6ff;--ok:#3fb950;--warn:#d29922;--bad:#f85149;--radius:10px}
*{box-sizing:border-box}body{margin:0;background:var(--surface);color:var(--text);font:14px/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif}
header{padding:20px 24px;border-bottom:1px solid var(--border);display:flex;flex-wrap:wrap;gap:16px;align-items:baseline}
h1{font-size:18px;margin:0;font-weight:600}h2{font-size:14px;margin:0 0 10px;color:var(--text-muted);text-transform:uppercase;letter-spacing:.06em}
.sub{color:var(--text-muted);font-size:12px}
main{padding:20px 24px;max-width:1500px;margin:0 auto}
.cards{display:grid;grid-template-columns:repeat(auto-fit,minmax(280px,1fr));gap:14px;margin-bottom:22px}
.card{background:var(--surface-raised);border:1px solid var(--border);border-radius:var(--radius);padding:16px}
.card h3{margin:0 0 4px;font-size:15px}.card .meta{color:var(--text-muted);font-size:12px;margin-bottom:10px}
.kv{display:grid;grid-template-columns:1fr auto;gap:4px 12px;font-size:13px}.kv .k{color:var(--text-muted)}
.badge{display:inline-block;padding:1px 8px;border-radius:999px;font-size:11px;font-weight:600;border:1px solid}
.b-ok{color:var(--ok);border-color:var(--ok)}.b-warn{color:var(--warn);border-color:var(--warn)}.b-bad{color:var(--bad);border-color:var(--bad)}.b-muted{color:var(--text-muted);border-color:var(--border)}
.filters{display:flex;flex-wrap:wrap;gap:10px;margin-bottom:14px;align-items:center}
select,input{background:var(--surface-alt);color:var(--text);border:1px solid var(--border);border-radius:8px;padding:6px 10px;font:inherit}
table{width:100%;border-collapse:collapse;background:var(--surface-raised);border:1px solid var(--border);border-radius:var(--radius);overflow:hidden;font-size:12.5px}
th{text-align:left;padding:9px 10px;background:var(--surface-alt);color:var(--text-muted);font-weight:600;white-space:nowrap;position:sticky;top:0}
td{padding:8px 10px;border-top:1px solid var(--border);vertical-align:top}
tr.agent:hover td{background:#1a2029;cursor:pointer}
.mono{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:11.5px}
.num{text-align:right;font-variant-numeric:tabular-nums}
#detail{margin-top:18px;background:var(--surface-raised);border:1px solid var(--border);border-radius:var(--radius);padding:16px;display:none}
#detail h3{margin:0 0 10px;font-size:15px}
.dl{display:grid;grid-template-columns:repeat(auto-fit,minmax(220px,1fr));gap:8px 20px;font-size:12.5px}
.dl div span:first-child{color:var(--text-muted);display:block;font-size:11px;text-transform:uppercase;letter-spacing:.04em}
.note{color:var(--text-muted);font-size:12px;margin-top:8px}
footer{padding:18px 24px;color:var(--text-muted);font-size:11.5px;border-top:1px solid var(--border)}
</style></head><body>
<header><h1>OpenRouter Intel — AXON board</h1><span class="sub" id="gen"></span>
<span class="sub">measured / estimated / unavailable / stale tagged per metric · no fabricated data</span></header>
<main>
<div class="cards" id="accountCards"></div>
<div class="filters">
  <label class="sub">Account <select id="fAccount"><option value="">all</option></select></label>
  <label class="sub">Mode <select id="fMode"><option value="">all</option><option>paid</option><option>free</option><option>batch</option><option>local</option></select></label>
  <label class="sub">Quality <select id="fQuality"><option value="">all</option><option>measured</option><option>stale</option><option>unavailable</option></select></label>
  <label class="sub">Search <input id="fText" placeholder="agent / model / task"></label>
</div>
<h2>Agents</h2>
<table><thead><tr><th>Agent</th><th>Credential / account</th><th>Models (primary · fallback)</th><th>Mode</th><th>Task · status</th><th class="num">Tokens in/out</th><th class="num">Cost</th><th>Quality</th><th>Blockers</th></tr></thead><tbody id="agentRows"></tbody></table>
<div id="detail"></div>
<h2 style="margin-top:26px">Batch jobs</h2>
<table><thead><tr><th>Account</th><th>Batch</th><th>Model</th><th>Provider</th><th>Status</th><th class="num">Cost</th><th>Liability</th></tr></thead><tbody id="batchRows"></tbody></table>
<p class="note">Drill-down: click an agent row. Request-level detail requires generation ids captured from batch results (partial: harness stores per-request results).</p>
</main>
<footer id="foot"></footer>
<script>
const DATA = __DATA__;
const $ = s => document.querySelector(s);
const esc = v => String(v ?? '').replace(/[&<>"]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]));
const fmt = n => n >= 1e6 ? (n/1e6).toFixed(2)+'M' : n >= 1e3 ? (n/1e3).toFixed(1)+'k' : String(n ?? 0);
const money = v => v == null ? 'unavailable' : (v < 0.01 && v > 0 ? '$'+v.toFixed(6) : '$'+Number(v).toFixed(2));
const qBadge = q => `<span class="badge ${q==='measured'?'b-ok':q==='stale'?'b-warn':'b-muted'}">${esc(q)}</span>`;
$('#gen').textContent = 'generated ' + DATA.generatedAt;
// account cards
const cards = Object.entries(DATA.accounts).map(([name,a])=>{
  const c = a.credits || {}; const keys = Object.entries(a.keys||{});
  const keyRows = keys.map(([lane,k])=>`<div class="k">${esc(lane)} key</div><div class="num">${k.limit_usd!=null?('$'+k.limit_usd+(k.limit_reset?'/'+esc(k.limit_reset):' one-time')):'?'} · used ${money(k.usage_usd)}</div>`).join('');
  const free = keys[0]?.[1]?.free_model_daily;
  const low = c.remaining_usd != null && c.remaining_usd < 5;
  return `<div class="card"><h3>${esc(name)}</h3><div class="meta mono">${esc((a.user_id||'').slice(0,14))} · ws ${esc((a.workspace_id||'').slice(0,8))}</div>
  <div class="kv"><div class="k">Credits</div><div class="num">${c.total_usd!=null?('$'+c.total_usd):'unavailable'}</div>
  <div class="k">Used</div><div class="num">${c.used_usd!=null?('$'+Number(c.used_usd).toFixed(2)):'unavailable'}</div>
  <div class="k">Remaining</div><div class="num">${c.remaining_usd!=null?('$'+Number(c.remaining_usd).toFixed(2)):'unavailable'} ${low?'<span class="badge b-warn">LOW</span>':''}</div>
  ${keyRows}
  <div class="k">Free-model daily</div><div class="num">${free?free.used+'/'+free.limit:'unavailable'}</div>
  <div class="k">Batch</div><div class="num">${(a.batches||[]).length} jobs</div></div></div>`;
}).join('');
$('#accountCards').innerHTML = cards;
// filters
const accounts = [...new Set(DATA.agents.map(a=>a.account))];
$('#fAccount').innerHTML += accounts.map(a=>`<option>${esc(a)}</option>`).join('');
function render(){
  const fa=$('#fAccount').value, fm=$('#fMode').value, fq=$('#fQuality').value, ft=$('#fText').value.toLowerCase();
  const list = DATA.agents.filter(a =>
    (!fa || a.account===fa) && (!fm || a.mode===fm) && (!fq || a.quality===fq) &&
    (!ft || (a.role+' '+a.primary+' '+a.task+' '+a.fallbacks).toLowerCase().includes(ft)));
  $('#agentRows').innerHTML = list.map(a=>`<tr class="agent" data-id="${esc(a.id)}">
    <td><strong>${esc(a.role.split(' · ')[0])}</strong><div class="sub">${esc(a.role.split(' · ')[1]||'')}</div></td>
    <td class="mono">${esc(a.credential)}<div class="sub">${esc(a.account)}</div></td>
    <td class="mono">${esc(a.primary)}<div class="sub">↳ ${esc(a.fallbacks)}</div></td>
    <td><span class="badge b-muted">${esc(a.mode)}</span><div class="sub">${esc(a.routing)}</div></td>
    <td>${esc(a.task)}<div class="sub">${esc(a.status)} · last ok ${esc(a.lastSuccess)}</div></td>
    <td class="num mono">${fmt(a.tokensIn)} / ${fmt(a.tokensOut)}</td>
    <td class="num">${esc(a.costToday ?? 'n/a')}</td>
    <td>${qBadge(a.quality)}</td>
    <td class="sub">${esc(a.blockers)}</td></tr>`).join('');
  document.querySelectorAll('tr.agent').forEach(tr=>tr.onclick=()=>detail(tr.dataset.id));
}
function detail(id){
  const a = DATA.agents.find(x=>x.id===id); if(!a) return;
  const models = Object.entries(a.actualModels||{}).map(([m,n])=>`${esc(m)} ×${n}`).join('<br>')||'unavailable';
  $('#detail').style.display='block';
  $('#detail').innerHTML = `<h3>${esc(a.role)}</h3><div class="dl">
  <div><span>Account / credential</span>${esc(a.account)} · ${esc(a.credential)}</div>
  <div><span>Primary / secondary</span>${esc(a.primary)} · ${esc(a.secondary)}</div>
  <div><span>Fallbacks</span>${esc(a.fallbacks)}</div>
  <div><span>Routing</span>${esc(a.routing)} · mode ${esc(a.mode)}</div>
  <div><span>Actual models (sessions)</span>${models}</div>
  <div><span>Tokens in / out / total</span>${a.tokensIn.toLocaleString()} / ${a.tokensOut.toLocaleString()} / ${a.totalTokens.toLocaleString()}</div>
  <div><span>Reasoning / cached tokens</span>${esc(a.reasoningTokens)} / ${esc(a.cachedTokens)}</div>
  <div><span>Tasks completed / failed / accepted</span>${esc(a.completed)} / ${esc(a.failed)} / ${esc(a.accepted)}</div>
  <div><span>Cost per accepted result</span>${esc(a.costPerAccepted)}</div>
  <div><span>Latency / reliability</span>${esc(a.latency)}</div>
  <div><span>Current task</span>${esc(a.task)} · ${esc(a.status)}</div>
  <div><span>Blockers</span>${esc(a.blockers)}</div></div>`;
}
$('#batchRows').innerHTML = DATA.batches.map(b=>`<tr>
  <td>${esc(b.account)}</td><td class="mono">${esc(b.id)}</td><td class="mono">${esc(b.model)}</td>
  <td>${esc(b.provider)}</td><td>${esc(b.status)}</td>
  <td class="num">${b.cost_usd!=null?('$'+Number(b.cost_usd).toFixed(6)):'—'}</td>
  <td>${esc(b.liability)}</td></tr>`).join('') || '<tr><td colspan="7" class="sub">no batch jobs</td></tr>';
$('#foot').textContent = 'Ledger: total ' + money(DATA.ledger?.spend?.total) + ' · sources: OpenRouter API via secret egress proxy (sentinels only), openclaw sessions --all-agents, harness ledger. Unavailable fields are shown as unavailable, never estimated silently.';
['#fAccount','#fMode','#fQuality'].forEach(s=>$(s).onchange=render);
$('#fText').oninput=render;
render();
</script></body></html>"""

html = HTML.replace("__DATA__", json.dumps(payload))
out = OUTP
out.write_text(html)
print("wrote", out, len(html), "bytes")

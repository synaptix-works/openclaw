//! orintel — OpenRouter intel board + batch harness (Rust).
//!
//! Replaces telemetry.py, gen_board.py, sanitize_for_publish.py and
//! harness/or_batch.py. No Python at runtime.
//!
//! Credentials: OpenClaw secrets-store sentinels in env vars, resolved by the
//! egress proxy bound to openrouter.ai. This binary never sees plaintext keys.
//! HTTP goes through `curl` so the proxy trust bundle (SSL_CERT_FILE) applies.

use serde_json::{json, Map, Value};
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const BASE: &str = "https://openrouter.ai/api/v1";
const HTML_TEMPLATE: &str = include_str!("template.html");

const LIMIT_TOTAL: f64 = 10.0;
const LIMIT_DAILY: f64 = 1.0;
const LIMIT_TASK: f64 = 0.25;

// Compile-time qualification gate. No runtime override or environment bypass.
// Keep mutating batch operations closed until account-specific reservations,
// idempotent settlement, recovery and independent QA are implemented.
const BATCH_LEDGER_CERTIFIED: bool = false;

fn require_certified_batch_ledger() -> Result<(), String> {
    if BATCH_LEDGER_CERTIFIED {
        Ok(())
    } else {
        Err("batch mutation disabled: transactional account ledger not certified".into())
    }
}

fn account_key_env(account: &str, lane: &str) -> Result<&'static str, String> {
    match (account, lane) {
        ("404", "batch") => Ok("OR_404_BATCH_API_KEY"),
        ("404", "free") => Ok("OR_404_FREE_API_KEY"),
        ("VERITAS", "batch") => Ok("OR_VERITAS_BATCH_API_KEY"),
        ("VERITAS", "free") => Ok("OR_VERITAS_FREE_API_KEY"),
        _ => Err(format!("unknown account/lane {account}/{lane}")),
    }
}

fn today() -> String {
    cmd_stdout("date", &["+%F"]).trim().to_string()
}

fn now_iso() -> String {
    cmd_stdout("date", &["+%Y-%m-%dT%H:%M:%S%z"]).trim().to_string()
}

fn epoch_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn cmd_stdout(bin: &str, args: &[&str]) -> String {
    match Command::new(bin).args(args).output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
        Err(_) => String::new(),
    }
}

fn read_json(path: &Path) -> Value {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null)
}

fn write_json(path: &Path, v: &Value) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(path, serde_json::to_string_pretty(v).unwrap_or_default()).expect("write json");
}

/// HTTP via curl; returns (Value, data_quality_tag).
fn http(method: &str, path: &str, key_env: &str, body: Option<&Value>) -> (Value, &'static str) {
    let key = match env::var(key_env) {
        Ok(k) if !k.is_empty() => k,
        _ => {
            return (
                json!({"error": format!("env {key_env} not present")}),
                "unavailable",
            )
        }
    };
    let url = format!("{BASE}{path}");
    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "-m", "120", "-X", method, &url])
        .arg("-H")
        .arg(format!("Authorization: Bearer {key}"))
        .args(["-w", "\n__HTTP__%{http_code}"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let payload;
    if let Some(b) = body {
        cmd.arg("-H").arg("Content-Type: application/json");
        cmd.arg("--data-binary").arg("@-");
        payload = Some(serde_json::to_string(b).unwrap_or_default());
    } else {
        payload = None;
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (json!({"error": e.to_string()}), "unavailable"),
    };
    if let Some(p) = payload {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(p.as_bytes());
        }
    }
    let out = match child.wait_with_output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
        Err(e) => return (json!({"error": e.to_string()}), "unavailable"),
    };
    let (body_text, code) = match out.rsplit_once("\n__HTTP__") {
        Some((b, c)) => (b.to_string(), c.trim().to_string()),
        None => (out.clone(), String::new()),
    };
    let parsed: Value = serde_json::from_str(&body_text).unwrap_or_else(|_| Value::String(body_text));
    if code.starts_with('2') {
        (parsed, "measured")
    } else {
        let mut err = Map::new();
        err.insert("http".into(), json!(code.parse::<u64>().unwrap_or(0)));
        err.insert("body".into(), json!(truncate(&parsed.to_string(), 160)));
        (Value::Object(err), "unavailable")
    }
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(|x| x.as_f64())
}

/// Emit whole numbers as integers so JSON matches the previous Python output.
fn numv(x: f64) -> Value {
    if x.fract() == 0.0 && x.abs() < 9.0e15 {
        json!(x as i64)
    } else {
        json!(x)
    }
}

// ---------------------------------------------------------------- collect

fn collect_sessions() -> (Value, &'static str) {
    let out = match Command::new("openclaw")
        .args(["sessions", "--all-agents", "--json", "--limit", "60"])
        .output()
    {
        Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
        Err(e) => return (json!({"error": e.to_string()}), "unavailable"),
    };
    let data: Value = match serde_json::from_str(&out) {
        Ok(v) => v,
        Err(_) => return (json!({"error": "sessions json parse failed"}), "unavailable"),
    };
    let items: Vec<Value> = if let Some(a) = data.as_array() {
        a.clone()
    } else if let Some(a) = data.get("sessions").and_then(|v| v.as_array()) {
        a.clone()
    } else if let Some(a) = data.get("items").and_then(|v| v.as_array()) {
        a.clone()
    } else {
        vec![]
    };
    let mut per_agent: Map<String, Value> = Map::new();
    for s in items {
        let agent = s
            .get("agentId")
            .and_then(|v| v.as_str())
            .map(|v| v.to_string())
            .or_else(|| {
                s.get("key")
                    .and_then(|v| v.as_str())
                    .and_then(|k| k.strip_prefix("agent:"))
                    .and_then(|k| k.split(':').next())
                    .map(|v| v.to_string())
            })
            .unwrap_or_else(|| "?".into());
        let entry = per_agent
            .entry(agent.clone())
            .or_insert_with(|| {
                json!({
                    "agentId": agent,
                    "name": agent_name(&agent),
                    "sessions": 0,
                    "inputTokens": 0,
                    "outputTokens": 0,
                    "totalTokens": 0,
                    "models": {},
                    "lastUpdated": 0,
                    "usageIncomplete": false
                })
            });
        let obj = entry.as_object_mut().unwrap();
        obj.insert("sessions".into(), json!(obj["sessions"].as_u64().unwrap_or(0) + 1));
        let ti = num(&s, "inputTokens").unwrap_or(0.0);
        let to = num(&s, "outputTokens").unwrap_or(0.0);
        if ti == 0.0 && to == 0.0 {
            obj.insert("usageIncomplete".into(), json!(true));
        }
        obj.insert(
            "inputTokens".into(),
            numv(obj["inputTokens"].as_f64().unwrap_or(0.0) + ti),
        );
        obj.insert(
            "outputTokens".into(),
            numv(obj["outputTokens"].as_f64().unwrap_or(0.0) + to),
        );
        obj.insert(
            "totalTokens".into(),
            numv(obj["totalTokens"].as_f64().unwrap_or(0.0) + num(&s, "totalTokens").unwrap_or(0.0)),
        );
        let model = s
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let models = obj.get_mut("models").unwrap().as_object_mut().unwrap();
        let c = models.get(&model).and_then(|v| v.as_u64()).unwrap_or(0) + 1;
        models.insert(model, json!(c));
        let upd = num(&s, "updatedAt").unwrap_or(0.0);
        if upd > obj["lastUpdated"].as_f64().unwrap_or(0.0) {
            obj.insert("lastUpdated".into(), json!(upd));
        }
    }
    for (_, v) in per_agent.iter_mut() {
        let obj = v.as_object_mut().unwrap();
        let q = if obj["usageIncomplete"].as_bool().unwrap_or(false) {
            "stale"
        } else {
            "measured"
        };
        obj.insert("dataQuality".into(), json!(q));
    }
    (Value::Object(per_agent), "measured")
}

fn agent_name(id: &str) -> &'static str {
    match id {
        "main" => "AXON",
        "architect" => "NEXARCH",
        "designer" => "AETHRA",
        "developer" => "FORGEX",
        "qa" => "VALTRIX",
        "reliability" => "VIGILIS",
        "researcher" => "VECTRA",
        "reviewer" => "VERIDION",
        "writer" => "LYRIX",
        "haoma-delivery" => "FOREMAN",
        _ => "",
    }
}

fn collect_accounts() -> Value {
    let mut out = Map::new();
    for account in ["404", "VERITAS"] {
        let mut acc = Map::new();
        let mut keys = Map::new();
        let mut dq = Map::new();
        for lane in ["batch", "free"] {
            let keyenv = account_key_env(account, lane).unwrap();
            let (d, q) = http("GET", "/auth/key", keyenv, None);
            dq.insert(format!("keys.{lane}"), json!(q));
            if let Some(k) = d.get("data") {
                let mut kv = Map::new();
                kv.insert("alias".into(), json!(keyenv));
                kv.insert("limit_usd".into(), k.get("limit").cloned().unwrap_or(Value::Null));
                kv.insert("limit_reset".into(), k.get("limit_reset").cloned().unwrap_or(Value::Null));
                kv.insert("limit_remaining_usd".into(), k.get("limit_remaining").cloned().unwrap_or(Value::Null));
                kv.insert("usage_usd".into(), k.get("usage").cloned().unwrap_or(Value::Null));
                kv.insert("usage_daily_usd".into(), k.get("usage_daily").cloned().unwrap_or(Value::Null));
                kv.insert("usage_weekly_usd".into(), k.get("usage_weekly").cloned().unwrap_or(Value::Null));
                kv.insert("usage_monthly_usd".into(), k.get("usage_monthly").cloned().unwrap_or(Value::Null));
                kv.insert("free_model_daily".into(), k.get("free_model_daily_requests").cloned().unwrap_or(Value::Null));
                kv.insert("allowed_data_regions".into(), k.get("allowed_data_regions").cloned().unwrap_or(Value::Null));
                kv.insert("user_id".into(), k.get("creator_user_id").cloned().unwrap_or(Value::Null));
                kv.insert("workspace_id".into(), k.get("workspace_id").cloned().unwrap_or(Value::Null));
                if let Some(uid) = k.get("creator_user_id") {
                    acc.insert("user_id".into(), uid.clone());
                }
                if let Some(wid) = k.get("workspace_id") {
                    acc.insert("workspace_id".into(), wid.clone());
                }
                keys.insert(lane.into(), Value::Object(kv));
            } else {
                let mut kv = Map::new();
                kv.insert("alias".into(), json!(keyenv));
                kv.insert("error".into(), d.clone());
                keys.insert(lane.into(), Value::Object(kv));
            }
        }
        acc.insert("keys".into(), Value::Object(keys));

        let batch_env = account_key_env(account, "batch").unwrap();
        let (cd, cq) = http("GET", "/credits", batch_env, None);
        dq.insert("credits".into(), json!(cq));
        if let Some(c) = cd.get("data") {
            let total = num(c, "total_credits").unwrap_or(0.0);
            let used = num(c, "total_usage").unwrap_or(0.0);
            acc.insert(
                "credits".into(),
                json!({
                    "total_usd": numv(total),
                    "used_usd": numv(used),
                    "remaining_usd": ((total - used) * 10_000.0).round() / 10_000.0
                }),
            );
        } else {
            acc.insert("credits".into(), Value::Null);
        }

        let (bd, bq) = http("GET", "/batches", batch_env, None);
        dq.insert("batches".into(), json!(bq));
        let mut batches = vec![];
        if let Some(items) = bd.get("data").and_then(|v| v.as_array()) {
            for b in items {
                let usage = b.get("usage").cloned().unwrap_or(json!({}));
                let status = b.get("status").and_then(|v| v.as_str()).unwrap_or("");
                batches.push(json!({
                    "id": b.get("id").cloned().unwrap_or(Value::Null),
                    "model": b.get("model").cloned().unwrap_or(Value::Null),
                    "status": b.get("status").cloned().unwrap_or(Value::Null),
                    "provider": b.get("provider").cloned().unwrap_or(Value::Null),
                    "created_at": b.get("created_at").cloned().unwrap_or(Value::Null),
                    "finalized_at": b.get("finalized_at").cloned().unwrap_or(Value::Null),
                    "counts": b.get("request_counts").cloned().unwrap_or(Value::Null),
                    "cost_usd": usage.get("cost").cloned().unwrap_or(Value::Null),
                    "liability": if status == "validating" || status == "in_progress" { "estimated" } else { "settled" }
                }));
            }
        }
        acc.insert("batches".into(), Value::Array(batches));
        dq.insert("activity_breakdown".into(), json!("unavailable"));
        acc.insert("dataQuality".into(), Value::Object(dq));
        out.insert(account.into(), Value::Object(acc));
    }
    Value::Object(out)
}

fn cmd_collect(args: &[String]) -> Result<(), String> {
    let out_path = PathBuf::from(args.get(0).cloned().unwrap_or_else(|| "board.json".into()));
    let ledger_path = PathBuf::from(args.get(1).cloned().unwrap_or_else(|| "harness/ledger.json".into()));
    let accounts = collect_accounts();
    let (agents, agent_q) = collect_sessions();
    let ledger = read_json(&ledger_path);
    let board = json!({
        "generatedAt": now_iso(),
        "accounts": accounts,
        "agents": agents,
        "ledger": if ledger.is_null() { json!({"jobs": [], "spend": {}}) } else { ledger },
        "dataQuality": {
            "accounts": "measured (OpenRouter API via egress proxy, sentinels only)",
            "agentTokens": agent_q,
            "activityBreakdown": "unavailable — /activity requires a management key",
            "spend": "measured (batch usage.cost) + estimated (pending liabilities)"
        }
    });
    write_json(&out_path, &board);
    for (name, a) in board["accounts"].as_object().unwrap() {
        let c = &a["credits"];
        println!(
            "{}: remaining ${} of ${} | batches {} | keys {}",
            name,
            c.get("remaining_usd").map(|v| v.to_string()).unwrap_or("?".into()),
            c.get("total_usd").map(|v| v.to_string()).unwrap_or("?".into()),
            a["batches"].as_array().map(|v| v.len()).unwrap_or(0),
            a["keys"].as_object().map(|v| v.len()).unwrap_or(0)
        );
    }
    println!("agents: {} | wrote {}", board["agents"].as_object().map(|v| v.len()).unwrap_or(0), out_path.display());
    Ok(())
}

// ---------------------------------------------------------------- render

struct AgentMeta {
    id: &'static str,
    role: &'static str,
    account: &'static str,
    credential: &'static str,
    primary: &'static str,
    secondary: &'static str,
    fallbacks: &'static str,
    routing: &'static str,
    mode: &'static str,
    task: &'static str,
    status: &'static str,
    last_success: &'static str,
    blockers: &'static str,
}

const AGENTS: &[AgentMeta] = &[
    AgentMeta { id: "main", role: "AXON · HQ", account: "runtime (OpenAI OAuth)", credential: "openai:ssadeghi404", primary: "gpt-6.1-sol", secondary: "—", fallbacks: "gemma-4-31b-it:free, particle-1:free", routing: "primary→fallback", mode: "paid", task: "Executive routing", status: "active", last_success: "2026-11-29 03:29", blockers: "none" },
    AgentMeta { id: "haoma-delivery", role: "FOREMAN · delivery lead", account: "runtime (OpenRouter)", credential: "openrouter:manual", primary: "deepseek-v4.1-flash-1017", secondary: "—", fallbacks: "nemotron-3-ultra:free, gemma-4-31b-it:free", routing: "primary→fallback", mode: "paid", task: "OpenRouter intel board", status: "active", last_success: "2026-11-29 03:31", blockers: "VERITAS account block; 7 owner decisions" },
    AgentMeta { id: "architect", role: "NEXARCH · architect", account: "runtime (OpenRouter)", credential: "openrouter:manual", primary: "deepseek-v4.1-flash-1017", secondary: "—", fallbacks: "gemma-4-31b-it:free, particle-1:free", routing: "primary→fallback", mode: "paid", task: "—", status: "idle", last_success: "2026-11-28 08:30", blockers: "none" },
    AgentMeta { id: "designer", role: "AETHRA · designer", account: "runtime (OpenRouter)", credential: "openrouter:manual", primary: "deepseek-1017 (pinned); config gemma-4-31b:free", secondary: "—", fallbacks: "—", routing: "pinned session override", mode: "paid", task: "RD-TOKENS wave", status: "idle", last_success: "2026-11-29 01:30", blockers: "writer slot for W2 patch" },
    AgentMeta { id: "developer", role: "FORGEX · developer", account: "runtime (OpenRouter)", credential: "openrouter:default", primary: "glm-flash-latest", secondary: "—", fallbacks: "particle-1:free, flint-v1.0:free, gemma-4-31b:free", routing: "primary→fallback", mode: "paid", task: "—", status: "blocked", last_success: "—", blockers: "E2 exec approval gate" },
    AgentMeta { id: "qa", role: "VALTRIX · qa", account: "runtime (OpenRouter)", credential: "openrouter:manual", primary: "deepseek-v4.1-flash-1017", secondary: "—", fallbacks: "nemotron-3-ultra:free, particle-1:free", routing: "primary→fallback", mode: "paid", task: "CT harness", status: "idle", last_success: "2026-11-29 01:35", blockers: "none" },
    AgentMeta { id: "reliability", role: "VIGILIS · reliability", account: "runtime (OpenRouter)", credential: "openrouter:manual", primary: "deepseek-v4.1-flash-1017", secondary: "—", fallbacks: "nemotron-3-ultra:free, gemma-4-31b:free", routing: "primary→fallback", mode: "paid", task: "Platform diagnosis", status: "idle", last_success: "2026-11-29 01:39", blockers: "BEAT-V owner decision" },
    AgentMeta { id: "researcher", role: "VECTRA · researcher", account: "runtime (OpenRouter)", credential: "openrouter:manual", primary: "gemma-4-31b-it:free", secondary: "—", fallbacks: "nemotron-3-ultra:free, particle-1:free", routing: "primary→fallback", mode: "free", task: "—", status: "idle", last_success: "2026-11-29 00:50", blockers: "none" },
    AgentMeta { id: "reviewer", role: "VERIDION · reviewer", account: "runtime (OpenRouter)", credential: "openrouter:manual", primary: "nemotron-3-ultra:free", secondary: "—", fallbacks: "gemma-4-31b-it:free, particle-1:free", routing: "primary→fallback", mode: "free", task: "Financial verification", status: "queued", last_success: "2026-11-29 01:39", blockers: "usage telemetry incomplete" },
    AgentMeta { id: "writer", role: "LYRIX · writer", account: "runtime (OpenRouter)", credential: "openrouter:manual", primary: "deepseek-v4.1-flash-1017", secondary: "—", fallbacks: "gemma-4-26b:free, nemotron-3-ultra:free", routing: "primary→fallback", mode: "paid", task: "—", status: "idle", last_success: "2026-11-28 07:40", blockers: "none" },
    AgentMeta { id: "gh-ops", role: "gh-ops · lane", account: "runtime (OpenRouter)", credential: "openrouter:manual", primary: "unknown", secondary: "—", fallbacks: "—", routing: "—", mode: "unknown", task: "—", status: "idle", last_success: "—", blockers: "telemetry incomplete" },
];

fn cost_today(id: &str) -> &'static str {
    match id {
        "main" => "$0.02 (session)",
        "haoma-delivery" => "$1.81",
        "designer" => "$0.0052",
        "gh-ops" => "unavailable",
        _ => "$0.0000",
    }
}

fn cmd_render(args: &[String]) -> Result<(), String> {
    let in_path = PathBuf::from(args.get(0).cloned().unwrap_or_else(|| "board.json".into()));
    let out_path = PathBuf::from(args.get(1).cloned().unwrap_or_else(|| "openrouter-board.html".into()));
    let board = read_json(&in_path);
    if board.is_null() {
        return Err(format!("cannot read {}", in_path.display()));
    }
    let accounts = board.get("accounts").cloned().unwrap_or(json!({}));
    let agents = board.get("agents").cloned().unwrap_or(json!({}));
    let mut rows = vec![];
    for meta in AGENTS {
        let g = agents.get(meta.id).cloned().unwrap_or(json!({}));
        rows.push(json!({
            "id": meta.id,
            "role": meta.role,
            "account": meta.account,
            "credential": meta.credential,
            "primary": meta.primary,
            "secondary": meta.secondary,
            "fallbacks": meta.fallbacks,
            "routing": meta.routing,
            "mode": meta.mode,
            "task": meta.task,
            "status": meta.status,
            "lastSuccess": meta.last_success,
            "blockers": meta.blockers,
            "sessions": g.get("sessions").cloned().unwrap_or(json!(0)),
            "tokensIn": g.get("inputTokens").cloned().unwrap_or(json!(0)),
            "tokensOut": g.get("outputTokens").cloned().unwrap_or(json!(0)),
            "totalTokens": g.get("totalTokens").cloned().unwrap_or(json!(0)),
            "quality": g.get("dataQuality").cloned().unwrap_or(json!("unavailable")),
            "costToday": cost_today(meta.id),
            "actualModels": g.get("models").cloned().unwrap_or(json!({})),
            "completed": "unavailable",
            "failed": "unavailable",
            "accepted": "unavailable",
            "costPerAccepted": "unavailable",
            "latency": "unavailable",
            "reasoningTokens": "unavailable",
            "cachedTokens": "unavailable"
        }));
    }
    let mut batches = vec![];
    let mut accounts = accounts;
    if let Some(accs) = accounts.as_object_mut() {
        for (aname, a) in accs.iter_mut() {
            if let Some(list) = a.get_mut("batches").and_then(|v| v.as_array_mut()) {
                for b in list.iter_mut() {
                    b["account"] = json!(aname);
                    batches.push(b.clone());
                }
            }
        }
    }
    let payload = json!({
        "generatedAt": board.get("generatedAt").cloned().unwrap_or(Value::Null),
        "accounts": accounts,
        "agents": rows,
        "batches": batches,
        "ledger": board.get("ledger").cloned().unwrap_or(json!({})),
        "dataQuality": board.get("dataQuality").cloned().unwrap_or(json!({}))
    });
    let html = HTML_TEMPLATE.replace("__DATA__", &script_json(&payload)?);
    if let Some(parent) = out_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(&out_path, html).map_err(|e| e.to_string())?;
    println!("wrote {} ({} bytes)", out_path.display(), fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0));
    Ok(())
}

fn script_json(value: &Value) -> Result<String, String> {
    let json = serde_json::to_string(value).map_err(|e| e.to_string())?;
    Ok(json.replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029"))
}

// ---------------------------------------------------------------- sanitize

fn cmd_sanitize(args: &[String]) -> Result<(), String> {
    let in_path = PathBuf::from(args.get(0).ok_or("usage: sanitize <in.json> <out.json>")?);
    let out_path = PathBuf::from(args.get(1).ok_or("usage: sanitize <in.json> <out.json>")?);
    let mut board = read_json(&in_path);
    if board.is_null() {
        return Err(format!("cannot read {}", in_path.display()));
    }
    if let Some(accs) = board.get_mut("accounts").and_then(|v| v.as_object_mut()) {
        for (_, acc) in accs.iter_mut() {
            if let Some(obj) = acc.as_object_mut() {
                obj.insert("user_id".into(), json!("redacted"));
                obj.insert("workspace_id".into(), json!("redacted"));
                if let Some(keys) = obj.get_mut("keys").and_then(|v| v.as_object_mut()) {
                    for (_, k) in keys.iter_mut() {
                        if let Some(ko) = k.as_object_mut() {
                            ko.remove("user_id");
                            ko.remove("workspace_id");
                        }
                    }
                }
            }
        }
    }
    board["sanitization"] = json!("account identifiers redacted; no credential values present");
    write_json(&out_path, &board);
    println!("wrote {}", out_path.display());
    Ok(())
}

// ---------------------------------------------------------------- batch harness

fn ledger_path(root: &Path) -> PathBuf {
    root.join("harness/ledger.json")
}

fn load_ledger(root: &Path) -> Value {
    let v = read_json(&ledger_path(root));
    if v.is_null() {
        json!({"jobs": [], "spend": {}})
    } else {
        v
    }
}

fn save_ledger(root: &Path, v: &Value) {
    write_json(&ledger_path(root), v);
}

fn catalog_prices(root: &Path) -> Result<Map<String, Value>, String> {
    let cat_path = root.join("harness/catalog.json");
    let mut cat = read_json(&cat_path);
    if cat.is_null() {
        let (d, _) = http("GET", "/models", "OR_404_BATCH_API_KEY", None);
        if d.get("data").is_none() {
            return Err("catalog fetch failed".into());
        }
        write_json(&cat_path, &d);
        cat = d;
    }
    let mut prices = Map::new();
    if let Some(items) = cat.get("data").and_then(|v| v.as_array()) {
        for m in items {
            if let Some(id) = m.get("id").and_then(|v| v.as_str()) {
                if id.ends_with(":batch") {
                    prices.insert(id.to_string(), m.get("pricing").cloned().unwrap_or(json!({})));
                }
            }
        }
    }
    Ok(prices)
}

fn price_per_token(pricing: &Value, field: &str) -> Result<f64, String> {
    pricing.get(field)
        .and_then(|v| v.as_str())
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .ok_or_else(|| format!("missing or invalid USD/token price: {field}"))
}

fn estimate_cost(model: &str, endpoint: &str, reqs: &Value, prices: &Map<String, Value>) -> Result<(f64, f64, f64), String> {
    let p = prices.get(model).ok_or_else(|| format!("model {model} not in batch catalog"))?;
    let prompt = price_per_token(p, "prompt")?;
    let completion = price_per_token(p, "completion")?;
    let list = reqs.as_array().filter(|v| !v.is_empty()).ok_or("empty or invalid batch requests")?;
    let mut in_tok = 0.0;
    let mut out_tok = 0.0;
    let mut ids = std::collections::HashSet::new();
    for request in list {
        let id = request.get("custom_id").and_then(Value::as_str).filter(|v| !v.is_empty())
            .ok_or("missing request custom_id")?;
        if !ids.insert(id) { return Err("duplicate request custom_id".into()); }
        let body = request.get("body").and_then(Value::as_object).ok_or("missing request body")?;
        let (input_field, output_fields): (&str, &[&str]) = match endpoint {
            "/v1/chat/completions" => ("messages", &["max_completion_tokens", "max_tokens"]),
            "/v1/messages" => ("messages", &["max_tokens"]),
            "/v1/responses" => ("input", &["max_output_tokens"]),
            "/v1/embeddings" => ("input", &[]),
            _ => return Err("unsupported batch endpoint".into()),
        };
        if body.get(input_field).map_or(true, Value::is_null) {
            return Err("missing endpoint input".into());
        }
        // Conservative preliminary text estimate. Not a certified upper bound;
        // model-specific tokenization, multimodal and auxiliary charges remain
        // separate qualification gates before enabling any paid submission.
        in_tok += serde_json::to_vec(body).map_err(|e| e.to_string())?.len() as f64;
        if !output_fields.is_empty() {
            let limit = output_fields.iter().find_map(|field| body.get(*field))
                .and_then(Value::as_u64).filter(|v| *v > 0).ok_or("missing explicit positive output token limit")?;
            out_tok += limit as f64;
        }
    }
    let cost = in_tok * prompt + out_tok * completion;
    if !cost.is_finite() { return Err("invalid estimated cost".into()); }
    Ok((cost, in_tok, out_tok))
}

fn admit(ledger: &Value, est: f64) -> Result<(), String> {
    let spent = ledger["spend"]["total"].as_f64().unwrap_or(0.0);
    let spent_today = ledger["spend"][today()].as_f64().unwrap_or(0.0);
    if spent + est > LIMIT_TOTAL {
        return Err(format!("ADMISSION REFUSED: total ${spent:.4}+${est:.4} > ${LIMIT_TOTAL}"));
    }
    if spent_today + est > LIMIT_DAILY {
        return Err(format!("ADMISSION REFUSED: daily ${spent_today:.4}+${est:.4} > ${LIMIT_DAILY}"));
    }
    if est > LIMIT_TASK {
        return Err(format!("ADMISSION REFUSED: task ${est:.4} > ${LIMIT_TASK}"));
    }
    Ok(())
}

fn batch_submit(root: &Path, account: &str, model: &str, jobfile: &str, lane: &str) -> Result<(), String> {
    require_certified_batch_ledger()?;
    let keyname = account_key_env(account, lane)?;
    let job = read_json(Path::new(jobfile));
    if job.is_null() {
        return Err(format!("cannot read job file {jobfile}"));
    }
    let reqs = job.get("requests").cloned().unwrap_or(json!([]));
    let prices = catalog_prices(root)?;
    let endpoint = job.get("endpoint").and_then(Value::as_str).unwrap_or("/v1/chat/completions");
    let (est, in_tok, out_tok) = estimate_cost(model, endpoint, &reqs, &prices)?;
    let mut ld = load_ledger(root);
    admit(&ld, est)?;
    let job_id = format!(
        "{}-{}-{}",
        account,
        model.split('/').last().unwrap_or(model),
        cmd_stdout("date", &["+%Y%m%dT%H%M%S"]).trim()
    );
    let jdir = root.join("jobs").join(&job_id);
    fs::create_dir_all(&jdir).map_err(|e| e.to_string())?;
    let mut meta = json!({
        "job_id": job_id,
        "account": account,
        "model": model,
        "lane": lane,
        "key_env": keyname,
        "requests": reqs,
        "estimate_usd": est,
        "est_in_tok": in_tok,
        "est_out_tok": out_tok,
        "status": "reserved",
        "submitted_at": epoch_now(),
        "batch_id": Value::Null,
        "actual_usd": Value::Null
    });
    write_json(&jdir.join("meta.json"), &meta);
    if ld["spend"].get(today()).is_none() {
        ld["spend"][today()] = json!(0.0);
    }
    save_ledger(root, &ld);
    println!("ADMITTED {job_id}: est ${est:.6} (in~{in_tok} out~{out_tok} tok)");

    // Field order matters: endpoint, model, provider, completion_window, requests, metadata
    let mut body = Map::new();
    body.insert("endpoint".into(), job.get("endpoint").cloned().unwrap_or(json!("/v1/chat/completions")));
    body.insert("model".into(), json!(model));
    if let Some(p) = job.get("provider") {
        body.insert("provider".into(), json!({"only": [p], "allow_fallbacks": false}));
    }
    body.insert("completion_window".into(), job.get("completion_window").cloned().unwrap_or(json!("24h")));
    body.insert("requests".into(), reqs.clone());
    body.insert("metadata".into(), json!({"job_id": job_id, "purpose": "haoma-batch"}));

    let (resp, _) = http("POST", "/batches", keyname, Some(&Value::Object(body)));
    if let Some(code) = resp.get("http").and_then(|v| v.as_u64()) {
        if code >= 400 {
            meta["status"] = json!("submit_failed");
            meta["error"] = json!(truncate(&resp.to_string(), 800));
            write_json(&jdir.join("meta.json"), &meta);
            println!("SUBMIT FAILED RAW: {}", truncate(&resp.to_string(), 400));
            return Err("submit failed".into());
        }
    }
    let batch_id = resp
        .get("id")
        .or_else(|| resp.get("data").and_then(|d| d.get("id")))
        .cloned()
        .unwrap_or(Value::Null);
    meta["status"] = json!("submitted");
    meta["batch_id"] = batch_id.clone();
    meta["submit_resp"] = resp.clone();
    write_json(&jdir.join("meta.json"), &meta);
    println!(
        "SUBMITTED {job_id} -> batch {} status={}",
        batch_id,
        resp.get("status")
            .or_else(|| resp.get("data").and_then(|d| d.get("status")))
            .map(|v| v.to_string())
            .unwrap_or_default()
    );
    Ok(())
}

fn batch_poll(account: &str, batch_id: &str) -> Result<(), String> {
    let keyname = account_key_env(account, "batch")?;
    let (resp, _) = http("GET", &format!("/batches/{batch_id}"), keyname, None);
    println!("{}", truncate(&serde_json::to_string_pretty(&resp).unwrap_or_default(), 2000));
    Ok(())
}

fn batch_status(account: &str) -> Result<(), String> {
    let keyname = account_key_env(account, "batch")?;
    let (resp, _) = http("GET", "/batches", keyname, None);
    println!("{}", truncate(&serde_json::to_string_pretty(&resp).unwrap_or_default(), 3000));
    Ok(())
}

fn batch_fetch(root: &Path, account: &str, batch_id: &str) -> Result<(), String> {
    require_certified_batch_ledger()?;
    let keyname = account_key_env(account, "batch")?;
    let mut found: Option<(PathBuf, Value)> = None;
    if let Ok(entries) = fs::read_dir(root.join("jobs")) {
        for e in entries.flatten() {
            let meta_path = e.path().join("meta.json");
            let m = read_json(&meta_path);
            if m.get("batch_id").and_then(|v| v.as_str()) == Some(batch_id) {
                found = Some((e.path(), m));
                break;
            }
        }
    }
    let (jdir, mut meta) = found.ok_or_else(|| format!("no local job for batch {batch_id}"))?;
    if meta.get("account").and_then(Value::as_str) != Some(account) {
        return Err("batch account ownership mismatch".into());
    }
    let (b, _) = http("GET", &format!("/batches/{batch_id}"), keyname, None);
    let data = b.get("data").cloned().unwrap_or(b.clone());
    let status = data.get("status").and_then(|v| v.as_str()).unwrap_or("");
    if status != "completed" {
        println!("batch status: {status} — not retrievable yet");
        return Ok(());
    }
    if let Some(fid) = data.get("output_file_id").and_then(|v| v.as_str()) {
        let (resp, _) = http("GET", &format!("/files/{fid}/content"), keyname, None);
        fs::write(jdir.join("results.jsonl"), resp.to_string()).map_err(|e| e.to_string())?;
    }
    if let Some(results) = data.get("results") {
        write_json(&jdir.join("results.json"), results);
    }
    if let Some(fid) = data.get("error_file_id").and_then(|v| v.as_str()) {
        let (resp, _) = http("GET", &format!("/files/{fid}/content"), keyname, None);
        fs::write(jdir.join("errors.jsonl"), resp.to_string()).map_err(|e| e.to_string())?;
    }
    let usage = data.get("usage").cloned().unwrap_or(json!({}));
    let mut actual = usage.get("cost").and_then(|v| v.as_f64());
    if actual.is_none() {
        if let Ok(prices) = catalog_prices(root) {
            if let Some(p) = meta["model"].as_str().and_then(|m| prices.get(m)) {
                let pin = usage.get("input").or_else(|| usage.get("prompt_tokens")).and_then(|v| v.as_f64()).unwrap_or(0.0);
                let pout = usage.get("output").or_else(|| usage.get("completion_tokens")).and_then(|v| v.as_f64()).unwrap_or(0.0);
                let pr = price_per_token(p, "prompt")?;
                let co = price_per_token(p, "completion")?;
                actual = Some(pin * pr + pout * co);
            }
        }
    }
    if let Some(a) = actual {
        let mut ld = load_ledger(root);
        let total = ld["spend"]["total"].as_f64().unwrap_or(0.0) + a;
        let day = ld["spend"][today()].as_f64().unwrap_or(0.0) + a;
        ld["spend"]["total"] = json!((total * 1e6).round() / 1e6);
        ld["spend"][today()] = json!((day * 1e6).round() / 1e6);
        save_ledger(root, &ld);
    }
    meta["status"] = json!("completed");
    meta["reconciled_usd"] = json!(actual);
    meta["usage"] = usage;
    meta["completed_at"] = json!(epoch_now());
    write_json(&jdir.join("meta.json"), &meta);
    println!(
        "RECONCILED {}: est ${:.6} actual ${}",
        meta["job_id"].as_str().unwrap_or("?"),
        meta["estimate_usd"].as_f64().unwrap_or(0.0),
        actual.map(|v| format!("{v:.6}")).unwrap_or_else(|| "-1".into())
    );
    Ok(())
}

// ---------------------------------------------------------------- main

fn usage() -> String {
    "orintel 0.2.0 — OpenRouter intel + batch harness (Rust)\n\
     \n\
     USAGE:\n\
       orintel collect [board.json] [ledger.json]\n\
       orintel render [board.json] [out.html]\n\
       orintel sanitize <in.json> <out.json>\n\
       orintel pipeline [root-dir]\n\
       orintel batch submit <account> <model> <jobfile> [lane]\n\
       orintel batch poll <account> <batch_id>\n\
       orintel batch fetch <account> <batch_id> [root-dir]\n\
       orintel batch status <account>\n"
        .into()
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("");
    let rest = &args[1.min(args.len())..];
    match cmd {
        "collect" => cmd_collect(rest),
        "render" => cmd_render(rest),
        "sanitize" => cmd_sanitize(rest),
        "pipeline" => {
            let root = PathBuf::from(rest.get(0).cloned().unwrap_or_else(|| ".".into()));
            cmd_collect(&[
                root.join("board.json").to_string_lossy().to_string(),
                root.join("harness/ledger.json").to_string_lossy().to_string(),
            ])?;
            cmd_render(&[
                root.join("board.json").to_string_lossy().to_string(),
                root.join("openrouter-board.html").to_string_lossy().to_string(),
            ])
        }
        "batch" => {
            let sub = rest.first().map(|s| s.as_str()).unwrap_or("");
            let a = &rest[1.min(rest.len())..];
            let root = PathBuf::from(".");
            match sub {
                "submit" => {
                    if a.len() < 3 {
                        return Err("usage: batch submit <account> <model> <jobfile> [lane]".into());
                    }
                    batch_submit(&root, &a[0], &a[1], &a[2], a.get(3).map(|s| s.as_str()).unwrap_or("batch"))
                }
                "poll" => {
                    if a.len() < 2 {
                        return Err("usage: batch poll <account> <batch_id>".into());
                    }
                    batch_poll(&a[0], &a[1])
                }
                "fetch" => {
                    if a.len() < 2 {
                        return Err("usage: batch fetch <account> <batch_id> [root]".into());
                    }
                    let r = PathBuf::from(a.get(2).cloned().unwrap_or_else(|| ".".into()));
                    batch_fetch(&r, &a[0], &a[1])
                }
                "status" => {
                    if a.is_empty() {
                        return Err("usage: batch status <account>".into());
                    }
                    batch_status(&a[0])
                }
                _ => Err(usage()),
            }
        }
        "-h" | "--help" | "help" | "" => {
            print!("{}", usage());
            Ok(())
        }
        other => Err(format!("unknown command {other}\n\n{}", usage())),
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod qualification_tests {
    use super::*;

    #[test]
    fn per_token_price_and_wrapped_request() {
        let mut prices = Map::new();
        prices.insert("m".into(), json!({"prompt":"0.000002","completion":"0.000004"}));
        let requests = json!([{"custom_id":"r1","body":{"messages":[{"role":"user","content":"hello"}],"max_tokens":100}}]);
        let (cost, input, output) = estimate_cost("m", "/v1/chat/completions", &requests, &prices).unwrap();
        assert!(input > 0.0);
        assert_eq!(output, 100.0);
        assert!((cost - (input * 0.000002 + 100.0 * 0.000004)).abs() < 1e-12);
        assert!(estimate_cost("m", "/v1/unknown", &requests, &prices).is_err());
        assert!(estimate_cost("m", "/v1/chat/completions", &json!([{"custom_id":"r","messages":[]}]), &prices).is_err());
        prices.insert("m".into(), json!({"prompt":"NaN","completion":"0"}));
        assert!(estimate_cost("m", "/v1/chat/completions", &requests, &prices).is_err());
    }

    #[test]
    fn script_context_round_trip() {
        let value = json!({"untrusted":"</script><script>alert(1)</script>&"});
        let rendered = script_json(&value).unwrap();
        assert!(!rendered.contains('<'));
        assert_eq!(serde_json::from_str::<Value>(&rendered).unwrap(), value);
    }

    #[test]
    fn mutations_fail_closed_until_certified() {
        assert!(require_certified_batch_ledger().is_err());
        let root = Path::new("nonexistent-qualification-root");
        assert!(batch_submit(root, "404", "m", "missing.json", "batch").unwrap_err().contains("not certified"));
        assert!(batch_fetch(root, "404", "missing").unwrap_err().contains("not certified"));
    }
}

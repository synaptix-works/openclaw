#!/usr/bin/env python3
"""
OpenRouter + agent telemetry collector — FOREMAN (owner directive 2026-11-29).

Produces board.json for the AXON dashboard / agent board. Every metric carries a
data-quality tag: measured | estimated | unavailable | stale. Nothing is invented.

Sources:
  measured  — OpenRouter APIs through the secrets egress proxy (sentinels only)
  measured  — `openclaw sessions --all-agents --json` (runtime token accounting)
  measured  — harness ledger.json (our own batch spend, reconciled from usage.cost)
  estimated — pending batch liabilities (submitted, not yet finalized)
  unavailable — endpoints the current keys cannot read (e.g. /activity needs a
                management key; reviewer/researcher sessions report incomplete usage)
"""
import json, os, subprocess, ssl, sys, time, urllib.error, urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE / "board.json"
LEDGER = HERE / "harness" / "ledger.json"
CATALOG = HERE / "harness" / "catalog.json"
BASE = "https://openrouter.ai/api/v1"

ACCOUNTS = {
    "404": {"batch": "OR_404_BATCH_API_KEY", "free": "OR_404_FREE_API_KEY"},
    "VERITAS": {"batch": "OR_VERITAS_BATCH_API_KEY", "free": "OR_VERITAS_FREE_API_KEY"},
}
AGENT_NAMES = {
    "main": "AXON", "architect": "NEXARCH", "designer": "AETHRA", "developer": "FORGEX",
    "qa": "VALTRIX", "reliability": "VIGILIS", "researcher": "VECTRA",
    "reviewer": "VERIDION", "writer": "LYRIX", "haoma-delivery": "FOREMAN",
}


def _opener():
    ca = os.environ.get("SSL_CERT_FILE")
    ctx = ssl.create_default_context(cafile=ca) if ca else ssl.create_default_context()
    return urllib.request.build_opener(urllib.request.HTTPSHandler(context=ctx), urllib.request.ProxyHandler())


OPENER = _opener()


def api(path, keyenv):
    req = urllib.request.Request(BASE + path)
    req.add_header("Authorization", "Bearer " + os.environ[keyenv])
    try:
        return json.loads(OPENER.open(req, timeout=60).read()), "measured"
    except urllib.error.HTTPError as e:
        body = e.read().decode()[:160]
        return {"http": e.code, "body": body}, "unavailable"
    except Exception as e:  # network/proxy failure
        return {"error": str(e)[:160]}, "unavailable"


def collect_accounts():
    out = {}
    for name, keys in ACCOUNTS.items():
        acc = {"keys": {}, "credits": None, "batches": [], "dataQuality": {}}
        for lane, keyenv in keys.items():
            d, q = api("/auth/key", keyenv)
            if "data" in d:
                k = d["data"]
                acc["keys"][lane] = {
                    "alias": keyenv,
                    "limit_usd": k.get("limit"),
                    "limit_reset": k.get("limit_reset"),
                    "limit_remaining_usd": k.get("limit_remaining"),
                    "usage_usd": k.get("usage"),
                    "usage_daily_usd": k.get("usage_daily"),
                    "usage_weekly_usd": k.get("usage_weekly"),
                    "usage_monthly_usd": k.get("usage_monthly"),
                    "free_model_daily": k.get("free_model_daily_requests"),
                    "allowed_data_regions": k.get("allowed_data_regions"),
                    "user_id": k.get("creator_user_id"),
                    "workspace_id": k.get("workspace_id"),
                }
                acc["dataQuality"]["keys." + lane] = q
                acc["user_id"] = k.get("creator_user_id")
                acc["workspace_id"] = k.get("workspace_id")
            else:
                acc["keys"][lane] = {"alias": keyenv, "error": d}
                acc["dataQuality"]["keys." + lane] = q
        d, q = api("/credits", keys["batch"])
        acc["dataQuality"]["credits"] = q
        if "data" in d:
            c = d["data"]
            acc["credits"] = {
                "total_usd": c.get("total_credits"),
                "used_usd": c.get("total_usage"),
                "remaining_usd": round(float(c.get("total_credits", 0)) - float(c.get("total_usage", 0)), 4),
            }
        d, q = api("/batches", keys["batch"])
        acc["dataQuality"]["batches"] = q
        items = d.get("data") if isinstance(d, dict) else None
        if isinstance(items, list):
            for b in items:
                usage = b.get("usage") or {}
                acc["batches"].append({
                    "id": b.get("id"), "model": b.get("model"), "status": b.get("status"),
                    "provider": b.get("provider"), "created_at": b.get("created_at"),
                    "finalized_at": b.get("finalized_at"),
                    "counts": b.get("request_counts"),
                    "cost_usd": usage.get("cost"),
                    "liability": "estimated" if b.get("status") in ("validating", "in_progress") else "settled",
                })
        acc["dataQuality"]["activity_breakdown"] = "unavailable"  # management key required
        out[name] = acc
    return out


def collect_agents():
    try:
        raw = subprocess.run(["openclaw", "sessions", "--all-agents", "--json", "--limit", "60"],
                             capture_output=True, text=True, timeout=120).stdout
        data = json.loads(raw)
    except Exception as e:
        return {"error": str(e)[:200]}, "unavailable"
    items = data if isinstance(data, list) else data.get("sessions", data.get("items", []))
    per_agent = {}
    for s in items:
        agent = s.get("agentId") or (s.get("key", "").split(":")[1] if s.get("key", "").startswith("agent:") else "?")
        agg = per_agent.setdefault(agent, {
            "agentId": agent, "name": AGENT_NAMES.get(agent, agent),
            "sessions": 0, "inputTokens": 0, "outputTokens": 0, "totalTokens": 0,
            "models": {}, "lastUpdated": 0, "usageIncomplete": False,
        })
        agg["sessions"] += 1
        ti, to = s.get("inputTokens") or 0, s.get("outputTokens") or 0
        if not ti and not to:
            agg["usageIncomplete"] = True
        agg["inputTokens"] += ti
        agg["outputTokens"] += to
        agg["totalTokens"] += s.get("totalTokens") or 0
        m = s.get("model") or "unknown"
        agg["models"][m] = agg["models"].get(m, 0) + 1
        agg["lastUpdated"] = max(agg["lastUpdated"], s.get("updatedAt") or 0)
    for a in per_agent.values():
        a["dataQuality"] = "stale" if a["usageIncomplete"] else "measured"
    return per_agent, "measured"


def collect_ledger():
    try:
        return json.loads(LEDGER.read_text())
    except Exception:
        return {"jobs": [], "spend": {}}


def main():
    board = {
        "generatedAt": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "accounts": collect_accounts(),
        "agents": {},
        "ledger": collect_ledger(),
    }
    agents, q = collect_agents()
    board["agents"] = agents
    board["dataQuality"] = {
        "accounts": "measured (OpenRouter API via egress proxy, sentinels only)",
        "agentTokens": q,
        "activityBreakdown": "unavailable — /activity requires a management key",
        "spend": "measured (batch usage.cost) + estimated (pending liabilities)",
    }
    OUT.write_text(json.dumps(board, indent=2))
    # concise console summary
    for name, a in board["accounts"].items():
        c = a.get("credits") or {}
        print(f"{name}: remaining ${c.get('remaining_usd')} of ${c.get('total_usd')} | batches {len(a['batches'])} | keys {len(a['keys'])}")
    print("agents:", len(board["agents"]), "| wrote", OUT)


if __name__ == "__main__":
    main()

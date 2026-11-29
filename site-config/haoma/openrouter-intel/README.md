# OpenRouter intel board — HAOMA delivery

Sanitized snapshot of the OpenRouter cost/usage telemetry board used by the HAOMA
delivery crew (FOREMAN). Published for transparency and reproducibility; contains no
credentials and no account identifiers.

## Files

| File | Purpose |
|---|---|
| `board.sanitized.json` | Full telemetry payload: accounts, keys, batch jobs, agent token accounting, ledger. Account `user_id`/`workspace_id` redacted. |
| `openrouter-board.sanitized.html` | Self-contained drill-down board (filters: account, mode, quality, text; click an agent for detail). Opens with no network access. |
| `telemetry.py` | Collector. Reads OpenRouter APIs through the OpenClaw secrets egress proxy (env-var sentinels only), plus `openclaw sessions --all-agents --json`, plus the local harness ledger. Writes `board.json`. |
| `gen_board.py` | Renders the HTML board from a board JSON: `python3 gen_board.py [in.json] [out.html]`. |

## Data-quality legend

Every metric carries one tag:

- **measured** — read from a source in this run (OpenRouter API, runtime session store, ledger).
- **estimated** — derived but not yet settled (e.g. a batch submitted but not finalized).
- **stale** — last known value, source could not be refreshed (e.g. session reports incomplete usage).
- **unavailable** — genuinely unreadable with current access; shown as such, never silently estimated.

Known unavailable with the current key scopes:

- Daily/weekly/monthly spend breakdown (`/api/v1/activity` requires a management key).
- Per-agent reasoning-token and cached-token splits (not exposed by the session store).
- Per-task completed/failed/accepted counts (requires workboard joins; not in this snapshot).
- True per-request failure counts on failed batches (OpenRouter reports `0/0` request counts on failure).

## Verified findings at snapshot time (2026-11-29)

| Account | Credits | Used | Remaining | Batch key | Free quota | Batch lane |
|---|---|---|---|---|---|---|
| 404 | $40 | $15.53 | **$24.47** | $5/day, reset | 1/1000 | verified end-to-end (Sail Research provider) |
| VERITAS | $60 | $55.86 | **$4.14** | $10/day, reset | 917/1000 | blocked by account-level allowed-providers setting |

- Batch execution verified end-to-end on the 404 account: submit → validating → in_progress → completed, with actual cost reconciled ($0.00000305 for the qualification job).
- Default provider selection failed repeatedly (Together submit failures); pinning `provider: {only: ["sail-research"]}` completes in ~1 minute. The six failed jobs in the payload are that outage, not harness defects.
- Spend ledger reconciles to $0.000011635; independent reviewer recomputation matched to $4.5e-08.
- Agent session costs shown in the payload are on the **runtime** OpenRouter account (separate `openrouter:manual` / `openrouter:default` profiles) and are deliberately excluded from the 404/VERITAS ledger — no double counting.
- Crew free-model routes (`google/gemma-4-31b-it:free`, `nvidia/nemotron-3-ultra-550b-a55b:free`, `particle-ai/particle-1:free`) are present in the live free catalog. The VERITAS free-lane failure is an account provider restriction, not a catalog change.

## Operational ceilings

Owner-adopted: **$10 total / $1 daily / $0.25 per task**, enforced by admission gates in
the batch harness (project-local, not published here because it carries live job state).

## Regenerating

```bash
export SSL_CERT_FILE=<proxy CA bundle>          # egress proxy trust
export OR_404_BATCH_API_KEY=...                 # sentinels resolved by the proxy
export OR_404_FREE_API_KEY=...
export OR_VERITAS_BATCH_API_KEY=...
export OR_VERITAS_FREE_API_KEY=...
python3 telemetry.py          # -> board.json
python3 gen_board.py          # -> openrouter-board.html
```

## Privacy

- No credential values are present in any file here; keys are referenced only by env-var name.
- Account user IDs and workspace IDs are redacted in the published payload.
- No prompt/response content is included — only token counts, costs and job metadata.

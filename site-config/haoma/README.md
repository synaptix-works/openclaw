# HAOMA instance configuration snapshot — synaptix-works/openclaw

Published 2026-11-28 (PST) by FOREMAN (haoma-delivery) under explicit owner directive
("push so far configuration changes into synaptic-works/openclaw", 23:51 PST).
This directory documents the HAOMA delivery instance's sanitized runtime configuration
and governance state. It contains NO credentials.

## Contents

- `openclaw.sanitized.json` — the live `~/.openclaw/openclaw.json` at publication time,
  with secret-bearing fields replaced by `REDACTED` (see exclusions below).
- `recurrence-guards.md` — owner recurrence directive: deterministic pre-inference guards,
  event-driven cadence, and no-LLM-without-evidence rules.
- `concurrency-and-dreaming.md` — verified concurrency/admission shape and the single
  native memory-core dreaming sweep.
- `governance-fences.md` — reconciled governance: approval-substitution hold outcome,
  owner-only merge, one-writer fencing, lease rules.

## Sanitized exclusions (verified before publication)

Secret scanning (sk-/ghp_/xox*/Bearer patterns): 0 matches in the published file.
Fields replaced with `REDACTED`:

- `gateway/auth/token` (gateway bearer token)
- `plugins/entries/firecrawl/config/webSearch/apiKey`
- `plugins/entries/firecrawl/config/webFetch/apiKey`
- one `profileId` string value that itself matched the `ghp_` token pattern

Excluded entirely from this publication (not present in this directory):

- auth profiles and their stores (`~/.openclaw/state/*`, per-agent auth stores)
- `.env` files, environment variables, shell histories
- private transcripts, session databases, logbook/quarantine databases
- workboard claim tokens, bearer/public URLs, personal runtime dumps
- anything under `~/.openclaw/agents/*/` beyond what appears as sanitized config
- agent reports, workspaces, and per-agent memory files

## Source facts

- Source file: `/Users/shahab/.openclaw/openclaw.json` (Gateway config, OpenClaw 2026.11.9)
- Gateway host: macOS (arm64), LaunchAgent-managed, loopback gateway
- Configuration era covered: RUNTIME-REMEDIATION (2026-11-23) → governance hold
  reconciliation (2026-11-28)
- Validation: JSON parse OK (python3 json.load); secret pattern scan: 0 hits
- This publication is documentation only — no runtime behavior is changed by it.

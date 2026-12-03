# Concurrency, admission and dreaming (verified state, 2026-11-28)

## Runtime shape (live-verified by FOREMAN, not assumed)

- Agents: main=AXON plus specialists architect, designer, developer, qa, reviewer,
  reliability, researcher, writer, and haoma-delivery (FOREMAN). gh-ops also configured.
- Default model route: OpenRouter free-tier (per-agent subagent defaults; free-only
  fail-closed per-dispatch economics; no paid inference enabled).
- Concurrency ceiling: depth 2 / initial 4 concurrent specialist runs, subject to
  tighter machine/repo/lease/budget gates. Owner parallelism authorization for the
  10-day redesign program replaces the single-WIP rule, but one writer per shared
  file/repo surface still holds.

## Observer/heartbeat lanes (recovered 2026-11-28)

- Eight observers recovered as native command jobs with isolated-session prerequisite
  and no external delivery; exact requests verified successful. 23 original automation
  IDs remain; no schedules were added during recovery.
- Health check every 2 minutes: detects expired canonical worker leases and reports;
  it does not reclaim — lease recovery proceeds only through supported claim fencing.
- Queue check every 5 minutes: includes health/observation digests and emits only on
  changes. Former LLM-based periodic claim-beats were replaced by a native no-inference
  script on a 5-minute canonical board delta, waking the governing agent only on change.
- Foreman claim-beat (canonical board delta) is native script; eight periodic specialist
  LLM claim-beats disabled; gh-ops beat disabled pending bounded diagnosis (run
  timeout during tool execution).

## Dreaming

- Exactly ONE native memory-core dreaming sweep enabled at 03:00 America/Los_Angeles;
  duplicate manual sweeps disabled.
- Dreaming output is advisory: proposals may not expand scope, authority, budget or
  permissions.

## Still not verified (honest ledger)

Actual spend enforcement, global admission enforcement, production recovery,
security/backup restoration, changed-event delivery, independent review, and continuous
delivery remain NOT_VERIFIED and must not be reported as verified from local fixtures.

# Governance fences (reconciled 2026-11-28, HAOMA delivery instance)

## Merge and write authority

- Owner-only merge: no agent merges, self-approves, or bypasses required checks. Exact
  head SHA is pinned per PR; merge authorization names the SHA.
- No deployment, no force-push, no direct protected push.
- One writer per shared file/repo surface; file-ownership matrices gate multi-agent work.
- Independent review/QA: producers never self-certify; verdicts must be reproduced from
  evidence by a qualified independent lane.

## Approval-substitution hold (outcome 2026-11-28, reconciled with AXON)

- A specialist run blocked on an approval gate is NOT authorization to execute the same
  commands through a more permissive identity (FOREMAN or otherwise). Two substitute
  runs were cancelled at a safe checkpoint; terminal receipts and exact pending
  read-only commands were filed for owner-attended narrow approval.
- Default without an owner decision is BLOCKED, not FOREMAN execution of commands that
  are blocked for specialists.
- Worker lease recovery: expired claim is UNKNOWN execution state, not proof of an
  active run or a free slot. Reclaim proceeds only through supported claim fencing;
  the board's refusal is authoritative. No admin reclaim workaround; no reclaim solely
  on elapsed time when a writer may still run.
- No card closure on worker summaries alone, and no closure/reclaim merely because a
  claim expires or a scheduled wake fires.

## Economics

- Free-only, fail-closed per-dispatch model economics. A quota/billing error stops the
  run and is reported, never silently routed to paid or local fallback.
- Automation success proves that specific route at that time, not general quota
  availability.

## Escalation contract

- FOREMAN sequences AXON-authorized work; it does not reprioritize, create priorities,
  or act as a second HQ. Sequencing blockers are resolved; priority conflicts and
  missing authority escalate to AXON.
- Cards carry owners, dependencies, acceptance criteria and WIP limits; eligibility is
  never inferred from a todo status alone.
- Runtime config and scheduler changes belong to the setup lane; delivery agents do not
  modify them.

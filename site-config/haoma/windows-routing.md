# Windows provider routing — 2026-12-01

Owner-directed policy for the Windows OpenClaw 2026.11.1 instance only. This does not supersede the separate HAOMA macOS free-only governance snapshot or authorize new spending there.

## Interactive

- Default and sole configured interactive model: `openrouter/z-ai/glm-5.3-flash`.
- Apply to main, commander (AXON), developer, qa, reviewer; keep commander as system agent.
- No interactive fallbacks, including DeepSeek, Claude, Cohere or free models, per latest owner direction.
- Native credential variable: `OPENROUTER_API_KEY`. Do not recreate manual SQLite authentication profiles.
- The adjacent `windows-routing.batch.json` is an OpenClaw config-set operation list, not a provider batch-inference request.

## Asynchronous batch

Use `OPENROUTER_BATCH_API_KEY` exclusively for these two exact model identifiers:

1. `deepseek/deepseek-v4.1-flash-1017:batch` (primary).
2. `z-ai/glm-5.3-flash:batch` (fallback only when primary admission is definitively unavailable or a terminal failure is reconciled).

Use the asynchronous /api/v1/batches endpoint, persist submission IDs, poll, reconcile costs and retrieve results. Never substitute a synchronous completion, retry an ambiguous submission, or place batch-only models in the interactive fallback chain. Respect existing budgets and execution authorization. The existing Rust orintel harness is the candidate integration point, but currently uses different account-specific credential names; automatic routing is not implemented by this snapshot.

The separate `OPENROUTER_FREE_API_KEY` remains available for future explicitly authorized free workloads; it is not an interactive fallback under this revision.

## Apply and qualify

1. Back up the local configuration outside the repository.
2. Run `openclaw config set --batch-file windows-routing.batch.json --dry-run --replace`.
3. Only on successful validation, run `openclaw config set --batch-file windows-routing.batch.json --replace`.
4. Run `openclaw config validate`, `openclaw agents list`, and `openclaw health`. Check all five agents, empty fallback arrays and the model allowlist. Do not overwrite agent workspaces or credentials.
5. Verify actual GLM inference and batch submissions using the intended keys and approved bounded budget; confirm terminal results and no unauthorized model requests. If validation fails, restore the pre-change config using the normal maintenance procedure.

## Evidence and limitations

- All three keys independently returned HTTP 200 from the key endpoint; no key values are published.
- The main key subsequently advertised real-time GLM 5.3 Flash; the dedicated batch key advertised both exact batch models and the batches endpoint.
- Last live readback on Windows still showed the prior interactive routing; the attempted update had not returned a completion receipt. This is a proposed configuration, not a deployed or certified runtime.
- Batch submission, terminal result retrieval, and live GLM inference remain unverified in this cycle.
- No environment files, private paths, credentials, database contents, or runtime logs are included.

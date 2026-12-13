# Adversarial Review — qualification install-policy staging adapter

Scope note: reviewed the supplied source only, as data. Overall construction is unusually careful (dirfd traversal, `O_NOFOLLOW`, post-open identity comparison, duplicate-key rejection, hash-pinned scanner, copy-and-rescan pinning). Most residual exposure traces to the same-UID threat model, called out separately below.

## P0

None found that are exploitable by *passive artifact content alone* (the primary cross-trust boundary this adapter mediates). Symlink/hardlink/special-file rejection, per-entry re-stat with inode identity comparison, and copy-then-scan pinning are correct against malicious tree content.

## P1

**1. Self-asserted provenance gates the peer-symlink exception — `digest_manifest` (link branch)**
The exception admitting `node_modules/openclaw` → `hostPeer` is conditioned on request fields the *caller controls*: `src.kind=="npm"`, `network is True`, `mutable is False`, `authority in (...)`. Nothing in the adapter verifies these claims against reality; provenance is attacker-asserted JSON.
*Precondition:* any requester able to reach the adapter with a crafted dependency-tree stage.
*Fix:* derive provenance from installer-owned signed metadata or the trusted settings object, never from the request payload; treat request provenance as hints to be cross-checked, not facts.

**2. `hostPeer` target never verified for ownership/immutability — `digest_manifest`**
The external peer link target is recorded (`resolved`) but its content is never hashed, and no `owned()`/root-ownership/no-write-bit check is ever applied to `settings["hostPeer"]`. If that path is writable (misconfigured or replaced), completely unscanned code is admitted into the dependency tree under a manifest that claims only "link".
*Precondition:* hostPeer writable by the staging user or another principal, or settings mispointed.
*Fix:* at admission time, lstat the resolved peer chain: require root- or installer-owned, no group/other write, no setuid bits; optionally digest-pin the peer package and include it in the manifest.

**3. Dependency-tree scanning is done live, in place — `admit`**
Unlike package/metadata, dependency trees are not copied; the scanner reads the mutable tree while the two manifest hashes only bracket the scan. Mutation *during* the scan (reverted before the second manifest) yields the scanner evaluating a tree state that never matched either pinned manifest. ctime can't be forged backward, but nothing requires the mutate-and-revert to leave the end state identical in content — only in manifest terms, which it would be.
*Precondition:* concurrent writer to the stage — typically same-UID (partially residual, see below), but the copy-then-scan pattern exists precisely to remove this class, and it is inconsistently applied.
*Fix:* copy dependency trees to private staging exactly like packages (rewriting/recording internal links), and scan the copy.

**4. Scanner executes with full user privileges and real `HOME` — `invoke`**
The comment claims "no writable home mounts", yet `HOME` is the real home, and the adapter applies no sandboxing itself — no `close_fds` hardening review, no rlimits, no network restriction, no drop of ambient credentials in the environment beyond what it explicitly sets (any other env is stripped — good — but process privileges are intact). The entire sandboxing burden is silently delegated to the scanner (`DOCKER_HOST`, image env). If the scanner's container path fails open or is misconfigured, artifact content executes as the user.
*Precondition:* scanner sandbox misconfiguration or a scanner bug.
*Fix:* enforce defense-in-depth in the adapter: rlimits (CPU, memory, file size), `preexec` sandboxing or seatbelt/profile application where available, and a scratch `HOME`. Do not bypass or weaken the scanner — isolate the invocation.

**5. Unbounded stderr capture — `invoke`**
`stderr=subprocess.PIPE` with `subprocess.run` buffers stderr in memory without limit. A malfunctioning or compromised (post-hash-verification, e.g. interpreter-hijacked) scanner can exhaust memory.
*Fix:* cap stderr (redirect to a bounded file or `/dev/null`); it is never used anyway.

## P2

**6. Settings values unvalidated — `main`/`digest_manifest`**
`maxBytes`, `maxFiles` are trusted-config but never type/bounds-checked; a zero/negative/astronomic value silently nullifies output/time bounds. `stateRoot` check uses `endswith`, so the "qualification-only" guard accepts *any* directory of that name anywhere on disk — weaker than the intended pinning. `hostPeer`/`dockerHost`/`image` similarly unvalidated.
*Fix:* schema-validate settings: positive bounded ints, exact canonical path equality for state/staging roots, canonicalize `hostPeer`.

**7. Mid-scan mutation detection granularity — `digest_manifest.regular/walk`**
Identity pinning is correct for the copy path, but `ident()` comparison happens per-file; a file mutated *between* scanner read of the copy and the post-scan re-verification of the copy is caught — good. However the copy's modes are replicated up to `0o777`; world-writable copies
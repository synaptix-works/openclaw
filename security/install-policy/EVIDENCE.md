# Install-policy adapter hardening evidence (qualification-only)

Scope: implementation of the independent adversarial review (REVIEW.md) findings
on the qualification-only install-policy staging adapter. Final implementation is
Rust (`adapter/`, binaries: install-policy-adapter, harness, fake_scanner).
No activation against production; live OpenClaw policy untouched. Python reference
spec retained in git history only; per owner directive all implementation is Rust.

## Fixes (one commit each, branch security/install-policy-adapter-hardening)

1. P1-5/P2-8 bounded scanner I/O + verified private scanner copy exec
2. P2-6 strict settings schema validation (digest-pinned image, canonical roots, no overlap)
3. P1-1/P1-2 peer exception gated on settings trust + verified peer ownership/modes + full-tree digest pin
4. P1-3 dependency trees scanned as private exact copies (never live state)
5. P1-4 scanner isolation: scratch HOME, rlimits, own session, fd hygiene
6. P2-9/P2-10 response validation, package identity segments, inspection deadlines
7. Rust port of the complete hardened adapter (this commit), fixing two port-stage
   defects found by the battery: canonicalize-error links treated as internal
   (real security bug, caught by L6) and existence-required canonical paths

## Battery results (Rust harness, external staging, fixture artifacts only)

49/49 PASS — battery-rust/battery-results-rust.json:
- request validation: dup keys, oversize, relative/dotdot paths, name mismatch, missing manifest
- symlink battery: package links/fifo/hardlink rejected; dep-tree internal relative+absolute links admitted; escaping links rejected
- scanner integrity: hash mismatch, nonzero exit, malformed/oversized output, wrong protocol, missing decision, malformed findings all fail closed; 5MB stderr bounded (no memory exhaustion); genuine block byte-exact passthrough; warn passthrough
- settings: maxBytes zero/negative, unpinned image, malformed hash, non-qualification stateRoot, overlapping roots all rejected
- peer: valid admitted; wrong target/absent settings/writable file/escaping peer-internal link/non-peer external all rejected; provenance hints tighten only
- mutation: original-tree mutation during scan must block admission (M1s red on cb3d22b: allow, 2.2s; green on corrected candidate: block, 2.2s); both original dependency tree and private copy revalidated after scan; peer mutation detected -> fail closed; packageName dot segments rejected; stray metadata rejected; fail-closed reasons carry no artifact content

## Real ClawScan 0.4.0 regression (pinned image, colima axon-clawscan)

- harmless skill fixture: allow (matches baseline)
- reviewed archive fixture: allow (matches baseline)
- dependency tree + real 604MiB/36k-file OpenClaw host peer: reached genuine scanner, which blocked the inert fixture because somepkg has no regular package.json; block passed through unmodified. Scanner reason references private copy path, proving copy-then-scan, not dependency admission.
- Repeated all three real fixture probes after the M1s correction, 2026-11-30 06:43 UTC; adapter SHA256 6715b31f1c46ef02ab31928096ad1cf3d1a16fc23f3b118be18017311b2d0d0f. Skill and archive allow; intentionally incomplete dependency fixture block. Live config hash unchanged. Raw evidence in external battery-rust/toctou-real-20261130-0642Z. No ACPX scan or installation. Independent Guardian approval still missing.

## Known unchanged constraints

- package-role symlink rejection (documented adapter-compatibility blocker for real
  npm packages, unchanged by design; separate concern from security hardening)
- same-UID residual threat assumptions documented in REVIEW.md still apply
- qualification-only: state guard requires policy-candidate-20261129/isolated-state

## 2026-11-30 subprocess and isolation binding qualification

- Local qualification-only candidate now uses checked process/session/rlimit setup, bounded nonblocking output (1 MiB stdout/8 MiB stderr), regular-file stdin, deadline, unreaped leader observation and macOS process-group inventory. Darwin zombie-only group EPERM was reproduced and corrected; no arbitrary EPERM accepted. `cargo test --offline --bin install-policy-adapter -- --test-threads=1`: 7/7 PASS. Residual escaped-session/same-UID/container-lifetime assumptions require independent review.
- Exact approved ClawScan runtime image digest and dedicated Colima profile socket required; canonical no-follow socket inspection, owner/mode, private parent and dev/inode/mode stamp checked before and after scan. Four additional negative settings tests: alternate digest, alternate local socket, TCP endpoint and digest suffix. `cargo build --offline --release --bins && target/release/harness`: 49/49 PASS.
- Candidate binary SHA-256 `77574de1eb6101081f558e611098b84fdc5030604732fefd10fb518a93ac2bfb`. Genuine ClawScan pinned container: harmless skill ALLOW, reviewed archive ALLOW, deliberately incomplete dependency tree BLOCK, clean reconstructed reviewed archive + actual registry-integrity-verified is-number@7.0.0 dependency tree ALLOW. Seven-file exact manifest and raw results in external qualification evidence `battery-rust/profile-pin-real-20261130-0754Z`. Reconstructed tree is a fixture, not OpenClaw-native installation or ACPX approval. No package scripts executed, no scanner findings suppressed, live configuration unchanged, no remaining scanner containers. Prior candidate evidence is superseded.
- Not production qualified. Official ACPX 2026.11.11 remains rejected and exact-version migration remains unsupported; no native Devin dispatch/session recovery or Guardian approval.


## Qualification root pinning follow-up

The suffix-only state guard has been replaced by a build-time absolute canonical root pin. A qualification operator must set `OPENCLAW_QUALIFICATION_STATE_ROOT` to the reviewed, existing isolated-state directory **at build time**. If absent, the adapter denies admission. Runtime settings cannot change the approved root. The prior binary hashes and battery receipts above do not certify this new candidate. Repeat the full adversarial harness and independent Guardian review at the new exact SHA; the external harness must be made reproducible. This is still a macOS/Colima qualification artifact, not a native Windows implementation or production activation.

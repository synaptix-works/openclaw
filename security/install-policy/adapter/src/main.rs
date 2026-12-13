// Qualification candidate. Never overrides ClawScan's policy decision.
// No activation against production state is permitted by this build.
// Rust port of the hardened artifact-policy-candidate reference spec.
mod bounded;
mod json;
mod posh;

use json::J;
use posh::{canonical, ident, listdir, openat_dir, openat_file, readlinkat, read_fd_bounded, read_file_bounded_path, Fd};
use sha2::{Digest as Sha2Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_REQUEST: u64 = 1048576;
const MAX_SCANNER_BYTES: u64 = 268435456;
const PEER_MAX_BYTES: u64 = 1 << 30;
const PEER_MAX_FILES: u64 = 100000;
const SCAN_TIMEOUT: Duration = Duration::from_secs(160);
const INSPECT_TIMEOUT: Duration = Duration::from_secs(480);
// This candidate is intentionally bound to the reviewed qualification
// deployment. A future scanner image/profile change requires requalification.
const QUALIFIED_IMAGE: &str = "ghcr.io/openclaw/clawscan-runtime@sha256:c7723e88a47f4ff61530a7f3140b0c72f51293ab8514435c7c3aeb518a8000b1";
const QUALIFIED_SOCKET: &str = "/Users/shahab/.colima/axon-clawscan/docker.sock";
const QUALIFIED_DOCKER_HOST: &str = "unix:///Users/shahab/.colima/axon-clawscan/docker.sock";

type Res<T> = Result<T, String>;

fn uid() -> u32 {
    unsafe { libc::getuid() }
}

fn need(cond: bool, msg: &str) -> Res<()> {
    if cond {
        Ok(())
    } else {
        Err(msg.to_string())
    }
}

fn owned(st: &libc::stat, kind: Option<u32>) -> Res<()> {
    need(
        st.st_uid == uid() && !posh::has_mode_bits(st, 0o022) && !posh::has_mode_bits(st, 0o6000),
        "unsafe owner or mode",
    )?;
    if let Some(k) = kind {
        need((st.st_mode as u32) & libc::S_IFMT as u32 == k, "unexpected file type")?;
    }
    Ok(())
}

fn open_dir(p: &Path) -> Res<Fd> {
    let mut fd = posh::open_root()?;
    for comp in p.components() {
        let name = match comp {
            std::path::Component::RootDir => continue,
            std::path::Component::Normal(os) => os.to_string_lossy().into_owned(),
            _ => return Err("noncanonical source".into()),
        };
        let newfd = openat_dir(fd.raw(), &name)?;
        fd = newfd;
        let st = posh::fstat(&fd)?;
        need(st.st_uid == 0 || st.st_uid == uid(), "untrusted ancestor owner")?;
        need(
            !posh::has_mode_bits(&st, 0o022) || posh::has_mode_bits(&st, 0o1000),
            "unsafe ancestor permissions",
        )?;
    }
    owned(&posh::fstat(&fd)?, Some(libc::S_IFDIR as u32))?;
    Ok(fd)
}

// ---------- settings ----------

struct Settings {
    state_root: PathBuf,
    staging_root: PathBuf,
    scanner: PathBuf,
    host_peer: Option<PathBuf>,
    docker_host: String,
    image: String,
    scanner_sha256: String,
    max_bytes: u64,
    max_files: u64,
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// Qualification authority is pinned by the reviewed build, never supplied by
// the request or mutable settings. An unpinned binary must fail closed.
const QUALIFIED_STATE_ROOT: Option<&str> = option_env!("OPENCLAW_QUALIFICATION_STATE_ROOT");

fn require_qualified_state_root(state_root: &Path, pin: Option<&str>) -> Res<()> {
    let pin = pin.ok_or("qualification state root not pinned at build time")?;
    let expected = canonical(pin)?;
    need(
        expected.file_name().and_then(|n| n.to_str()) == Some("isolated-state")
            && expected.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str())
                == Some("policy-candidate-20261129"),
        "qualification pin must identify isolated state",
    )?;
    // Require a real existing canonical directory, not a loose path that
    // merely has the expected suffix. Do not accept aliases or symlinks.
    let resolved = std::fs::canonicalize(&expected)
        .map_err(|_| "qualification pinned root unavailable")?;
    need(resolved == expected && expected.is_dir(), "qualification pin not canonical")?;
    need(state_root == expected, "qualification state root differs from build pin")?;
    Ok(())
}

fn validate_settings(j: &J) -> Res<Settings> {
    need(j.is_obj(), "settings must be an object")?;
    let get_str = |key: &str| -> Res<String> {
        match j.get(key).and_then(|v| v.as_str()) {
            Some(s) if !s.is_empty() && s.len() <= 4096 => Ok(s.to_string()),
            _ => Err(format!("invalid settings field: {}", key)),
        }
    };
    for key in ["stateRoot", "stagingRoot", "scanner", "dockerHost", "image", "scannerSha256"] {
        get_str(key)?;
    }
    let host_peer = match j.get("hostPeer") {
        None | Some(J::Null) => None,
        Some(v) => match v.as_str() {
            Some(s) if !s.is_empty() => Some(s.to_string()),
            Some(_) => None,
            None => return Err("invalid settings field: hostPeer".into()),
        },
    };
    let bounded_int = |key: &str| -> Res<u64> {
        match j.get(key) {
            Some(J::Num(n)) => n
                .as_u64()
                .ok_or_else(|| format!("invalid settings bound: {}", key)),
            _ => Err(format!("invalid settings bound: {}", key)),
        }
    };
    let max_bytes = bounded_int("maxBytes")?;
    let max_files = bounded_int("maxFiles")?;
    need((1024..=(4u64 << 30)).contains(&max_bytes), "maxBytes out of range")?;
    need((1..=1000000).contains(&max_files), "maxFiles out of range")?;
    let scanner_sha256 = get_str("scannerSha256")?;
    need(is_hex64(&scanner_sha256), "scanner hash malformed")?;
    let image = get_str("image")?;
    need(image == QUALIFIED_IMAGE, "scanner image differs from qualified digest")?;
    let docker_host = get_str("dockerHost")?;
    need(docker_host == QUALIFIED_DOCKER_HOST, "docker host differs from qualified profile")?;
    let state_root = canonical(&get_str("stateRoot")?)?;
    let staging_root = canonical(&get_str("stagingRoot")?)?;
    require_qualified_state_root(&state_root, QUALIFIED_STATE_ROOT)?;
    need(
        state_root != staging_root
            && !staging_root.ancestors().any(|a| a == state_root)
            && !state_root.ancestors().any(|a| a == staging_root),
        "state and staging roots overlap",
    )?;
    let host_peer = match host_peer {
        Some(p) => Some(canonical(&p)?),
        None => None,
    };
    Ok(Settings {
        state_root,
        staging_root,
        scanner: PathBuf::from(get_str("scanner")?),
        host_peer,
        docker_host,
        image,
        scanner_sha256,
        max_bytes,
        max_files,
    })
}

// ---------- request matching helpers (replacements for the small regexes) ----------

fn charset_ok(s: &str, extra: &[u8]) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || extra.contains(&b))
}

fn is_stage_name(name: &str) -> bool {
    match name.strip_prefix(".openclaw-install-stage-") {
        Some(rest) => charset_ok(rest, b"-"),
        None => false,
    }
}

// /private/tmp/openclaw/openclaw-<chars>/npm-package-metadata.json
fn is_metadata_tmp_path(path: &str) -> bool {
    if let Some(rest) = path.strip_prefix("/private/tmp/openclaw/openclaw-") {
        if let Some(head) = rest.strip_suffix("/npm-package-metadata.json") {
            return !head.contains('/') && charset_ok(head, b"-");
        }
    }
    false
}

// /private/tmp/openclaw/openclaw-plugin-<chars>/extract/package
fn is_archive_tmp_path(path: &str) -> bool {
    if let Some(rest) = path.strip_prefix("/private/tmp/openclaw/openclaw-plugin-") {
        if let Some(head) = rest.strip_suffix("/extract/package") {
            return !head.contains('/') && charset_ok(head, b"-");
        }
    }
    false
}

// (?:@[a-z0-9_.-]+/)?[a-z0-9_.-]+
fn is_package_name(name: &str) -> bool {
    fn seg_ok(s: &str) -> bool {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
    }
    if let Some(rest) = name.strip_prefix('@') {
        if let Some((scope, base)) = rest.split_once('/') {
            return seg_ok(scope) && seg_ok(base) && !base.contains('/');
        }
        return false;
    }
    seg_ok(name) && !name.contains('/')
}

// ---------- peer verification ----------

#[derive(PartialEq, Debug, Clone)]
enum PeerEntry {
    File { size: u64, sha256: String },
    Link { target: String },
    Special { mode: u32 },
}
type PeerPin = BTreeMap<String, PeerEntry>;

fn verify_host_peer(settings: &Settings) -> Res<PeerPin> {
    // The trusted host peer is an operator-declared settings path, never a request
    // value. Verify the full ownership/mode chain and digest-pin the peer tree so
    // any mutation before or during the scan is detected by manifest comparison.
    let peer = match &settings.host_peer {
        Some(p) => canonical(p.to_str().ok_or("noncanonical source")?)?,
        None => return Err("host peer not configured".into()),
    };
    {
        let mut fd = posh::open_root()?;
        for comp in peer.components() {
            let name = match comp {
                std::path::Component::RootDir => continue,
                std::path::Component::Normal(os) => os.to_string_lossy().into_owned(),
                _ => return Err("noncanonical source".into()),
            };
            let newfd = openat_dir(fd.raw(), &name)?;
            fd = newfd;
            let st = posh::fstat(&fd)?;
            need(st.st_uid == 0 || st.st_uid == uid(), "untrusted peer ancestor owner")?;
            need(
                !posh::has_mode_bits(&st, 0o022) || posh::has_mode_bits(&st, 0o1000),
                "unsafe peer ancestor permissions",
            )?;
        }
        let st = posh::fstat(&fd)?;
        need(
            (st.st_uid == 0 || st.st_uid == uid())
                && !posh::has_mode_bits(&st, 0o022)
                && !posh::has_mode_bits(&st, 0o6000),
            "untrusted host peer",
        )?;
        need((st.st_mode as u32) & (libc::S_IFMT as u32) == libc::S_IFDIR as u32, "host peer not a directory")?;
    }
    struct PinState {
        entries: PeerPin,
        total: u64,
        count: u64,
        deadline: Instant,
    }
    fn pin_file(st_state: &mut PinState, dirfd: libc::c_int, name: &str, st: &libc::stat, key: &str) -> Res<()> {
        need((st.st_mode as u32) & (libc::S_IFMT as u32) == libc::S_IFREG as u32, "unexpected peer file type")?;
        need(
            (st.st_uid == 0 || st.st_uid == uid()) && !posh::has_mode_bits(st, 0o022) && !posh::has_mode_bits(st, 0o6000),
            "untrusted peer file",
        )?;
        need(
            (st.st_size as u64) <= PEER_MAX_BYTES && st_state.total + st.st_size as u64 <= PEER_MAX_BYTES,
            "peer byte limit",
        )?;
        let f = openat_file(dirfd, name)?;
        need(ident(&posh::fstat(&f)?) == ident(st), "peer file changed before open")?;
        let mut sha = Sha256::new();
        let mut length: u64 = 0;
        let mut buf = vec![0u8; 1024 * 1024];
        loop {
            need(Instant::now() < st_state.deadline, "peer inspection time limit")?;
            let n = unsafe { libc::read(f.raw(), buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
            if n < 0 {
                let e = std::io::Error::last_os_error();
                if e.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(format!("peer read failed: {}", e));
            }
            if n == 0 {
                break;
            }
            length += n as u64;
            need(length <= st.st_size as u64, "peer file grew")?;
            sha.update(&buf[..n as usize]);
        }
        need(
            length == st.st_size as u64 && ident(&posh::fstat(&f)?) == ident(st),
            "peer file changed during inspection",
        )?;
        st_state.total += length;
        st_state.entries.insert(
            key.to_string(),
            PeerEntry::File {
                size: length,
                sha256: hex::encode(sha.finalize()),
            },
        );
        Ok(())
    }
    fn pin_walk(st_state: &mut PinState, peer_root: &Path, fd: &Fd, rel: &str, depth: u32) -> Res<()> {
        need(depth <= 64, "peer depth limit")?;
        let start = posh::fstat(fd)?;
        for name in listdir(fd, PEER_MAX_FILES.saturating_sub(st_state.count), st_state.deadline)? {
            need(Instant::now() < st_state.deadline, "peer inspection time limit")?;
            st_state.count += 1;
            need(st_state.count <= PEER_MAX_FILES, "peer entry limit")?;
            let key = format!("{}{}", rel, name);
            let st = posh::fstatat_nofollow(fd.raw(), &name)?;
            need(
                (st.st_uid == 0 || st.st_uid == uid()) && !posh::has_mode_bits(&st, 0o6000),
                "untrusted peer entry",
            )?;
            let ftype = (st.st_mode as u32) & (libc::S_IFMT as u32);
            if ftype == libc::S_IFDIR as u32 {
                need(!posh::has_mode_bits(&st, 0o022), "writable peer directory")?;
                let child = openat_dir(fd.raw(), &name)?;
                need(ident(&posh::fstat(&child)?) == ident(&st), "peer directory changed")?;
                pin_walk(st_state, peer_root, &child, &format!("{}/", key), depth + 1)?;
            } else if ftype == libc::S_IFREG as u32 {
                pin_file(st_state, fd.raw(), &name, &st, &key)?;
            } else if ftype == libc::S_IFLNK as u32 {
                let target = readlinkat(fd.raw(), &name)?;
                // A peer symlink may only ever resolve inside the peer itself; the pin
                // covers peer content, so escaping content would be unpinned.
                let joined = peer_root.join(&key);
                let resolved = std::fs::canonicalize(&joined).map_err(|_| "peer link escapes root")?;
                need(resolved.starts_with(peer_root), "peer link escapes root")?;
                st_state.entries.insert(key, PeerEntry::Link { target });
            } else {
                st_state.entries.insert(key, PeerEntry::Special { mode: st.st_mode as u32 });
            }
        }
        need(ident(&posh::fstat(fd)?) == ident(&start), "peer directory changed during inspection")?;
        Ok(())
    }
    let mut st_state = PinState {
        entries: BTreeMap::new(),
        total: 0,
        count: 0,
        deadline: Instant::now() + INSPECT_TIMEOUT,
    };
    let fd = open_dir(&peer)?;
    pin_walk(&mut st_state, &peer, &fd, "", 0)?;
    Ok(st_state.entries)
}

// ---------- request validation ----------

enum Role {
    Package,
    Metadata,
    DependencyTree,
}

fn check_request(d: &J, s: &Settings) -> Res<(PathBuf, Role)> {
    need(d.is_obj() && d.get("protocolVersion").and_then(|v| v.as_i64()) == Some(1), "unsupported protocol")?;
    let target_type = d.get("targetType").and_then(|v| v.as_str()).unwrap_or("");
    let target_name = d.get("targetName").and_then(|v| v.as_str()).unwrap_or("");
    need(
        (target_type == "skill" || target_type == "plugin") && !target_name.is_empty(),
        "invalid target",
    )?;
    let source_path_kind = d.get("sourcePathKind").and_then(|v| v.as_str()).unwrap_or("");
    need(source_path_kind == "file" || source_path_kind == "directory", "invalid path kind")?;
    let empty = J::Obj(vec![]);
    let req = d.get("request").unwrap_or(&empty);
    let plugin = d.get("plugin").unwrap_or(&empty);
    let origin = d.get("origin").unwrap_or(&empty);
    let provenance = d.get("source").unwrap_or(&empty);
    need(
        req.is_obj()
            && matches!(req.get("mode").and_then(|v| v.as_str()), Some("install") | Some("update")),
        "invalid request mode",
    )?;
    need(
        origin.is_obj() && origin.get("type").and_then(|v| v.as_str()).map(|t| !t.is_empty()) == Some(true),
        "invalid origin",
    )?;
    need(provenance.is_obj(), "invalid provenance")?;
    let path = canonical(d.get("sourcePath").and_then(|v| v.as_str()).ok_or("noncanonical source")?)?;
    let state = &s.state_root;
    need(
        state.file_name().map(|n| n.to_string_lossy()) == Some("isolated-state".into())
            && state.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy())
                == Some("policy-candidate-20261129".into()),
        "qualification-only state guard",
    )?;
    if target_type == "skill" {
        need(
            req.get("kind").and_then(|v| v.as_str()) == Some("skill-install") && source_path_kind == "directory",
            "unsupported skill stage",
        )?;
        let base = s.staging_root.join("local-inputs");
        need(
            path.parent() == Some(base.as_path()) && path.file_name().map(|n| n.to_string_lossy()) == Some(target_name.into()),
            "skill must be explicitly staged",
        )?;
        let manifest = path.join("SKILL.md");
        need(
            manifest.is_file() && !manifest.symlink_metadata().map(|m| m.file_type().is_symlink()).unwrap_or(false),
            "missing skill manifest",
        )?;
        return Ok((path, Role::Package));
    }
    need(
        plugin.is_obj() && plugin.get("pluginId").and_then(|v| v.as_str()) == Some(target_name),
        "plugin identity mismatch",
    )?;
    let role = plugin.get("contentType").and_then(|v| v.as_str()).unwrap_or("");
    let kind = req.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    need(kind == "plugin-archive" || kind == "plugin-npm", "unsupported plugin source")?;
    // Each admitted plugin source is an actual installer-owned stage, never arbitrary home paths.
    let mut stage: Option<PathBuf> = None;
    let mut relative: Option<Vec<String>> = None;
    for base in [state.join("extensions"), state.join("npm/projects")] {
        if let Ok(rel) = path.strip_prefix(&base) {
            let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            if !parts.is_empty() && is_stage_name(&parts[0]) {
                stage = Some(base.join(&parts[0]));
                relative = Some(parts[1..].to_vec());
                break;
            }
        }
    }
    if role == "dependency-tree" {
        need(
            origin.get("type").and_then(|v| v.as_str()) == Some("plugin-dependency-tree")
                && stage.as_deref() == Some(path.as_path())
                && source_path_kind == "directory",
            "invalid dependency root",
        )?;
        return Ok((path, Role::DependencyTree));
    }
    if kind == "plugin-npm" && source_path_kind == "file" {
        // Genuine ClawScan separately validates the exact npm metadata tuple and file name.
        need(
            role == "package" && path.file_name().map(|n| n.to_string_lossy()) == Some("npm-package-metadata.json".into()),
            "invalid npm metadata filename",
        )?;
        need(
            stage.is_some() || is_metadata_tmp_path(&path.to_string_lossy()),
            "metadata outside installer staging",
        )?;
        return Ok((path, Role::Metadata));
    }
    need(
        (role == "package" || role == "bundle") && source_path_kind == "directory",
        "unsupported package stage",
    )?;
    if kind == "plugin-archive" {
        need(is_archive_tmp_path(&path.to_string_lossy()), "archive outside installer staging")?;
    } else {
        let name = plugin.get("packageName").and_then(|v| v.as_str()).unwrap_or("");
        need(is_package_name(name), "invalid package identity")?;
        need(
            name.split('/').all(|seg| seg != "." && seg != ".."),
            "invalid package identity segment",
        )?;
        let expected: Vec<String> = std::iter::once("node_modules".to_string())
            .chain(name.split('/').map(|s| s.to_string()))
            .collect();
        let rel_ok = match &relative {
            None => false,
            Some(r) => r.is_empty() || *r == expected,
        };
        need(stage.is_some() && rel_ok, "npm package outside managed stage")?;
    }
    Ok((path, Role::Package))
}

// ---------- manifest digest + copying ----------

#[derive(PartialEq, Debug, Clone)]
enum Entry {
    File { size: u64, sha256: String, mode: u32 },
    Dir { mode: u32 },
    Link { target: Option<String>, resolved: String, peer_pin: Option<PeerPin> },
}
type Manifest = BTreeMap<String, Entry>;

struct Digester<'a> {
    settings: &'a Settings,
    copy_root: Option<PathBuf>,
    dependencies: bool,
    request: Option<&'a J>,
    entries: Manifest,
    total: u64,
    count: u64,
    deadline: Instant,
    peer_cache: Option<PeerPin>,
}

impl<'a> Digester<'a> {
    fn peer_pin(&mut self) -> Res<PeerPin> {
        if self.peer_cache.is_none() {
            self.peer_cache = Some(verify_host_peer(self.settings)?);
        }
        Ok(self.peer_cache.clone().unwrap_or_default())
    }

    fn regular(&mut self, fd: &Fd, name: &str, st: &libc::stat, key: &str, out: Option<PathBuf>) -> Res<()> {
        owned(st, Some(libc::S_IFREG as u32))?;
        need(st.st_nlink == 1, "hard link rejected")?;
        need(
            (st.st_size as u64) <= self.settings.max_bytes && self.total + st.st_size as u64 <= self.settings.max_bytes,
            "byte limit",
        )?;
        let f = openat_file(fd.raw(), name)?;
        need(ident(&posh::fstat(&f)?) == ident(st), "file changed before open")?;
        let mut dest: Option<std::fs::File> = None;
        if let Some(ref op) = out {
            dest = Some(
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(op)
                    .map_err(|_| "copy create failed")?,
            );
        }
        let mut sha = Sha256::new();
        let mut length: u64 = 0;
        let mut buf = vec![0u8; 1024 * 1024];
        let result = (|| -> Res<()> {
            loop {
                need(Instant::now() < self.deadline, "inspection time limit")?;
                let n = unsafe { libc::read(f.raw(), buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
                if n < 0 {
                    let e = std::io::Error::last_os_error();
                    if e.kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    return Err(format!("read failed: {}", e));
                }
                if n == 0 {
                    break;
                }
                length += n as u64;
                need(length <= st.st_size as u64, "file grew")?;
                sha.update(&buf[..n as usize]);
                if let Some(ref mut df) = dest {
                    df.write_all(&buf[..n as usize]).map_err(|_| "copy write failed")?;
                }
            }
            need(
                length == st.st_size as u64 && ident(&posh::fstat(&f)?) == ident(st),
                "file changed during inspection",
            )?;
            Ok(())
        })();
        drop(dest);
        result?;
        if let Some(ref op) = out {
            use std::os::unix::fs::PermissionsExt;
            let perm = std::fs::Permissions::from_mode((st.st_mode as u32) & 0o777);
            let _ = std::fs::set_permissions(op, perm);
        }
        self.total += length;
        self.entries.insert(
            key.to_string(),
            Entry::File {
                size: length,
                sha256: hex::encode(sha.finalize()),
                mode: (st.st_mode as u32) & 0o777,
            },
        );
        Ok(())
    }

    fn walk(&mut self, fd: &Fd, rel: &str, out: Option<PathBuf>, depth: u32, scan_root: &Path) -> Res<()> {
        need(depth <= 64, "depth limit")?;
        let start = posh::fstat(fd)?;
        owned(&start, Some(libc::S_IFDIR as u32))?;
        for name in listdir(fd, self.settings.max_files.saturating_sub(self.count), self.deadline)? {
            need(Instant::now() < self.deadline, "inspection time limit")?;
            self.count += 1;
            need(self.count <= self.settings.max_files, "entry limit")?;
            need(!name.is_empty() && name != "." && name != ".." && !name.contains('/'), "invalid path component")?;
            let key = format!("{}{}", rel, name);
            let st = posh::fstatat_nofollow(fd.raw(), &name)?;
            let ftype = (st.st_mode as u32) & (libc::S_IFMT as u32);
            if ftype == libc::S_IFDIR as u32 {
                owned(&st, Some(libc::S_IFDIR as u32))?;
                let child = openat_dir(fd.raw(), &name)?;
                need(ident(&posh::fstat(&child)?) == ident(&st), "directory changed")?;
                let childout = out.as_ref().map(|o| o.join(&name));
                if let Some(ref co) = childout {
                    std::fs::create_dir(co).map_err(|_| "copy mkdir failed")?;
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(co, std::fs::Permissions::from_mode(0o700));
                }
                self.entries.insert(format!("{}/", key), Entry::Dir { mode: (st.st_mode as u32) & 0o777 });
                self.walk(&child, &format!("{}/", key), childout.clone(), depth + 1, scan_root)?;
                if let Some(ref co) = childout {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(co, std::fs::Permissions::from_mode((st.st_mode as u32) & 0o777));
                }
            } else if ftype == libc::S_IFREG as u32 {
                self.regular(fd, &name, &st, &key, out.as_ref().map(|o| o.join(&name)))?;
            } else if ftype == libc::S_IFLNK as u32 && self.dependencies {
                need(st.st_uid == uid(), "untrusted link owner")?;
                let link = readlinkat(fd.raw(), &name)?;
                let real = posh::realpath_loose(&scan_root.join(&key));
                let internal = real.starts_with(scan_root);
                let empty = J::Obj(vec![]);
                let req = self.request.unwrap_or(&empty);
                let src = req.get("source").unwrap_or(&empty);
                let inner = req.get("request").unwrap_or(&empty);
                let peername = self
                    .settings
                    .host_peer
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned());
                let is_peer = peername.is_some()
                    && Path::new(&key).file_name().map(|n| n.to_string_lossy().into_owned()) == peername
                    && Path::new(&key).parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy()) == Some("node_modules".into())
                    && self.settings.host_peer.as_deref() == Some(real.as_path())
                    && inner.get("kind").and_then(|v| v.as_str()) == Some("plugin-npm")
                    && src.get("kind").and_then(|v| v.as_str()) == Some("npm")
                    && src.get("network").and_then(|v| v.as_bool()) == Some(true)
                    && src.get("mutable").and_then(|v| v.as_bool()) == Some(false)
                    && matches!(src.get("authority").and_then(|v| v.as_str()), Some("official") | Some("third-party"));
                need(internal || is_peer, "dependency link escapes root")?;
                need(ident(&posh::fstatat_nofollow(fd.raw(), &name)?) == ident(&st), "dependency link changed")?;
                // Internal resolutions are recorded relative to the inspected root so the
                // original tree and its private copy produce identical manifests. Absolute
                // internal links are rewritten when copied, so their raw target is rooted
                // out of the manifest; the resolution is the pinned invariant.
                let link_is_abs = link.starts_with('/');
                let target_field = if !link_is_abs || !internal { Some(link.clone()) } else { None };
                let resolved_field = if internal {
                    real.strip_prefix(scan_root)
                        .map(|r| r.to_string_lossy().into_owned())
                        .unwrap_or_default()
                } else {
                    real.to_string_lossy().into_owned()
                };
                let pin = if is_peer { Some(self.peer_pin()?) } else { None };
                self.entries.insert(
                    key.clone(),
                    Entry::Link {
                        target: target_field,
                        resolved: resolved_field,
                        peer_pin: pin,
                    },
                );
                if let Some(ref o) = out {
                    let outlink = o.join(&name);
                    if !link_is_abs {
                        std::os::unix::fs::symlink(&link, &outlink).map_err(|_| "copy symlink failed")?;
                    } else if internal {
                        let copyroot = self.copy_root.clone().ok_or("copy root missing")?;
                        let reltarget = real.strip_prefix(scan_root).map_err(|_| "link resolution failed")?;
                        std::os::unix::fs::symlink(copyroot.join(reltarget), &outlink).map_err(|_| "copy symlink failed")?;
                    } else {
                        std::os::unix::fs::symlink(&link, &outlink).map_err(|_| "copy symlink failed")?;
                    }
                }
            } else {
                return Err("symbolic or special file rejected".into());
            }
        }
        need(ident(&posh::fstat(fd)?) == ident(&start), "directory changed during inspection")?;
        Ok(())
    }
}

fn digest_manifest(
    path: &Path,
    settings: &Settings,
    copy_to: Option<PathBuf>,
    dependencies: bool,
    request: Option<&J>,
) -> Res<Manifest> {
    let path = canonical(path.to_str().ok_or("noncanonical source")?)?;
    let mut dg = Digester {
        settings,
        copy_root: copy_to.clone(),
        dependencies,
        request,
        entries: BTreeMap::new(),
        total: 0,
        count: 0,
        deadline: Instant::now() + INSPECT_TIMEOUT,
        peer_cache: None,
    };
    if path.is_dir() {
        let fd = open_dir(&path)?;
        if let Some(ref ct) = copy_to {
            std::fs::create_dir(ct).map_err(|_| "copy root create failed")?;
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(ct, std::fs::Permissions::from_mode(0o700));
        }
        dg.walk(&fd, "", copy_to, 0, &path)?;
    } else {
        let parent = path.parent().ok_or("noncanonical source")?;
        let fd = open_dir(parent)?;
        let name = path.file_name().ok_or("noncanonical source")?.to_string_lossy().into_owned();
        let st = posh::fstatat_nofollow(fd.raw(), &name)?;
        dg.regular(&fd, &name, &st, &name, copy_to)?;
    }
    Ok(dg.entries)
}

// ---------- scanner invocation ----------

fn qualified_socket_stamp() -> Res<(u64, u64, u32, u32)> {
    let socket = canonical(QUALIFIED_SOCKET)?;
    let parent = open_dir(socket.parent().ok_or("missing docker socket parent")?)?;
    let parent_stat = posh::fstat(&parent)?;
    need(parent_stat.st_mode as u32 & 0o777 == 0o700, "docker profile parent is not private")?;
    let st = posh::fstatat_nofollow(parent.raw(), "docker.sock")?;
    owned(&st, Some(libc::S_IFSOCK as u32))?;
    need(st.st_mode as u32 & 0o777 == 0o600, "docker socket is not private")?;
    Ok((st.st_dev as u64, st.st_ino as u64, st.st_uid, st.st_mode as u32))
}

fn invoke(d: &J, s: &Settings) -> Res<Vec<u8>> {
    let socket_before = qualified_socket_stamp()?;
    let scanner = canonical(s.scanner.to_str().ok_or("noncanonical source")?)?;
    let meta = scanner.metadata().map_err(|_| "scanner stat failed")?;
    {
        use std::os::unix::fs::MetadataExt;
        let st_mode = meta.mode();
        need(meta.uid() == uid() && st_mode & 0o022 == 0 && st_mode & 0o6000 == 0, "unsafe owner or mode")?;
        need(meta.file_type().is_file(), "unexpected file type")?;
        need(meta.len() <= MAX_SCANNER_BYTES, "scanner exceeds size bound")?;
    }
    let payload = read_file_bounded_path(&scanner, MAX_SCANNER_BYTES)?;
    need(
        hex::encode(Sha256::digest(&payload)) == s.scanner_sha256,
        "scanner identity changed",
    )?;
    // Execute a verified private copy so the hashed bytes are exactly the executed
    // bytes; the original scanner path can no longer be swapped between hash and exec.
    let tmp = s.staging_root.join("tmp").join(format!("scanner-invoke-{}", std::process::id()));
    std::fs::create_dir(&tmp).map_err(|_| "scanner temp create failed")?;
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o700));
    let cleanup = tmp.clone();
    let result = (|| -> Res<Vec<u8>> {
        let run = tmp.join("scanner");
        {
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&run).map_err(|_| "scanner copy failed")?;
            f.write_all(&payload).map_err(|_| "scanner copy write failed")?;
        }
        let _ = std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700));
        need(read_file_bounded_path(&run, MAX_SCANNER_BYTES)? == payload, "scanner copy differs")?;
        // The scanner receives a private regular-file stdin and bounded output
        // pipes. No blocked input writer or unbounded output file can outlive it.
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        let home = tmp.join("home");
        std::fs::DirBuilder::new().mode(0o700).create(&home).map_err(|_| "scanner home create failed")?;
        let input = d.to_compact();
        need(input.len() as u64 <= MAX_REQUEST, "scanner request exceeds bound")?;
        let input_path = tmp.join("scanner.input");
        {
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&input_path).map_err(|_| "scanner input create failed")?;
            f.write_all(&input).map_err(|_| "scanner input write failed")?;
        }
        let input_fd = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&input_path).map_err(|_| "scanner input open failed")?;
        let mut cmd = std::process::Command::new(&run);
        cmd.arg("openclaw-install-policy")
            .stdin(input_fd)
            .env_clear()
            .env("PATH", "/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME", &home)
            .env("TMPDIR", s.staging_root.join("tmp"))
            .env("DOCKER_HOST", &s.docker_host)
            .env("CLAWSCAN_SANDBOX_IMAGE", &s.image);
        let raw = bounded::run(&mut cmd, SCAN_TIMEOUT)?;
        need(qualified_socket_stamp()? == socket_before, "docker socket identity changed during inspection")?;
        Ok(raw)
    })();
    let _ = std::fs::remove_dir_all(&cleanup);
    let raw = result?;
    let response = json::parse_strict(&raw).map_err(|_| "invalid scanner response".to_string())?;
    need(
        response.is_obj()
            && response.get("protocolVersion").and_then(|v| v.as_i64()) == Some(1)
            && matches!(response.get("decision").and_then(|v| v.as_str()), Some("allow") | Some("warn") | Some("block")),
        "invalid scanner response",
    )?;
    // Fields the adapter itself consumes are validated here. Any other scanner
    // fields are passed through unmodified and must be treated as unvalidated
    // scanner data by downstream consumers.
    if let Some(reason) = response.get("reason") {
        need(
            reason.as_str().map(|r| r.len() <= 65536) == Some(true),
            "invalid scanner reason",
        )?;
    }
    if let Some(J::Arr(findings)) = response.get("findings") {
        need(findings.len() <= 10000, "invalid scanner findings")?;
        for finding in findings {
            need(finding.is_obj(), "invalid scanner finding")?;
            for field in ["ruleId", "severity", "message"] {
                if let Some(v) = finding.get(field) {
                    need(v.as_str().map(|x| x.len() <= 65536) == Some(true), "invalid scanner finding field")?;
                }
            }
        }
    } else if response.get("findings").is_some() {
        return Err("invalid scanner findings".into());
    }
    Ok(raw)
}

// ---------- admission ----------

fn admit(d: &J, s: &Settings) -> Res<Vec<u8>> {
    let (path, role) = check_request(d, s)?;
    // Every role is scanned as a private exact copy: the scanner never reads live
    // installer state, so mutation of the original artifact during the scan cannot
    // desynchronize what the scanner evaluates from what was pinned.
    let tmp = s.staging_root.join("tmp").join(format!("exact-artifact-{}", std::process::id()));
    std::fs::create_dir(&tmp).map_err(|_| "artifact temp create failed")?;
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o700));
    let cleanup = tmp.clone();
    let result = (|| -> Res<Vec<u8>> {
        let copyname = match role {
            Role::Metadata => path.file_name().ok_or("noncanonical source")?.to_string_lossy().into_owned(),
            Role::DependencyTree => "tree".to_string(),
            Role::Package => "package".to_string(),
        };
        let copy = tmp.join(copyname);
        let before = digest_manifest(&path, s, Some(copy.clone()), matches!(role, Role::DependencyTree), Some(d))?;
        let copycheck = digest_manifest(&copy, s, None, matches!(role, Role::DependencyTree), Some(d))?;
        need(before == copycheck, if matches!(role, Role::DependencyTree) { "tree copy differs" } else { "artifact copy differs" })?;
        let mut forwarded = match d {
            J::Obj(pairs) => pairs.clone(),
            _ => return Err("invalid request".into()),
        };
        for (k, v) in forwarded.iter_mut() {
            if k == "sourcePath" {
                *v = J::Str(copy.to_string_lossy().into_owned());
            }
        }
        let request = J::Obj(forwarded);
        let raw = invoke(&request, s)?;
        if matches!(role, Role::DependencyTree) {
            let after_copy = digest_manifest(&copy, s, None, true, Some(d))?;
            let after_orig = digest_manifest(&path, s, None, true, Some(d))?;
            need(before == after_copy && before == after_orig, "dependency tree changed during inspection")?;
        } else {
            let after_orig = digest_manifest(&path, s, None, false, None)?;
            let after_copy = digest_manifest(&copy, s, None, false, None)?;
            need(before == after_orig && before == after_copy, "artifact changed during inspection")?;
        }
        Ok(raw)
    })();
    let _ = std::fs::remove_dir_all(&cleanup);
    result
}

fn fail_closed(reason: &str) {
    let out = format!(
        "{{\"protocolVersion\":1,\"decision\":\"block\",\"reason\":{}}}",
        serde_json::to_string(&format!("Qualification admission failed closed: {}", reason)).unwrap_or_else(|_| "\"error\"".into())
    );
    println!("{}", out);
}

fn run() -> Res<Vec<u8>> {
    let args: Vec<String> = std::env::args().collect();
    need(args.len() == 2, "qualification settings required")?;
    let settings_path = canonical(&args[1])?;
    {
        let meta = settings_path.metadata().map_err(|_| "settings stat failed")?;
        use std::os::unix::fs::MetadataExt;
        need(meta.uid() == uid() && meta.mode() & 0o022 == 0 && meta.mode() & 0o6000 == 0, "unsafe owner or mode")?;
        need(meta.file_type().is_file(), "unexpected file type")?;
    }
    let settings_raw = read_file_bounded_path(&settings_path, MAX_REQUEST)?;
    need(settings_raw.len() as u64 <= MAX_REQUEST, "request exceeds bound")?;
    let settings_j = json::parse_strict(&settings_raw)?;
    let settings = validate_settings(&settings_j)?;
    let mut input = Vec::new();
    use std::io::Read;
    let mut stdin = std::io::stdin();
    let mut buf = vec![0u8; 65536];
    loop {
        let n = stdin.read(&mut buf).map_err(|_| "stdin read failed")?;
        if n == 0 {
            break;
        }
        input.extend_from_slice(&buf[..n]);
        if input.len() as u64 > MAX_REQUEST {
            return Err("request exceeds bound".into());
        }
    }
    let d = json::parse_strict(&input)?;
    admit(&d, &settings)
}

fn main() {
    match std::panic::catch_unwind(run) {
        Ok(Ok(raw)) => {
            let _ = std::io::stdout().write_all(&raw);
            let _ = std::io::stdout().flush();
        }
        Ok(Err(msg)) => fail_closed(&msg),
        Err(_) => fail_closed("internal error"),
    }
}

#[cfg(test)]
mod state_pin_tests {
    use super::*;

    #[test]
    fn unpinned_build_rejects_settings_state() {
        assert!(require_qualified_state_root(Path::new("/not-authorized"), None).is_err());
    }

    #[test]
    fn same_suffix_does_not_authorize_another_root() {
        let base = std::env::temp_dir().join(format!("openclaw-pin-test-{}", std::process::id()));
        let a = base.join("a/policy-candidate-20261129/isolated-state");
        let b = base.join("b/policy-candidate-20261129/isolated-state");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let a = std::fs::canonicalize(a).unwrap();
        let b = std::fs::canonicalize(b).unwrap();
        let pin = a.to_str().unwrap();
        let accepted = require_qualified_state_root(&a, Some(pin));
        let rejected = require_qualified_state_root(&b, Some(pin));
        let wrong = require_qualified_state_root(&a, Some("relative/isolated-state"));
        std::fs::remove_dir_all(base).unwrap();
        assert!(accepted.is_ok());
        assert!(rejected.is_err());
        assert!(wrong.is_err());
    }
}

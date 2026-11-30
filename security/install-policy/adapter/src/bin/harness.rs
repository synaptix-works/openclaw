// Adversarial qualification battery (Rust port) for the hardened install-policy adapter.
// Runs entirely in the external staging area against fixture artifacts only.
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const BASE: &str = "/Users/shahab/.local/share/openclaw-security/policy-hardening-20261129";
const BAT: &str = "/Users/shahab/.local/share/openclaw-security/policy-hardening-20261129/battery-rust";
const REAL_SETTINGS: &str = "/Users/shahab/.local/share/openclaw-security/policy-candidate-20261129/qualification-settings.json";
const STATE: &str = "/Users/shahab/.local/share/openclaw-security/policy-candidate-20261129/isolated-state";
const SHARE: &str = "/Users/shahab/.local/share/openclaw-security/staging/policy-candidate-20261129";
fn adapter_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/release/install-policy-adapter")
}
fn fake_scanner_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/release/fake_scanner")
}

struct Results(Vec<serde_json::Value>);
impl Results {
    fn note(&mut self, tid: &str, name: &str, pass: bool, detail: String) {
        println!("{} {} {} - {}", if pass { "PASS" } else { "FAIL" }, tid, name, &detail.chars().take(150).collect::<String>());
        self.0.push(json!({"test": tid, "name": name, "pass": pass, "detail": detail}));
    }
}

fn sha256_hex(path: &Path) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(std::fs::read(path).unwrap_or_default()))
}

fn run_adapter(settings: &Path, input: &[u8]) -> (serde_json::Value, Vec<u8>) {
    let mut child = Command::new("/usr/bin/env")
        .arg(adapter_path())
        .arg(settings)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn adapter");
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().expect("wait adapter");
    let parsed = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| json!({"_unparseable": String::from_utf8_lossy(&out.stdout[..out.stdout.len().min(300)])}));
    (parsed, out.stdout)
}

fn make_settings(tag: &str, mutate: impl Fn(&mut serde_json::Value)) -> PathBuf {
    let mut s: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(REAL_SETTINGS).unwrap()).unwrap();
    s["scanner"] = json!(fake_scanner_path().to_string_lossy());
    s["scannerSha256"] = json!(sha256_hex(&fake_scanner_path()));
    mutate(&mut s);
    let p = PathBuf::from(BAT).join(format!("settings-{}.json", tag));
    std::fs::write(&p, serde_json::to_string(&s).unwrap()).unwrap();
    p
}

fn mode(m: &str) {
    std::fs::write(PathBuf::from(BAT).join("fake-scanner-mode"), m).unwrap();
}

fn expect_block(out: &serde_json::Value) -> bool {
    out.get("decision").and_then(|v| v.as_str()) == Some("block")
}

fn skill_fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = PathBuf::from(SHARE).join("local-inputs").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("SKILL.md"), "# fixture\n").unwrap();
    for (rel, content) in files {
        let fp = d.join(rel);
        match *content {
            "<fifo>" => {
                let c = std::ffi::CString::new(fp.to_string_lossy().as_bytes()).unwrap();
                unsafe { libc::mkfifo(c.as_ptr(), 0o644) };
            }
            "<link-etc>" => {
                let _ = std::os::unix::fs::symlink("/etc", &fp);
            }
            _ => std::fs::write(&fp, content).unwrap(),
        }
    }
    d
}

fn skill_req(name: &str) -> Vec<u8> {
    serde_json::to_string(&json!({
        "protocolVersion": 1,
        "sourcePath": format!("{}/local-inputs/{}", SHARE, name),
        "sourcePathKind": "directory",
        "targetType": "skill",
        "targetName": name,
        "origin": {"type": "path", "spec": "x"},
        "source": {"kind": "local-path", "authority": "user", "mutable": true, "network": false},
        "request": {"kind": "skill-install", "mode": "install", "requestedSpecifier": "x"},
        "plugin": null
    }))
    .unwrap()
    .into_bytes()
}

fn tree_fixture(tag: &str) -> PathBuf {
    let stage = PathBuf::from(STATE).join("extensions").join(format!(".openclaw-install-stage-{}", tag));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(stage.join("node_modules")).unwrap();
    std::fs::write(stage.join("package.json"), "{\"name\":\"fixture\"}").unwrap();
    stage
}

fn tree_req(stage: &Path, prov: Option<serde_json::Value>) -> Vec<u8> {
    serde_json::to_string(&json!({
        "protocolVersion": 1,
        "sourcePath": stage.to_string_lossy(),
        "sourcePathKind": "directory",
        "targetType": "plugin",
        "targetName": "acpx",
        "origin": {"type": "plugin-dependency-tree"},
        "source": prov.unwrap_or_else(|| json!({"kind": "npm", "authority": "official", "mutable": false, "network": true})),
        "request": {"kind": "plugin-npm", "mode": "install", "requestedSpecifier": "@openclaw/acpx@2026.11.9"},
        "plugin": {"contentType": "dependency-tree", "pluginId": "acpx"}
    }))
    .unwrap()
    .into_bytes()
}

fn reset_peer(writable: bool, escapelink: bool, pads: u32) -> PathBuf {
    let root = PathBuf::from(BASE).join("fake-peer-rust");
    let _ = std::fs::remove_dir_all(&root);
    let peer = root.join("openclaw");
    std::fs::create_dir_all(&peer).unwrap();
    std::fs::write(peer.join("package.json"), "{\"name\":\"openclaw\",\"version\":\"0.0.0-test\"}").unwrap();
    std::fs::write(peer.join("index.js"), "// peer fixture\n").unwrap();
    for i in 0..pads {
        std::fs::write(peer.join(format!("pad{}", i)), "y".repeat(1000000)).unwrap();
    }
    if escapelink {
        let _ = std::os::unix::fs::symlink("/etc/passwd", peer.join("escape"));
    }
    if writable {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(peer.join("index.js"), std::fs::Permissions::from_mode(0o666)).unwrap();
    }
    peer
}

fn main() {
    let _ = std::fs::create_dir_all(BAT);
    let mut res = Results(Vec::new());
    let fake = make_settings("base", |_| {});
    mode("allow");

    // ---------- request validation battery ----------
    let (out, _) = run_adapter(&fake, b"{\"protocolVersion\":1,\"protocolVersion\":1}");
    res.note("R1", "duplicate keys rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    let big = vec![b' '; 1048578];
    let (out, _) = run_adapter(&fake, &big);
    res.note("R2", "oversized stdin rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    let mut r: serde_json::Value = serde_json::from_slice(&skill_req("x")).unwrap();
    r["sourcePath"] = json!("relative/path");
    let (out, _) = run_adapter(&fake, serde_json::to_string(&r).unwrap().as_bytes());
    res.note("R3", "relative sourcePath rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    r["sourcePath"] = json!("/Users/shahab/../etc");
    let (out, _) = run_adapter(&fake, serde_json::to_string(&r).unwrap().as_bytes());
    res.note("R4", "dotdot sourcePath rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    skill_fixture("bt-skill-ok", &[]);
    let mut r: serde_json::Value = serde_json::from_slice(&skill_req("bt-skill-ok")).unwrap();
    r["targetName"] = json!("other-name");
    let (out, _) = run_adapter(&fake, serde_json::to_string(&r).unwrap().as_bytes());
    res.note("R5", "targetName/path mismatch rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    let mut r: serde_json::Value = serde_json::from_slice(&skill_req("bt-skill-ok")).unwrap();
    r.as_object_mut().unwrap().remove("protocolVersion");
    let (out, _) = run_adapter(&fake, serde_json::to_string(&r).unwrap().as_bytes());
    res.note("R6", "missing protocolVersion rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    let nomd = PathBuf::from(SHARE).join("local-inputs/bt-skill-nomd");
    let _ = std::fs::remove_dir_all(&nomd);
    std::fs::create_dir_all(&nomd).unwrap();
    let (out, _) = run_adapter(&fake, &skill_req("bt-skill-nomd"));
    res.note("R8", "skill without SKILL.md rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());

    // ---------- symlink/special battery ----------
    skill_fixture("bt-skill-link", &[("evil", "<link-etc>")]);
    let (out, _) = run_adapter(&fake, &skill_req("bt-skill-link"));
    res.note("L1", "symlink in package rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    skill_fixture("bt-skill-fifo", &[("pipe", "<fifo>")]);
    let (out, _) = run_adapter(&fake, &skill_req("bt-skill-fifo"));
    res.note("L3", "fifo in package rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    let d = skill_fixture("bt-skill-hard", &[("real.txt", "x")]);
    std::fs::hard_link(d.join("real.txt"), d.join("hard.txt")).unwrap();
    let (out, _) = run_adapter(&fake, &skill_req("bt-skill-hard"));
    res.note("L2", "hardlink in package rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    mode("scan-capture");
    skill_fixture("bt-skill-ok2", &[("index.txt", "hello")]);
    let (out, _) = run_adapter(&fake, &skill_req("bt-skill-ok2"));
    let scanned = out["reason"].as_str().unwrap_or("").to_string();
    res.note(
        "L4",
        "clean skill admitted; scanner sees copy",
        out["decision"] == "allow" && scanned.contains("/tmp/exact-artifact-"),
        scanned,
    );
    mode("allow");
    let stage = tree_fixture("btl1");
    std::os::unix::fs::symlink("../package.json", stage.join("node_modules/rel-link")).unwrap();
    let (out, _) = run_adapter(&fake, &tree_req(&stage, None));
    res.note("L5", "dep-tree internal relative link admitted", out["decision"] == "allow", out["reason"].as_str().unwrap_or("").into());
    let stage = tree_fixture("btl2");
    std::os::unix::fs::symlink("../../../../../../../../etc", stage.join("node_modules/esc-link")).unwrap();
    let (out, _) = run_adapter(&fake, &tree_req(&stage, None));
    res.note("L6", "dep-tree escaping link rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    let stage = tree_fixture("btl3");
    let target = stage.join("package.json");
    std::os::unix::fs::symlink(&target, stage.join("node_modules/abs-link")).unwrap();
    let (out, _) = run_adapter(&fake, &tree_req(&stage, None));
    res.note("L7", "dep-tree absolute internal link admitted", out["decision"] == "allow", out["reason"].as_str().unwrap_or("").into());

    // ---------- scanner integrity battery ----------
    let badsettings = make_settings("badhash", |s| s["scannerSha256"] = json!("0".repeat(64)));
    let (out, _) = run_adapter(&badsettings, &skill_req("bt-skill-ok2"));
    res.note("S1", "scanner hash mismatch rejected", expect_block(&out) && out["reason"].as_str().unwrap_or("").contains("scanner identity changed"), out["reason"].as_str().unwrap_or("").into());
    for (m, tid, desc) in [
        ("exit1", "S2", "scanner nonzero exit"),
        ("malformed", "S3", "scanner malformed output"),
        ("nodecision", "S4", "scanner missing decision"),
        ("badproto", "S5", "scanner wrong protocol"),
        ("oversized", "S6", "scanner oversized stdout"),
        ("badfinding", "S8", "scanner malformed findings"),
    ] {
        mode(m);
        let (out, _) = run_adapter(&fake, &skill_req("bt-skill-ok2"));
        res.note(tid, &format!("{} fails closed", desc), expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    }
    mode("huge-stderr");
    let t0 = std::time::Instant::now();
    let (out, _) = run_adapter(&fake, &skill_req("bt-skill-ok2"));
    res.note("S7", "5MB scanner stderr bounded, no exhaustion", out["decision"] == "allow", format!("decision={} elapsed={:.1}s", out["decision"], t0.elapsed().as_secs_f64()));
    mode("block");
    let (_, raw) = run_adapter(&fake, &skill_req("bt-skill-ok2"));
    let expect = "{\"protocolVersion\":1,\"decision\":\"block\",\"reason\":\"scanner genuine block\",\"findings\":[{\"ruleId\":\"test.rule\",\"severity\":\"critical\",\"message\":\"test finding\"}]}\n";
    res.note("S9", "genuine scanner block passes through byte-exact", raw == expect.as_bytes(), if raw == expect.as_bytes() { "bytes match".into() } else { format!("got: {}", String::from_utf8_lossy(&raw[..raw.len().min(200)])) });
    mode("warn");
    let (out, _) = run_adapter(&fake, &skill_req("bt-skill-ok2"));
    res.note("S10", "scanner warn passes through", out["decision"] == "warn" && out["reason"] == "test warning", out.to_string());
    mode("allow");

    // ---------- settings battery ----------
    for (tag, key, val, desc) in [
        ("c1", "maxBytes", json!(0), "maxBytes zero"),
        ("c2", "maxBytes", json!(-5), "maxBytes negative"),
        ("c3", "image", json!("unpinned:latest"), "image without digest pin"),
        ("c4", "scannerSha256", json!("zz"), "malformed scanner hash"),
        ("c7", "image", json!(format!("ghcr.io/openclaw/clawscan-runtime@sha256:{}", "0".repeat(64))), "unqualified digest"),
        ("c8", "dockerHost", json!("unix:///var/run/docker.sock"), "different local Docker socket"),
        ("c9", "dockerHost", json!("tcp://127.0.0.1:2375"), "network Docker endpoint"),
        ("c10", "image", json!("ghcr.io/openclaw/clawscan-runtime@sha256:c7723e88a47f4ff61530a7f3140b0c72f51293ab8514435c7c3aeb518a8000b1:extra"), "malformed digest suffix"),
    ] {
        let s = make_settings(tag, |s| s[key] = val.clone());
        let (out, _) = run_adapter(&s, &skill_req("bt-skill-ok2"));
        res.note(tag.to_uppercase().as_str(), &format!("{} rejected", desc), expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    }
    let s = make_settings("c5", |s| s["stateRoot"] = json!("/Users/shahab"));
    let (out, _) = run_adapter(&s, &skill_req("bt-skill-ok2"));
    res.note("C5", "canonical non-qualification stateRoot hits guard", expect_block(&out) && out["reason"].as_str().unwrap_or("").contains("qualification-only state guard"), out["reason"].as_str().unwrap_or("").into());
    let s = make_settings("c6", |s| {
        let sr = s["stateRoot"].clone();
        s["stagingRoot"] = sr;
    });
    let (out, _) = run_adapter(&s, &skill_req("bt-skill-ok2"));
    res.note("C6", "overlapping roots rejected", expect_block(&out) && out["reason"].as_str().unwrap_or("").contains("overlap"), out["reason"].as_str().unwrap_or("").into());

    // ---------- peer battery ----------
    let peer = reset_peer(false, false, 0);
    let peersettings = make_settings("peer", |s| s["hostPeer"] = json!(peer.to_string_lossy()));
    let stage = tree_fixture("btp1");
    std::os::unix::fs::symlink(&peer, stage.join("node_modules/openclaw")).unwrap();
    let (out, _) = run_adapter(&peersettings, &tree_req(&stage, None));
    res.note("P1", "valid peer link admitted", out["decision"] == "allow", out["reason"].as_str().unwrap_or("").into());
    std::fs::remove_file(stage.join("node_modules/openclaw")).unwrap();
    std::os::unix::fs::symlink(PathBuf::from(BASE).join("fake-peer-rust"), stage.join("node_modules/openclaw")).unwrap();
    let (out, _) = run_adapter(&peersettings, &tree_req(&stage, None));
    res.note("P2", "peer link wrong target rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    let nopeer = make_settings("nopeer", |s| {
        s.as_object_mut().unwrap().remove("hostPeer");
    });
    std::fs::remove_file(stage.join("node_modules/openclaw")).unwrap();
    std::os::unix::fs::symlink(&peer, stage.join("node_modules/openclaw")).unwrap();
    let (out, _) = run_adapter(&nopeer, &tree_req(&stage, None));
    res.note("P3", "absent hostPeer: perfect provenance still rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    let (out, _) = run_adapter(&peersettings, &tree_req(&stage, Some(json!({"kind": "npm", "authority": "official", "mutable": true, "network": true}))));
    res.note("P4", "inconsistent provenance hint tightens to reject", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    reset_peer(true, false, 0);
    let (out, _) = run_adapter(&peersettings, &tree_req(&stage, None));
    res.note("P5", "writable peer file rejected", expect_block(&out) && out["reason"].as_str().unwrap_or("").contains("untrusted peer file"), out["reason"].as_str().unwrap_or("").into());
    reset_peer(false, true, 0);
    let (out, _) = run_adapter(&peersettings, &tree_req(&stage, None));
    res.note("P6", "peer-internal escaping link rejected", expect_block(&out) && out["reason"].as_str().unwrap_or("").contains("peer link escapes root"), out["reason"].as_str().unwrap_or("").into());
    reset_peer(false, false, 0);
    std::os::unix::fs::symlink("/etc", stage.join("node_modules/sneaky")).unwrap();
    let (out, _) = run_adapter(&peersettings, &tree_req(&stage, None));
    res.note("P7", "non-peer external link rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    std::fs::remove_file(stage.join("node_modules/sneaky")).unwrap();

    // ---------- mutation battery ----------
    mode("slow");
    let stage = tree_fixture("btm1s");
    std::fs::create_dir_all(stage.join("node_modules/dep")).unwrap();
    std::fs::write(stage.join("node_modules/dep/code.js"), "original").unwrap();
    let depclone = stage.join("node_modules/dep/code.js");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop2 = stop.clone();
    let depclone2 = depclone.clone();
    let t = std::thread::spawn(move || {
        while !stop2.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = std::fs::write(&depclone2, format!("mutated-{:?}", std::time::Instant::now()));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    });
    let t0 = std::time::Instant::now();
    let (out, _) = run_adapter(&peersettings, &tree_req(&stage, None));
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    t.join().unwrap();
    let el = t0.elapsed().as_secs_f64();
    res.note("M1s", "original dependency tree mutation must block admission", expect_block(&out), format!("decision={} elapsed={:.1}s", out["decision"], el));
    // M3s: peer continuously mutated during slow scan -> pin mismatch fails closed
    let _ = std::fs::remove_file(stage.join("node_modules/openclaw"));
    std::os::unix::fs::symlink(&peer, stage.join("node_modules/openclaw")).unwrap();
    let peerfile = peer.join("index.js");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop2 = stop.clone();
    let pf = peerfile.clone();
    let t = std::thread::spawn(move || {
        while !stop2.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = std::fs::write(&pf, format!("// mutated {:?}\n", std::time::Instant::now()));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    });
    let (out, _) = run_adapter(&peersettings, &tree_req(&stage, None));
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    t.join().unwrap();
    let reason = out["reason"].as_str().unwrap_or("");
    res.note("M3s", "peer mutation during scan detected, fails closed", expect_block(&out) && (reason.contains("changed during inspection") || reason.contains("peer")), reason.into());
    mode("allow");
    let (out, _) = run_adapter(&peersettings, &tree_req(&stage, None));
    res.note("M4", "unmutated peer scan admits", out["decision"] == "allow", out["reason"].as_str().unwrap_or("").into());

    // ---------- package identity battery ----------
    for nm in ["@x/..", "..", "."] {
        let mut r: serde_json::Value = serde_json::from_slice(&tree_req(&stage, None)).unwrap();
        r["plugin"] = json!({"contentType": "package", "pluginId": "acpx", "packageName": nm});
        r["origin"] = json!({"type": "plugin-package", "packageName": nm});
        r["sourcePath"] = json!(format!("{}/npm/projects/.openclaw-install-stage-zz/node_modules/x", STATE));
        let (out, _) = run_adapter(&peersettings, serde_json::to_string(&r).unwrap().as_bytes());
        res.note(&format!("R10:{}", nm), "packageName exact dot segment rejected", expect_block(&out) && out["reason"].as_str().unwrap_or("").contains("segment"), out["reason"].as_str().unwrap_or("").into());
    }
    // R11 stray metadata path
    let md = PathBuf::from(BASE).join("stray-metadata");
    let _ = std::fs::remove_dir_all(&md);
    std::fs::create_dir_all(&md).unwrap();
    std::fs::write(md.join("npm-package-metadata.json"), "{}").unwrap();
    let r = json!({
        "protocolVersion": 1,
        "sourcePath": md.join("npm-package-metadata.json").to_string_lossy(),
        "sourcePathKind": "file",
        "targetType": "plugin",
        "targetName": "acpx",
        "origin": {"type": "plugin-npm", "packageName": "@openclaw/acpx"},
        "source": {"kind": "npm", "authority": "official", "mutable": false, "network": true},
        "request": {"kind": "plugin-npm", "mode": "install", "requestedSpecifier": "x"},
        "plugin": {"contentType": "package", "pluginId": "acpx", "packageName": "@openclaw/acpx"}
    });
    let (out, _) = run_adapter(&peersettings, serde_json::to_string(&r).unwrap().as_bytes());
    res.note("R11", "stray npm metadata path rejected", expect_block(&out), out["reason"].as_str().unwrap_or("").into());
    // V2 fail-closed reason safety
    let (out, _) = run_adapter(&peersettings, b"{\"protocolVersion\":1,\"sourcePathKind\":\"directory\",\"targetType\":\"skill\"}");
    let reason = out["reason"].as_str().unwrap_or("");
    res.note("V2", "fail-closed reason has no artifact/exception content", expect_block(&out) && !reason.contains("/Users/") && !reason.contains("Traceback"), reason.into());

    let passed = res.0.iter().filter(|r| r["pass"] == true).count();
    let total = res.0.len();
    std::fs::write(
        PathBuf::from(BAT).join("battery-results-rust.json"),
        serde_json::to_string_pretty(&res.0).unwrap(),
    )
    .unwrap();
    println!("battery complete: {}/{}", passed, total);
    std::process::exit(if passed == total { 0 } else { 1 });
}

//! Offline CLI regressions. No provider traffic or real credentials are used.
//! Run: cargo test --offline --test batch_cli -- --nocapture
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const MODEL: &str = "fixture/model:batch";
const RESULTS: &str = "{\"custom_id\":\"one\",\"response\":{\"status_code\":200}}\n{\"custom_id\":\"two\",\"response\":{\"status_code\":200}}\n";
const ERRORS: &str = "{\"custom_id\":\"bad-one\",\"error\":{\"code\":\"fixture\"}}\n{\"custom_id\":\"bad-two\",\"error\":{\"code\":\"fixture\"}}\n";

// An executable fixture at the existing curl boundary, never a production hook.
const CURL: &str = r###"
use std::{env,fs,io::{self,Read,Write},process};
fn main() {
    let a: Vec<String> = env::args().collect();
    let method = a.windows(2).find(|x| x[0] == "-X").map(|x| x[1].as_str()).unwrap_or("");
    let url = a.iter().find(|x| x.starts_with("https://")).map(String::as_str).unwrap_or("");
    let path = url.strip_prefix("https://openrouter.ai/api/v1").unwrap_or("");
    let mut input = String::new();
    io::stdin().read_to_string(&mut input).unwrap();
    let root = env::var("ORINTEL_FIXTURE_ROOT").unwrap();
    let mut log = fs::OpenOptions::new().create(true).append(true).open(format!("{root}/requests.log")).unwrap();
    writeln!(log, "{method} {url}").unwrap();
    let mode = env::var("ORINTEL_FIXTURE_MODE").unwrap();
    if mode == "transport" { process::exit(7); }
    let (body, status) = if mode == "http401" {
        (r#"{"error":{"message":"fixture authentication failure"}}"#, 401)
    } else if method == "POST" && path == "/batches" {
        match mode.as_str() {
            "missing-id" => (r#"{"status":"validating"}"#, 202),
            "empty-id" => (r#"{"id":"","status":"validating"}"#, 202),
            "bad-json" => ("invalid json", 202),
            _ => (r#"{"id":"batch-fixture","status":"validating"}"#, 202),
        }
    } else if method == "GET" && path == "/batches/batch-fixture" {
        match mode.as_str() {
            "jsonl" | "file-error" => (r#"{"id":"batch-fixture","status":"completed","output_file_id":"out-fixture","error_file_id":"err-fixture","usage":{"cost":0.2}}"#, 200),
            "usage-only" => (r#"{"id":"batch-fixture","status":"completed","results":[],"usage":{"input":10,"output":4}}"#, 200),
            _ => (r#"{"id":"batch-fixture","status":"completed","results":[],"usage":{"cost":0.2}}"#, 200),
        }
    } else if method == "GET" && path.starts_with("/files/") {
        if mode == "file-error" {
            (r#"{"error":{"message":"fixture file unavailable"}}"#, 503)
        } else if path == "/files/out-fixture/content" {
            ("{\"custom_id\":\"one\",\"response\":{\"status_code\":200}}\n{\"custom_id\":\"two\",\"response\":{\"status_code\":200}}\n", 200)
        } else if path == "/files/err-fixture/content" {
            ("{\"custom_id\":\"bad-one\",\"error\":{\"code\":\"fixture\"}}\n{\"custom_id\":\"bad-two\",\"error\":{\"code\":\"fixture\"}}\n", 200)
        } else { process::exit(97); }
    } else if method == "GET" && path == "/batches" {
        (r#"{"data":[]}"#, 200)
    } else { process::exit(97); };
    write!(io::stdout(), "{body}\n__HTTP__{status}").unwrap();
    io::stdout().flush().unwrap();
    if mode == "nonzero-2xx" { process::exit(7); }
}
"###;

struct Suite {
    root: PathBuf,
    bin: PathBuf,
}

impl Suite {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("orintel-offline-{}-{stamp}", std::process::id()));
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let source = root.join("curl.rs");
        fs::write(&source, CURL).unwrap();
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let result = Command::new(rustc)
            .args(["--edition=2021", "-o"])
            .arg(bin.join("curl"))
            .arg(source)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "fixture compiler: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        Self { root, bin }
    }

    fn case(&self, name: &str) -> Case {
        let root = self.root.join(name);
        fs::create_dir_all(root.join("harness")).unwrap();
        let case = Case {
            root,
            bin: self.bin.clone(),
        };
        case.prices("0", "0.01");
        case.job(5);
        case
    }
}

impl Drop for Suite {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct Case {
    root: PathBuf,
    bin: PathBuf,
}

impl Case {
    fn prices(&self, prompt: &str, completion: &str) {
        write_json(
            &self.root.join("harness/catalog.json"),
            &json!({
                "data":[{"id":MODEL,"pricing":{"prompt":prompt,"completion":completion}}]
            }),
        );
    }

    fn job(&self, max_tokens: u64) {
        write_json(
            &self.root.join("job.json"),
            &json!({
                "requests":[{"custom_id":"one","messages":[{"role":"user","content":"fixture"}],"max_tokens":max_tokens}]
            }),
        );
    }

    fn run(&self, args: &[&str], mode: &str, credential: bool) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_orintel"));
        cmd.args(args)
            .current_dir(&self.root)
            .stdin(Stdio::null())
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .env("TZ", "UTC")
            .env("ORINTEL_FIXTURE_MODE", mode)
            .env("ORINTEL_FIXTURE_ROOT", &self.root);
        if credential {
            cmd.env("OR_404_BATCH_API_KEY", "fixture-sentinel-not-a-real-key");
        }
        cmd.output().unwrap()
    }

    fn submit(&self, mode: &str, credential: bool) -> Output {
        self.run(
            &["batch", "submit", "404", MODEL, "job.json"],
            mode,
            credential,
        )
    }

    fn submit_ok(&self) {
        let out = self.submit("success", true);
        assert!(
            out.status.success(),
            "positive submit: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(self.meta()["batch_id"], "batch-fixture");
    }

    fn meta_path(&self) -> Option<PathBuf> {
        fs::read_dir(self.root.join("jobs"))
            .ok()?
            .next()?
            .ok()
            .map(|e| e.path().join("meta.json"))
    }

    fn meta(&self) -> Value {
        self.meta_path()
            .map(|p| read_json(&p))
            .unwrap_or(Value::Null)
    }

    fn total(&self) -> f64 {
        read_json(&self.root.join("harness/ledger.json"))["spend"]["total"]
            .as_f64()
            .unwrap_or(0.0)
    }

    fn requests(&self) -> usize {
        fs::read_to_string(self.root.join("requests.log"))
            .unwrap_or_default()
            .lines()
            .count()
    }
}

fn read_json(path: &Path) -> Value {
    fs::read(path)
        .ok()
        .and_then(|s| serde_json::from_slice(&s).ok())
        .unwrap_or(Value::Null)
}

fn write_json(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
}

fn check(errors: &mut Vec<String>, name: &str, passed: bool, detail: String) {
    eprintln!("{} {name}: {detail}", if passed { "PASS" } else { "FAIL" });
    if !passed {
        errors.push(format!("{name}: {detail}"));
    }
}

#[test]
fn batch_cli_error_recovery_and_cost_contracts() {
    let suite = Suite::new();
    let mut errors = Vec::new();

    let c = suite.case("valid-submit");
    c.submit_ok();
    check(
        &mut errors,
        "valid submission persists real response id",
        c.meta()["status"] == "submitted" && c.requests() == 1,
        format!("status={}, requests={}", c.meta()["status"], c.requests()),
    );

    for (mode, credential) in [
        ("success", false),
        ("transport", true),
        ("http401", true),
        ("missing-id", true),
        ("empty-id", true),
        ("bad-json", true),
        ("nonzero-2xx", true),
    ] {
        let c = suite.case(&format!("submit-{mode}-{credential}"));
        let out = c.submit(mode, credential);
        check(
            &mut errors,
            &format!("submit rejects {mode}, credential={credential}"),
            !out.status.success() && c.meta()["status"] != "submitted",
            format!(
                "exit={:?}, status={}, batch_id={}",
                out.status.code(),
                c.meta()["status"],
                c.meta()["batch_id"]
            ),
        );
        if !credential {
            check(
                &mut errors,
                "missing credential sends no request",
                c.requests() == 0,
                format!("requests={}", c.requests()),
            );
        }
    }

    for mode in ["http401", "transport"] {
        for sub in ["poll", "status"] {
            let c = suite.case(&format!("{sub}-{mode}"));
            let args = if sub == "poll" {
                vec!["batch", sub, "404", "batch-fixture"]
            } else {
                vec!["batch", sub, "404"]
            };
            let out = c.run(&args, mode, true);
            check(
                &mut errors,
                &format!("{sub} reports {mode} as failure"),
                !out.status.success(),
                format!("exit={:?}", out.status.code()),
            );
        }
    }

    let c = suite.case("repeated-fetch");
    c.submit_ok();
    let first = c.run(&["batch", "fetch", "404", "batch-fixture"], "success", true);
    let first_total = c.total();
    let second = c.run(&["batch", "fetch", "404", "batch-fixture"], "success", true);
    check(
        &mut errors,
        "fetch reconciliation is idempotent",
        first.status.success()
            && second.status.success()
            && (first_total - 0.2).abs() < 1e-10
            && (c.total() - 0.2).abs() < 1e-10,
        format!("first_total={first_total}, second_total={}", c.total()),
    );

    let c = suite.case("jsonl");
    c.submit_ok();
    let out = c.run(&["batch", "fetch", "404", "batch-fixture"], "jsonl", true);
    let jdir = c.meta_path().unwrap().parent().unwrap().to_path_buf();
    let results = fs::read_to_string(jdir.join("results.jsonl")).unwrap_or_default();
    let file_errors = fs::read_to_string(jdir.join("errors.jsonl")).unwrap_or_default();
    check(
        &mut errors,
        "JSONL output and error files retain exact record bytes",
        out.status.success() && results == RESULTS && file_errors == ERRORS,
        format!(
            "result_bytes={}, error_bytes={}",
            results.len(),
            file_errors.len()
        ),
    );

    let c = suite.case("file-failure");
    c.submit_ok();
    let out = c.run(
        &["batch", "fetch", "404", "batch-fixture"],
        "file-error",
        true,
    );
    check(
        &mut errors,
        "failed result retrieval does not settle the job",
        !out.status.success() && c.meta()["status"] != "completed" && c.total() == 0.0,
        format!(
            "exit={:?}, status={}, total={}",
            out.status.code(),
            c.meta()["status"],
            c.total()
        ),
    );

    let c = suite.case("cost-estimate");
    c.submit_ok();
    let estimate = c.meta()["estimate_usd"].as_f64().unwrap_or(-1.0);
    check(
        &mut errors,
        "five output tokens at USD0.01 per token estimate USD0.05",
        (estimate - 0.05).abs() < 1e-10,
        format!("estimate={estimate}"),
    );

    let c = suite.case("cost-limit");
    c.job(30);
    let out = c.submit("success", true);
    check(
        &mut errors,
        "USD0.30 task rejected before provider submission",
        !out.status.success() && c.requests() == 0,
        format!("exit={:?}, requests={}", out.status.code(), c.requests()),
    );

    let c = suite.case("cost-reconciliation");
    c.prices("0.01", "0.02");
    c.job(1);
    c.submit_ok();
    let out = c.run(
        &["batch", "fetch", "404", "batch-fixture"],
        "usage-only",
        true,
    );
    check(
        &mut errors,
        "usage fallback uses catalog USD-per-token units",
        out.status.success() && (c.total() - 0.18).abs() < 1e-10,
        format!("total={}", c.total()),
    );

    assert!(
        errors.is_empty(),
        "{} contract failures:\n{}",
        errors.len(),
        errors.join("\n")
    );
}

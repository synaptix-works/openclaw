//! Chat Completions batch bodies and output limits follow OpenRouter's published contract.
//! https://openrouter.ai/docs/batch-quickstart (Build the batch).
use serde_json::{json, Value};
use std::{
    fs,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
#[test]
fn nested_chat_bodies_price_actual_limits_before_admission() {
    let root = std::env::temp_dir().join(format!(
        "orintel-body-review-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(root.join("bin")).unwrap();
    let fake = r###"
use std::{env,fs,io::{self,Read,Write}};
fn main(){
 let mut input=String::new();io::stdin().read_to_string(&mut input).unwrap();
 let root=env::var("FIXTURE_ROOT").unwrap();
 let mut log=fs::OpenOptions::new().create(true).append(true).open(format!("{root}/requests.log")).unwrap();
 writeln!(log,"request").unwrap();
 print!("{}\n__HTTP__202",r#"{"id":"batch-body","status":"validating"}"#);
}
"###;
    fs::write(root.join("curl.rs"), fake).unwrap();
    let compiled = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--edition=2021", "-o"])
        .arg(root.join("bin/curl"))
        .arg(root.join("curl.rs"))
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "fixture build: {}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let mut failures = Vec::new();
    for (name, limits, prompt, completion, expected_cost, expected_output, admitted) in [
        (
            "small",
            json!({"max_tokens":5}),
            "0",
            "0.01",
            0.05,
            5.0,
            true,
        ),
        (
            "large",
            json!({"max_tokens":5000}),
            "0",
            "0.0001",
            0.5,
            5000.0,
            false,
        ),
        (
            "modern",
            json!({"max_completion_tokens":5}),
            "0",
            "0.01",
            0.05,
            5.0,
            true,
        ),
        (
            "documented-default",
            json!({}),
            "0",
            "0.0001",
            0.1024,
            1024.0,
            true,
        ),
        (
            "nested-messages",
            json!({"max_tokens":5}),
            "0.001",
            "0",
            0.009,
            5.0,
            true,
        ),
    ] {
        let dir = root.join(name);
        fs::create_dir_all(dir.join("harness")).unwrap();
        fs::write(dir.join("harness/catalog.json"),serde_json::to_vec(&json!({"data":[{"id":"fixture/body:batch","pricing":{"prompt":prompt,"completion":completion}}]})).unwrap()).unwrap();
        let mut body = limits;
        body["messages"] = json!([{"role":"user","content":"fixture"}]);
        fs::write(dir.join("job.json"),serde_json::to_vec(&json!({"endpoint":"/v1/chat/completions","requests":[{"custom_id":"one","body":body}]})).unwrap()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_orintel"))
            .args(["batch", "submit", "404", "fixture/body:batch", "job.json"])
            .current_dir(&dir)
            .stdin(Stdio::null())
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", root.join("bin").display()),
            )
            .env("TZ", "UTC")
            .env("OR_404_BATCH_API_KEY", "fixture-sentinel-not-a-real-key")
            .env("FIXTURE_ROOT", &dir)
            .output()
            .unwrap();
        let requests = fs::read_to_string(dir.join("requests.log"))
            .unwrap_or_default()
            .lines()
            .count();
        if !admitted {
            if output.status.success() || requests != 0 {
                failures.push(format!(
                    "{name}: over-budget body admitted; exit={:?}, requests={requests}",
                    output.status.code()
                ));
            }
            continue;
        }
        if !output.status.success() {
            failures.push(format!(
                "{name}: valid body rejected: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
            continue;
        }
        let job = fs::read_dir(dir.join("jobs"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let meta: Value =
            serde_json::from_slice(&fs::read(job.join("meta.json")).unwrap()).unwrap();
        let cost = meta["estimate_usd"].as_f64().unwrap();
        let out = meta["est_out_tok"].as_f64().unwrap();
        if (cost - expected_cost).abs() > 1e-10 || out != expected_output || requests != 1 {
            failures.push(format!("{name}: expected cost={expected_cost}, output={expected_output}, one request; got cost={cost}, output={out}, requests={requests}"));
        }
    }
    assert!(
        failures.is_empty(),
        "nested-body pricing failures:\n{}",
        failures.join("\n")
    );
    fs::remove_dir_all(root).unwrap();
}

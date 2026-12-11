//! A successful error-file download may contain one JSON object with an error field.
use serde_json::{json, Value};
use std::{
    fs,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
#[test]
fn one_record_error_file_is_content_not_transport_failure() {
    let root = std::env::temp_dir().join(format!(
        "orintel-file-review-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(root.join("bin")).unwrap();
    fs::create_dir_all(root.join("harness")).unwrap();
    let fake = r###"
use std::{env,io::{self,Read}};
fn main() {
 let a:Vec<String>=env::args().collect();
 let url=a.iter().find(|x|x.starts_with("https://")).unwrap();
 let method=a.windows(2).find(|x|x[0]=="-X").unwrap()[1].as_str();
 let mut input=String::new();io::stdin().read_to_string(&mut input).unwrap();
 let body=if method=="POST" && url.ends_with("/batches") {
  r#"{"id":"batch-single","status":"validating"}"#
 } else if url.ends_with("/batches/batch-single") {
  r#"{"id":"batch-single","status":"completed","error_file_id":"err-single","usage":{"cost":0}}"#
 } else if url.ends_with("/files/err-single/content") {
  r#"{"custom_id":"failed-request","error":{"code":"upstream_error","message":"fixture result"}}"#
 } else {std::process::exit(97)};
 print!("{body}\n\n__HTTP__200");
}
"###;
    fs::write(root.join("curl.rs"), fake).unwrap();
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let compiled = Command::new(compiler)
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
    fs::write(root.join("harness/catalog.json"),serde_json::to_vec(&json!({"data":[{"id":"fixture/single:batch","pricing":{"prompt":"0","completion":"0"}}]})).unwrap()).unwrap();
    fs::write(root.join("job.json"),serde_json::to_vec(&json!({"requests":[{"custom_id":"failed-request","messages":[{"role":"user","content":"fixture"}],"max_tokens":1}]})).unwrap()).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_orintel"))
            .args(args)
            .current_dir(&root)
            .stdin(Stdio::null())
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", root.join("bin").display()),
            )
            .env("TZ", "UTC")
            .env("OR_404_BATCH_API_KEY", "fixture-sentinel-not-a-real-key")
            .output()
            .unwrap()
    };
    let submit = run(&["batch", "submit", "404", "fixture/single:batch", "job.json"]);
    assert!(
        submit.status.success(),
        "submit: {}",
        String::from_utf8_lossy(&submit.stderr)
    );
    let fetched = run(&["batch", "fetch", "404", "batch-single"]);
    assert!(
        fetched.status.success(),
        "valid HTTP200 one-record error file rejected: {}",
        String::from_utf8_lossy(&fetched.stderr)
    );
    let job = fs::read_dir(root.join("jobs"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let record: Value =
        serde_json::from_slice(&fs::read(job.join("errors.jsonl")).unwrap()).unwrap();
    assert_eq!(record["custom_id"], "failed-request");
    assert_eq!(record["error"]["code"], "upstream_error");
    let meta: Value = serde_json::from_slice(&fs::read(job.join("meta.json")).unwrap()).unwrap();
    assert_eq!(meta["status"], "completed");
    assert_eq!(meta["reconciled_usd"], 0.0);
    fs::remove_dir_all(root).unwrap();
}

//! Official Batch API success envelopes contain an explicitly null error field.
use serde_json::{json, Value};
use std::{
    fs,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
#[test]
fn success_envelopes_accept_null_error_and_reject_real_error() {
    let root = std::env::temp_dir().join(format!(
        "orintel-envelope-review-{}-{}",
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
fn main(){
 let a:Vec<String>=env::args().collect();let url=a.iter().find(|x|x.starts_with("https://")).unwrap();
 let method=a.windows(2).find(|x|x[0]=="-X").unwrap()[1].as_str();
 let mut input=String::new();io::stdin().read_to_string(&mut input).unwrap();
 let (body,status)=if env::var("FIXTURE_REAL_ERROR").unwrap()=="true" {
  (r#"{"error":{"message":"fixture actual API error"}}"#,200)
 } else if method=="POST" && url.ends_with("/batches") {
  (r#"{"id":"batch-null","object":"batch","status":"validating","error":null}"#,202)
 } else if url.ends_with("/batches/batch-null"){
  (r#"{"id":"batch-null","status":"completed","results":[],"usage":{"cost":0},"error":null}"#,200)
 } else if url.ends_with("/batches"){
  (r#"{"data":[],"error":null}"#,200)
 } else{std::process::exit(97)};
 print!("{body}\n__HTTP__{status}");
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
    fs::write(root.join("harness/catalog.json"),serde_json::to_vec(&json!({"data":[{"id":"fixture/null:batch","pricing":{"prompt":"0","completion":"0"}}]})).unwrap()).unwrap();
    fs::write(root.join("job.json"),serde_json::to_vec(&json!({"requests":[{"custom_id":"one","messages":[{"role":"user","content":"fixture"}],"max_tokens":1}]})).unwrap()).unwrap();
    let run = |args: &[&str], real_error: bool| {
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
            .env("FIXTURE_REAL_ERROR", real_error.to_string())
            .output()
            .unwrap()
    };
    let mut failures = Vec::new();
    for args in [
        &["batch", "submit", "404", "fixture/null:batch", "job.json"][..],
        &["batch", "poll", "404", "batch-null"][..],
        &["batch", "status", "404"][..],
    ] {
        let output = run(args, false);
        if !output.status.success() {
            failures.push(format!(
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "valid null-error envelopes rejected: {}",
        failures.join("; ")
    );
    let fetched = run(&["batch", "fetch", "404", "batch-null"], false);
    assert!(
        fetched.status.success(),
        "fetch: {}",
        String::from_utf8_lossy(&fetched.stderr)
    );
    let negative = run(&["batch", "poll", "404", "batch-null"], true);
    assert!(
        !negative.status.success(),
        "non-null API error must still fail"
    );
    let job = fs::read_dir(root.join("jobs"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let meta: Value = serde_json::from_slice(&fs::read(job.join("meta.json")).unwrap()).unwrap();
    assert_eq!(meta["status"], "completed");
    assert_eq!(meta["reconciled_usd"], 0.0);
    fs::remove_dir_all(root).unwrap();
}

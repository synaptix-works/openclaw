// Test-only scanner double for adapter adversarial qualification.
// Behavior controlled by fixed control file. Never used with real artifacts.
use std::io::{Read, Write};

fn main() {
    let ctl = "/Users/shahab/.local/share/openclaw-security/policy-hardening-20261129/battery-rust/fake-scanner-mode";
    let cap = "/Users/shahab/.local/share/openclaw-security/policy-hardening-20261129/battery-rust/fake-scanner-capture.json";
    let mode = std::fs::read_to_string(ctl).unwrap_or_else(|_| "allow".into());
    let mode = mode.trim();
    let mut data = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut data);
    let _ = std::fs::write(cap, &data);
    let out = match mode {
        "allow" => "{\"protocolVersion\":1,\"decision\":\"allow\"}".to_string(),
        "warn" => "{\"protocolVersion\":1,\"decision\":\"warn\",\"reason\":\"test warning\"}".to_string(),
        "block" => "{\"protocolVersion\":1,\"decision\":\"block\",\"reason\":\"scanner genuine block\",\"findings\":[{\"ruleId\":\"test.rule\",\"severity\":\"critical\",\"message\":\"test finding\"}]}".to_string(),
        "exit1" => {
            let _ = std::io::stderr().write_all(b"boom\n");
            std::process::exit(1);
        }
        "malformed" => "not json at all".to_string(),
        "nodecision" => "{\"protocolVersion\":1}".to_string(),
        "badproto" => "{\"protocolVersion\":2,\"decision\":\"allow\"}".to_string(),
        "oversized" => format!("{{\"protocolVersion\":1,\"decision\":\"allow\",\"pad\":\"{}\"}}", "x".repeat(2000000)),
        "huge-stderr" => {
            let _ = std::io::stderr().write_all(&"y".repeat(5000000).into_bytes());
            "{\"protocolVersion\":1,\"decision\":\"allow\"}".to_string()
        }
        "badfinding" => "{\"protocolVersion\":1,\"decision\":\"block\",\"findings\":[{\"ruleId\":42}]}".to_string(),
        "slow" => {
            std::thread::sleep(std::time::Duration::from_secs(2));
            "{\"protocolVersion\":1,\"decision\":\"allow\"}".to_string()
        }
        "scan-capture" => {
            let text = String::from_utf8_lossy(&data);
            let marker = "\"sourcePath\":\"";
            let scanned = text
                .find(marker)
                .and_then(|i| {
                    let rest = &text[i + marker.len()..];
                    rest.find('"').map(|e| rest[..e].to_string())
                })
                .unwrap_or_default();
            format!("{{\"protocolVersion\":1,\"decision\":\"allow\",\"reason\":\"scanned:{}\"}}", scanned)
        }
        _ => "{\"protocolVersion\":1,\"decision\":\"block\",\"reason\":\"unknown mode\"}".to_string(),
    };
    println!("{}", out);
}

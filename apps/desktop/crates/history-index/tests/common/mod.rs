//! Planted secrets: FAKE values in the real shapes. Each is assembled with
//! `concat!` so no source line holds a whole token (secret scanners on the
//! repo never see one). `needle` = the distinctive part that must not
//! survive anywhere the index writes.

#![allow(dead_code)]

pub struct Planted {
    pub name: &'static str,
    /// As it appears in a file or a command.
    pub text: String,
    /// The part that must never reach the index.
    pub needle: &'static str,
}

fn p(name: &'static str, text: impl Into<String>, needle: &'static str) -> Planted {
    let text = text.into();
    assert!(text.contains(needle), "{name}: needle not in text");
    Planted { name, text, needle }
}

pub fn planted() -> Vec<Planted> {
    vec![
        p("anthropic", concat!("sk-", "ant-api03-", "Zq8Rk2Vx7Lp4Nw9Tb3Hc6Jd1Fm5Gs0Ye-AbCdEfGhIjKl"), "Zq8Rk2Vx7Lp4Nw9Tb3Hc6"),
        p("slack bot", concat!("xox", "b-", "123456789012-1234567890123-", "Q7wErTyUiOpAsDfGhJkLzXcV"), "Q7wErTyUiOpAsDfGhJk"),
        p("slack user", concat!("xox", "p-", "210987654321-3210987654321-", "Mn8BvC7xZ6lK5jH4gF3dS2aP"), "Mn8BvC7xZ6lK5jH4gF3d"),
        p("github ghp", concat!("gh", "p_", "R4nd0mFak3T0k3nV4lu3XyZ1234567890ab"), "R4nd0mFak3T0k3nV4lu3"),
        p("github gho", concat!("gh", "o_", "Oa7uThFak3T0k3nW8kq2LmN0987654321cd"), "Oa7uThFak3T0k3nW8kq2"),
        p("github ghs", concat!("gh", "s_", "S3rv3rFak3T0k3nP5rt9QwE1122334455ef"), "S3rv3rFak3T0k3nP5rt9"),
        p(
            "github pat",
            concat!("github", "_pat_", "11ABCDEFG0", "Fq9Wz3Lk7Rt2Xv8Np4Hs6Jm_ZaQwErTyUiOpAsDfGhJkLzXcVbNm1234567890"),
            "Fq9Wz3Lk7Rt2Xv8Np4Hs6Jm",
        ),
        p("aws key id", concat!("AKIA", "Q7W4E2R9T6Y3U8I1"), "Q7W4E2R9T6Y3U8I1"),
        p("aws secret kv", concat!("aws_secret_access_key = ", "Wk3Rt9Yp2Lm7Qx5Vb8Nc4Hj6Gd1Fs0Za/eU+iO8t"), "Wk3Rt9Yp2Lm7Qx5Vb8Nc4"),
        p("aws secret bare", concat!("Xq9vT2mK8pL4nR7sW1yB6cF3", "hJ5dG0aZ/eU+iO8t"), "Xq9vT2mK8pL4nR7sW1yB6"),
        p(
            "jwt",
            concat!(
                "eyJ", "hbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9", ".",
                "eyJzdWIiOiJmYWtlLXVzZXItNDI0MiIsImlhdCI6MTcwMDAwMDAwMH0", ".",
                "Qm9ndXNTaWduYXR1cmVGb3JUZXN0c09ubHkxMjM"
            ),
            "Qm9ndXNTaWduYXR1cmVGb3JU",
        ),
        p(
            "pem whole",
            concat!(
                "-----BEGIN RSA PRIVATE", " KEY-----\n",
                "MIIEpAIBAAKCAQEAfakeFAKEfake0123456789abcdefGHIJKLMNOP\n",
                "QRSTUVWXYZfakebodyline2abcdefghij\n",
                "-----END RSA PRIVATE", " KEY-----"
            ),
            "MIIEpAIBAAKCAQEAfakeFAKE",
        ),
        p(
            "pem cut",
            concat!("-----BEGIN OPENSSH PRIVATE", " KEY-----\n", "b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAAB\nAAAAMwAAAAtzc2gtZWQyNTUx"),
            "b3BlbnNzaC1rZXktdjEAAAAA",
        ),
        p("env database url", "DATABASE_URL=postgres://app:Pg5ecretPassw0rd@db.internal:5432/app", "Pg5ecretPassw0rd"),
        p("env short url password", "REDIS_URL=redis://u:pw9@h:6379", "u:pw9@"),
        p("env stripe unquoted", concat!("STRIPE_SECRET_KEY=", "sk_", "live_", "51HfakeStripeKey0123456789abcdEFGH"), "51HfakeStripeKey0123"),
        p("env stripe quoted", concat!("STRIPE_SECRET_KEY=\"", "rk_", "test_", "77QuotedStripeKey987654321zyxWVU", "\""), "77QuotedStripeKey9876"),
        p("env token unquoted", "FOO_TOKEN=plainTokenValue_8812", "plainTokenValue_8812"),
        p("env token quoted", "FOO_TOKEN=\"quotedTokenValue_9913\"", "quotedTokenValue_9913"),
        p("env token single quoted", "BAR_TOKEN='singleQuotedValue_7714'", "singleQuotedValue_7714"),
        p("yaml password", "password: hunter2hunter2xyz", "hunter2hunter2xyz"),
        p("exp key", concat!("exp", "u_", "Ex9PuFak3K3yV4lu3s0123"), "Ex9PuFak3K3yV4lu3s"),
        p("email", "jane.doe@example-corp.com", "jane.doe@example-corp"),
        // The real-store scan's gaps (#EXP-2340), all from tool output.
        p(
            "s3 secret key listing",
            concat!("Secret key:   ", "9c1e7a4f02b8d6e3", "5a7c9e1b3d5f7a9c", "0e2d4b6f8a1c3e5d", "7b9f1a3c5e7d9b2f"),
            "9c1e7a4f02b8d6e35a7c9e1b3d5f7a9c",
        ),
        p("s3 access key listing", concat!("Access key: ", "GK7d2e9a4c", "1b8f3e6a0d5c9b72"), "GK7d2e9a4c1b8f3e6a0d"),
        p(
            "0x hex to a _KEY name",
            concat!("DEPLOYER_PRIVATE_KEY = '0x", "4f8a2c6e1b9d3f7a", "5c0e8b2d6f4a1c9e", "3b7d5f9a2e6c0b8d", "1f4a7c2e9b5d3f6a'"),
            "4f8a2c6e1b9d3f7a5c0e8b2d6f4a1c9e",
        ),
        p("token flag", concat!("gh auth login --token ", "Fl4gT0kenV4lue", "8842"), "Fl4gT0kenV4lue8842"),
        p("api-key flag", concat!("tool --api-key ", "ak_Fl4gApiK3y", "_5519"), "ak_Fl4gApiK3y_5519"),
        p("password flag =", concat!("mysqldump --password=", "Fl4gPassw0rd", "77"), "Fl4gPassw0rd77"),
        p("query key", concat!("https://maps.example.com/api/js?key=", "Qk7MapsF4keKey", "0193&callback=init"), "Qk7MapsF4keKey0193"),
        p("fragment key", concat!("https://app.example.com/join#key=", "Fr4gm3ntF4ke", "Key2024xyz"), "Fr4gm3ntF4keKey2024"),
        p("curl --user", concat!("curl --user admin:", "Cu7lUserPass", "word https://h/x"), "Cu7lUserPassword"),
        p("curl -u", concat!("curl -sS -u deploy:", "Cu7lDashUP", "ass9 https://h/y"), "Cu7lDashUPass9"),
        p("||= default", concat!("process.env.BETTER_AUTH_SECRET ||= '", "d3vDefault", "SecretValue'"), "d3vDefaultSecretValue"),
        p("??= default", concat!("API_TOKEN ??= \"", "n0llishDefault", "Token1\""), "n0llishDefaultToken1"),
        // The real-store rescan's unsure hits (#EXP-2340 follow-up).
        p("stripe 19 chars", concat!("rk_", "live_", "Sh0rtStr1pe"), "Sh0rtStr1pe"),
        p("stripe 8 chars", concat!("sk_", "test_", "Ab3dE5gH"), "Ab3dE5gH"),
        p("cf access id header", concat!("CF-Access-Client-Id: ", "3f2a9c1e7b5d4a6f", "8e0c2b4d6f8a1c3e.access"), "3f2a9c1e7b5d4a6f8e0c"),
        p(
            "cf access secret header",
            concat!("cf-access-client-secret: ", "9d8c7b6a5f4e3d2c1b0a9f8e7d6c5b4a", "3f2e1d0c9b8a7f6e5d4c3b2a1f0e9d8c"),
            "9d8c7b6a5f4e3d2c1b0a9f8e7d6c5b4a",
        ),
        p(
            "cf access curl -H",
            concat!("curl -H \"CF-Access-Client-Id: ", "7a1c3e5f7b9d1f3a", "5c7e9a1b3d5f7c9e.access\" https://h/api"),
            "7a1c3e5f7b9d1f3a5c7e",
        ),
        p("cf access notes line", concat!("NOTES.md:12:CF_ACCESS_CLIENT_ID=", "1b3d5f7a9c1e3a5c", "7e9b1d3f5a7c9e1b.access"), "1b3d5f7a9c1e3a5c7e9b"),
        p("|| default", concat!("const s = process.env.SIGNING_SECRET || `", "f4llbackSigning", "Key`"), "f4llbackSigningKey"),
    ]
}

/// A CLAUDE.md / MEMORY.md shaped document holding every planted secret: in
/// prose, inline code, a table and a code fence.
pub fn markdown_doc(secrets: &[Planted]) -> String {
    let mut doc = String::from("# Project notes\n\nRead this before you start. Ask the owner (see below).\n\n");
    doc.push_str("| What | Value |\n|---|---|\n");
    for s in secrets.iter().filter(|s| !s.text.contains('\n')) {
        doc.push_str(&format!("| {} | {} |\n", s.name, s.text));
    }
    doc.push_str("\n## Inline\n\n");
    for s in secrets.iter().filter(|s| !s.text.contains('\n')) {
        doc.push_str(&format!("- the {} is `{}` for now\n", s.name, s.text));
    }
    doc.push_str("\n## .env\n\n```bash\n");
    for s in secrets {
        doc.push_str(&s.text);
        doc.push('\n');
    }
    doc.push_str("```\n");
    doc
}

pub fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "exp-history-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// One transcript per agent with every secret in every place a row is made
/// from: user prose, assistant text, tool inputs (also JSON-escaped inside
/// a codex `arguments` string), tool results. Returns (claude, codex,
/// journal) file contents.
pub fn transcripts(secrets: &[Planted]) -> (String, String, String) {
    use serde_json::json;
    let doc = markdown_doc(secrets);
    let line = |v: serde_json::Value| serde_json::to_string(&v).unwrap() + "\n";
    let mut claude = String::new();
    let mut codex = line(json!({"timestamp": "2026-11-05T12:00:00Z", "type": "session_meta", "payload": {"id": "cx-secrets", "cwd": "/w"}}));
    let mut journal = String::new();
    for (i, s) in secrets.iter().enumerate() {
        let ts = format!("2026-11-05T12:{:02}:00Z", i % 60);
        claude += &line(json!({"type": "user", "sessionId": "c-secrets", "timestamp": ts, "message": {"role": "user", "content": format!("use {} please", s.text)}}));
        claude += &line(json!({"type": "assistant", "timestamp": ts, "message": {"role": "assistant", "content": [
            {"type": "text", "text": format!("Setting it: {}", s.text)},
            {"type": "tool_use", "id": format!("w{i}"), "name": "Bash", "input": {"command": format!("printf '%s\\n' \"{}\" >> .env", s.text), "env": {"SECRET": s.text}}}
        ]}}));
        claude += &line(json!({"type": "user", "timestamp": ts, "toolUseResult": {"stdout": s.text}, "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": format!("w{i}"), "content": format!("ok\n{}\n", s.text)}
        ]}}));
        // The arguments are a JSON STRING holding JSON: the secret arrives
        // escaped twice.
        let args = serde_json::to_string(&json!({"command": ["sh", "-c", format!("echo {}", s.text)]})).unwrap();
        codex += &line(json!({"timestamp": ts, "type": "response_item", "payload": {"type": "function_call", "name": "shell", "call_id": format!("c{i}"), "arguments": args}}));
        codex += &line(json!({"timestamp": ts, "type": "response_item", "payload": {"type": "function_call_output", "call_id": format!("c{i}"), "output": format!("{{\"output\":\"{}\"}}", s.text.replace('\n', "\\n").replace('"', "\\\""))}}));
        journal += &line(json!({"kind": "tool", "id": format!("t{i}"), "name": "Bash", "detail": format!("echo {}", s.text), "at": 1_793_000_000_000i64 + i as i64}));
        journal += &line(json!({"kind": "tool_update", "id": format!("t{i}"), "output": s.text, "at": 1_793_000_000_001i64 + i as i64}));
    }
    // The CLAUDE.md / MEMORY.md shaped doc: written by a tool, read back, and
    // pasted by the person.
    claude += &line(json!({"type": "assistant", "timestamp": "2026-11-05T13:00:00Z", "message": {"role": "assistant", "content": [
        {"type": "tool_use", "id": "md-write", "name": "Write", "input": {"file_path": "/w/CLAUDE.md", "content": doc}}
    ]}}));
    claude += &line(json!({"type": "user", "timestamp": "2026-11-05T13:00:01Z", "message": {"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "md-read", "content": doc}
    ]}}));
    claude += &line(json!({"type": "user", "timestamp": "2026-11-05T13:00:02Z", "message": {"role": "user", "content": doc}}));
    codex += &line(json!({"timestamp": "2026-11-05T13:00:03Z", "type": "response_item", "payload": {"type": "custom_tool_call_output", "call_id": "md", "output": doc}}));
    journal += &line(json!({"kind": "narration", "text": doc, "at": 1_793_000_100_000i64}));
    (claude, codex, journal)
}

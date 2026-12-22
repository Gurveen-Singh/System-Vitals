//! Optional AI assistant (docs/assistant-plan.md). It explains findings; it never acts.
//!
//! Everything it sees is one prepared summary ("brief"), built here and shown to the owner
//! in full before it is copied or sent. Paths, user and machine names never go into it.
//! Requests go only to the provider the owner chose, only when the owner sends something.
use crate::model::{HealthReport, Severity};
use serde::{Deserialize, Serialize};

/// Where a question goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    Anthropic,
    OpenAi,
    /// Ollama on this PC.
    Local,
}

impl Provider {
    fn name(self) -> &'static str {
        match self {
            Provider::Anthropic => "Anthropic",
            Provider::OpenAi => "OpenAI",
            Provider::Local => "local model",
        }
    }

    /// Credential Manager entry for this provider's key; the local model needs none.
    fn key_target(self) -> Option<&'static str> {
        match self {
            Provider::Anthropic => Some("SystemVitals/assistant/anthropic"),
            Provider::OpenAi => Some("SystemVitals/assistant/openai"),
            Provider::Local => None,
        }
    }
}

/// The hardware lines of the brief.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hardware {
    pub cpu: Option<String>,
    pub memory_bytes: u64,
    pub windows: Option<String>,
    /// e.g. "C: SSD (NVMe)".
    pub drives: Vec<String>,
    pub power: Option<String>,
}

/// One turn of a conversation, as the page keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    /// "user" or "assistant".
    pub role: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    pub text: String,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// The model declined to answer (Anthropic's `refusal` stop reason).
    pub declined: bool,
    /// The answer was cut off at the length limit.
    pub truncated: bool,
}

/// The prepared summary, with an ID the page sends back to ask about exactly this text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Brief {
    pub id: String,
    pub text: String,
}

/// Instructions for the model. Kept short and stable.
pub const SYSTEM_PROMPT: &str = "You explain the results of System Vitals, a Windows performance diagnostics app, to the owner of the computer. \
The summary below comes from the app's deterministic rules, which measured this computer; treat it as the facts. \
Explain in plain language what is slowing the computer and why, using the evidence given. Say when the evidence is not enough to be sure. \
You cannot run anything or change the computer. When the summary lists a fix, describe it and say the owner can review and approve it in System Vitals; never say you have done anything. \
Do not invent measurements that are not in the summary. Be concise.";

/// Removes what must never leave the PC: paths, and the user's and machine's names.
pub fn redact(text: &str, user: Option<&str>, machine: Option<&str>) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let drive_path = chars[i].is_ascii_alphabetic()
            && chars.get(i + 1) == Some(&':')
            && matches!(chars.get(i + 2), Some('\\') | Some('/'))
            && (i == 0 || !chars[i - 1].is_alphanumeric());
        let unc = chars[i] == '\\' && chars.get(i + 1) == Some(&'\\');
        if drive_path || unc {
            // A path runs to the next quote, or whitespace not followed by more path.
            while i < chars.len() && !matches!(chars[i], '"' | '\'' | '\n' | ',' | ';' | ')') {
                if chars[i] == ' ' && !looks_like_path_continues(&chars[i + 1..]) {
                    break;
                }
                i += 1;
            }
            out.push_str("[path removed]");
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }

    // The machine name first: it often contains the user name ("ASHA-LAPTOP").
    for (name, label) in [(machine, "[computer]"), (user, "[user]")] {
        if let Some(n) = name.filter(|n| n.len() >= 3) {
            out = replace_ignore_case(&out, n, label);
        }
    }
    out
}

/// After a space inside a path, more path follows if a separator comes before the next space.
fn looks_like_path_continues(rest: &[char]) -> bool {
    rest.iter()
        .take_while(|c| !matches!(c, ' ' | '"' | '\'' | '\n' | ',' | ';' | ')'))
        .any(|c| *c == '\\' || *c == '/')
}

fn replace_ignore_case(text: &str, needle: &str, with: &str) -> String {
    let lower = text.to_lowercase();
    let needle_lower = needle.to_lowercase();
    if lower.len() != text.len() {
        // Lower-casing changed byte lengths (rare scripts): fall back to an exact match.
        return text.replace(needle, with);
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (at, _) in lower.match_indices(&needle_lower) {
        out.push_str(&text[last..at]);
        out.push_str(with);
        last = at + needle.len();
    }
    out.push_str(&text[last..]);
    out
}

fn severity(s: Severity) -> &'static str {
    match s {
        Severity::Critical => "critical",
        Severity::High => "high",
        Severity::Moderate => "moderate",
        Severity::Low => "low",
        Severity::Informational => "information",
    }
}

/// Builds the summary the assistant sees. Pure: the caller supplies names to redact.
pub fn brief_text(
    report: &HealthReport,
    hw: &Hardware,
    include_programs: bool,
    user: Option<&str>,
    machine: Option<&str>,
) -> String {
    let mut s = String::from("# System Vitals summary\n\n## This computer\n");
    if let Some(cpu) = &hw.cpu {
        s.push_str(&format!("- Processor: {cpu}\n"));
    }
    if hw.memory_bytes > 0 {
        s.push_str(&format!(
            "- Memory: {:.1} GB\n",
            hw.memory_bytes as f64 / 1_073_741_824.0
        ));
    }
    if let Some(w) = &hw.windows {
        s.push_str(&format!("- Windows: {w}\n"));
    }
    for d in &hw.drives {
        s.push_str(&format!("- Drive {d}\n"));
    }
    if let Some(p) = &hw.power {
        s.push_str(&format!("- Power: {p}\n"));
    }
    s.push_str("\n## Health score\n");
    match report.overall {
        Some(o) => s.push_str(&format!("- Overall: {o:.0} / 100\n")),
        None => s.push_str("- Overall: not enough data yet\n"),
    }
    for c in &report.categories {
        if let Some(v) = c.score {
            s.push_str(&format!("- {:?}: {v:.0}\n", c.category));
        }
    }
    if report.checks_pending {
        s.push_str("- Some checks were still running; their findings may be missing.\n");
    }
    s.push_str(&format!(
        "- Based on {} samples over {} minutes.\n",
        report.samples_analyzed,
        report.window_secs / 60
    ));
    s.push_str("\n## Findings\n");
    if report.findings.is_empty() {
        s.push_str("No problems were found in the observed window.\n");
    }
    for f in &report.findings {
        let mut block = format!(
            "\n### {} ({} severity, confidence {:.0}%)\n{}\n",
            f.title,
            severity(f.severity),
            f.confidence * 100.0,
            f.description
        );
        if !f.evidence.is_empty() {
            block.push_str("Evidence:\n");
            for e in &f.evidence {
                block.push_str(&format!("- {e}\n"));
            }
        }
        block.push_str(&format!("Likely cause: {}\n", f.hypothesis));
        if !f.alternatives.is_empty() {
            block.push_str(&format!(
                "Other possible causes: {}\n",
                f.alternatives.join("; ")
            ));
        }
        for fix in &f.fixes {
            block.push_str(&format!(
                "Suggested fix: {} (risk: {}{}{})\n",
                fix.summary,
                fix.risk,
                if fix.requires_admin {
                    "; needs administrator rights"
                } else {
                    ""
                },
                if fix.reversible {
                    "; can be undone"
                } else {
                    ""
                }
            ));
        }
        if include_programs {
            if !f.affected_processes.is_empty() {
                block.push_str(&format!(
                    "Programs involved: {}\n",
                    f.affected_processes.join(", ")
                ));
            }
        } else {
            for p in &f.affected_processes {
                block = replace_ignore_case(&block, p, "[a program]");
            }
        }
        s.push_str(&block);
    }
    redact(&s, user, machine)
}

// --- Provider requests (pure, so the shapes are tested) ------------------------------------

pub const ANTHROPIC_VERSION: &str = "2026-10-21";
/// Non-streaming requests: generous, but under the client's timeout.
const MAX_TOKENS: u32 = 16_000;
/// Anthropic models that accept the server-side refusal fallback.
const FALLBACK_MODELS: [&str; 5] = [
    "claude-fable-5-2",
    "claude-fable-5-1",
    "claude-opus-5-5",
    "claude-opus-5",
    "claude-sonnet-5-5",
];

pub fn anthropic_uses_fallback(model: &str) -> bool {
    FALLBACK_MODELS.contains(&model)
}

fn turns_json(history: &[Turn], question: &str) -> Vec<serde_json::Value> {
    history
        .iter()
        .filter(|t| matches!(t.role.as_str(), "user" | "assistant"))
        .map(|t| serde_json::json!({"role": t.role, "content": t.text}))
        .chain(std::iter::once(
            serde_json::json!({"role": "user", "content": question}),
        ))
        .collect()
}

pub fn anthropic_body(
    model: &str,
    brief: &str,
    history: &[Turn],
    question: &str,
) -> serde_json::Value {
    let mut body = serde_json::json!({
        "model": model,
        "max_tokens": MAX_TOKENS,
        "system": format!("{SYSTEM_PROMPT}\n\n{brief}"),
        "messages": turns_json(history, question),
    });
    if anthropic_uses_fallback(model) {
        body["fallbacks"] = serde_json::json!("default");
    }
    body
}

pub fn openai_body(
    model: &str,
    brief: &str,
    history: &[Turn],
    question: &str,
) -> serde_json::Value {
    let mut messages = vec![
        serde_json::json!({"role": "system", "content": format!("{SYSTEM_PROMPT}\n\n{brief}")}),
    ];
    messages.extend(turns_json(history, question));
    serde_json::json!({"model": model, "messages": messages})
}

pub fn ollama_body(
    model: &str,
    brief: &str,
    history: &[Turn],
    question: &str,
) -> serde_json::Value {
    let mut messages = vec![
        serde_json::json!({"role": "system", "content": format!("{SYSTEM_PROMPT}\n\n{brief}")}),
    ];
    messages.extend(turns_json(history, question));
    serde_json::json!({"model": model, "messages": messages, "stream": false})
}

fn u(v: &serde_json::Value) -> Option<u64> {
    v.as_u64()
}

pub fn parse_anthropic(v: &serde_json::Value) -> Result<Reply, String> {
    let stop = v["stop_reason"].as_str().unwrap_or("");
    let text = v["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b["type"] == "text")
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join("")
        })
        .ok_or("the reply had no content")?;
    Ok(Reply {
        text,
        input_tokens: u(&v["usage"]["input_tokens"]),
        output_tokens: u(&v["usage"]["output_tokens"]),
        declined: stop == "refusal",
        truncated: stop == "max_tokens",
    })
}

pub fn parse_openai(v: &serde_json::Value) -> Result<Reply, String> {
    let choice = &v["choices"][0];
    let text = choice["message"]["content"]
        .as_str()
        .ok_or("the reply had no content")?
        .to_string();
    let finish = choice["finish_reason"].as_str().unwrap_or("");
    Ok(Reply {
        text,
        input_tokens: u(&v["usage"]["prompt_tokens"]),
        output_tokens: u(&v["usage"]["completion_tokens"]),
        declined: finish == "content_filter",
        truncated: finish == "length",
    })
}

pub fn parse_ollama(v: &serde_json::Value) -> Result<Reply, String> {
    Ok(Reply {
        text: v["message"]["content"]
            .as_str()
            .ok_or("the reply had no content")?
            .to_string(),
        input_tokens: u(&v["prompt_eval_count"]),
        output_tokens: u(&v["eval_count"]),
        declined: false,
        truncated: false,
    })
}

/// Model lists. OpenAI's includes models that cannot chat; those are left out.
pub fn parse_models(provider: Provider, v: &serde_json::Value) -> Vec<ModelInfo> {
    let mut out: Vec<ModelInfo> = match provider {
        Provider::Anthropic => v["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let id = m["id"].as_str()?.to_string();
                let name = m["display_name"].as_str().unwrap_or(&id).to_string();
                Some(ModelInfo { id, name })
            })
            .collect(),
        Provider::OpenAi => {
            const NOT_CHAT: [&str; 11] = [
                "embedding",
                "whisper",
                "tts",
                "dall-e",
                "moderation",
                "audio",
                "realtime",
                "image",
                "transcribe",
                "search",
                "davinci",
            ];
            v["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m["id"].as_str())
                .filter(|id| !NOT_CHAT.iter().any(|n| id.contains(n)))
                .map(|id| ModelInfo {
                    id: id.into(),
                    name: id.into(),
                })
                .collect()
        }
        Provider::Local => v["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| m["name"].as_str())
            .map(|n| ModelInfo {
                id: n.into(),
                name: n.into(),
            })
            .collect(),
    };
    if provider != Provider::Anthropic {
        out.sort_by(|a, b| a.id.cmp(&b.id));
    }
    out
}

/// The provider's error message, if its JSON has one; never the whole body.
pub fn error_message(status: u16, body: &str) -> String {
    let parsed: Option<serde_json::Value> = serde_json::from_str(body).ok();
    let msg = parsed
        .as_ref()
        .and_then(|v| {
            v["error"]["message"]
                .as_str()
                .or_else(|| v["error"].as_str())
        })
        .map(|m| m.chars().take(300).collect::<String>());
    match (status, msg) {
        (401, _) => "the API key was not accepted".into(),
        (429, _) => "the provider's rate or spending limit was reached; try again later".into(),
        (_, Some(m)) => format!("the provider answered {status}: {m}"),
        _ => format!("the provider answered {status}"),
    }
}

// --- HTTP and keys ---------------------------------------------------------------------------

const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1";
const OPENAI_URL: &str = "https://api.openai.com/v1";
const OLLAMA_URL: &str = "http://127.0.0.1:11434/api";

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        // A long answer from a large model can take minutes.
        .timeout_global(Some(std::time::Duration::from_secs(300)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn read(
    resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    provider: Provider,
) -> Result<serde_json::Value, String> {
    let mut resp = resp.map_err(|e| match provider {
        Provider::Local => format!("the local model did not answer (is Ollama running?): {e}"),
        _ => format!("could not reach {}: {e}", provider.name()),
    })?;
    let status = resp.status().as_u16();
    let body = resp
        .body_mut()
        .with_config()
        .limit(10 << 20)
        .read_to_string()
        .map_err(|e| format!("the answer could not be read: {e}"))?;
    if !(200..300).contains(&status) {
        return Err(error_message(status, &body));
    }
    serde_json::from_str(&body).map_err(|_| "the answer was not valid JSON".to_string())
}

fn key_for(provider: Provider) -> Result<Option<String>, String> {
    match provider.key_target() {
        None => Ok(None),
        Some(t) => keys::read(t)
            .map(Some)
            .ok_or_else(|| format!("no {} API key is saved", provider.name())),
    }
}

/// Lists the provider's models.
pub fn models(provider: Provider) -> Result<Vec<ModelInfo>, String> {
    let key = key_for(provider)?;
    let a = agent();
    let resp = match provider {
        Provider::Anthropic => a
            .get(&format!("{ANTHROPIC_URL}/models?limit=100"))
            .header("x-api-key", key.as_deref().unwrap_or(""))
            .header("anthropic-version", ANTHROPIC_VERSION)
            .call(),
        Provider::OpenAi => a
            .get(&format!("{OPENAI_URL}/models"))
            .header(
                "Authorization",
                &format!("Bearer {}", key.as_deref().unwrap_or("")),
            )
            .call(),
        Provider::Local => a.get(&format!("{OLLAMA_URL}/tags")).call(),
    };
    Ok(parse_models(provider, &read(resp, provider)?))
}

/// Sends a question about the brief to the chosen model.
pub fn ask(
    provider: Provider,
    model: &str,
    brief: &str,
    history: &[Turn],
    question: &str,
) -> Result<Reply, String> {
    let key = key_for(provider)?;
    let a = agent();
    let started = std::time::Instant::now();
    let (resp, size) = match provider {
        Provider::Anthropic => {
            let body = anthropic_body(model, brief, history, question).to_string();
            let mut req = a
                .post(&format!("{ANTHROPIC_URL}/messages"))
                .header("x-api-key", key.as_deref().unwrap_or(""))
                .header("anthropic-version", ANTHROPIC_VERSION)
                .header("content-type", "application/json");
            if anthropic_uses_fallback(model) {
                req = req.header("anthropic-beta", "server-side-fallback-2026-07-01");
            }
            let n = body.len();
            (req.send(body), n)
        }
        Provider::OpenAi => {
            let body = openai_body(model, brief, history, question).to_string();
            let n = body.len();
            (
                a.post(&format!("{OPENAI_URL}/chat/completions"))
                    .header(
                        "Authorization",
                        &format!("Bearer {}", key.as_deref().unwrap_or("")),
                    )
                    .header("content-type", "application/json")
                    .send(body),
                n,
            )
        }
        Provider::Local => {
            let body = ollama_body(model, brief, history, question).to_string();
            let n = body.len();
            (
                a.post(&format!("{OLLAMA_URL}/chat"))
                    .header("content-type", "application/json")
                    .send(body),
                n,
            )
        }
    };
    let v = read(resp, provider);
    log::info!(
        "assistant request to {}: {} bytes, {} ms, ok {}",
        provider.name(),
        size,
        started.elapsed().as_millis(),
        v.is_ok()
    );
    let v = v?;
    match provider {
        Provider::Anthropic => parse_anthropic(&v),
        Provider::OpenAi => parse_openai(&v),
        Provider::Local => parse_ollama(&v),
    }
}

pub fn save_key(provider: Provider, key: &str) -> Result<(), String> {
    let target = provider
        .key_target()
        .ok_or("the local model needs no key")?;
    let key = key.trim();
    if key.len() < 10 || key.len() > 500 || key.chars().any(char::is_whitespace) {
        return Err("that does not look like an API key".into());
    }
    keys::write(target, key)
}

pub fn forget_key(provider: Provider) -> Result<(), String> {
    match provider.key_target() {
        Some(t) => keys::delete(t),
        None => Ok(()),
    }
}

pub fn has_key(provider: Provider) -> bool {
    provider
        .key_target()
        .is_some_and(|t| keys::read(t).is_some())
}

/// API keys in Windows Credential Manager, encrypted for the signed-in user.
pub mod keys {
    #[cfg(windows)]
    use windows::Win32::Security::Credentials::*;
    #[cfg(windows)]
    use windows::core::{PCWSTR, PWSTR};

    #[cfg(windows)]
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    #[cfg(windows)]
    pub fn write(target: &str, secret: &str) -> Result<(), String> {
        let mut t = wide(target);
        let mut blob = secret.as_bytes().to_vec();
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(t.as_mut_ptr()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // SAFETY: the buffers outlive the call.
        unsafe { CredWriteW(&cred, 0) }
            .map_err(|e| format!("the key could not be saved: {}", e.message()))
    }

    #[cfg(windows)]
    pub fn read(target: &str) -> Option<String> {
        let t = wide(target);
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: on success Windows allocates `cred`, freed with CredFree below.
        unsafe {
            CredReadW(PCWSTR(t.as_ptr()), CRED_TYPE_GENERIC, None, &mut cred).ok()?;
            let c = &*cred;
            let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
            let s = String::from_utf8(bytes.to_vec()).ok();
            CredFree(cred.cast());
            s
        }
    }

    #[cfg(windows)]
    pub fn delete(target: &str) -> Result<(), String> {
        let t = wide(target);
        // SAFETY: the buffer outlives the call. A missing entry counts as deleted.
        match unsafe { CredDeleteW(PCWSTR(t.as_ptr()), CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(()),
            Err(e) if e.code() == windows::Win32::Foundation::ERROR_NOT_FOUND.to_hresult() => {
                Ok(())
            }
            Err(e) => Err(format!("the key could not be removed: {}", e.message())),
        }
    }

    #[cfg(not(windows))]
    pub fn write(_: &str, _: &str) -> Result<(), String> {
        Err("only on Windows".into())
    }
    #[cfg(not(windows))]
    pub fn read(_: &str) -> Option<String> {
        None
    }
    #[cfg(not(windows))]
    pub fn delete(_: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Category, CategoryScore, Finding, Fix, FixClass};

    fn report() -> HealthReport {
        HealthReport {
            overall: Some(71.4),
            categories: vec![CategoryScore {
                category: Category::Memory,
                score: Some(60.0),
                weight: 0.22,
            }],
            findings: vec![Finding {
                id: "MEM-PRESSURE-001".into(),
                category: Category::Memory,
                title: "Memory is running low".into(),
                description: "Available memory stayed low.".into(),
                evidence: vec![
                    "chrome.exe: 2.1 GB".into(),
                    r"Log at C:\Users\Asha\AppData\Local\Temp\x.log was large".into(),
                    "Seen on ASHA-LAPTOP by asha".into(),
                ],
                hypothesis: "Open programs need more memory than available.".into(),
                alternatives: vec!["A leak".into()],
                confidence: 0.9,
                severity: Severity::High,
                affected_processes: vec!["chrome.exe".into()],
                fixes: vec![Fix {
                    class: FixClass::Moderate,
                    summary: "Close chrome.exe tabs you do not need".into(),
                    risk: "Unsaved work".into(),
                    requires_admin: false,
                    requires_restart: false,
                    reversible: true,
                    automated: false,
                }],
                estimated_impact: String::new(),
                verification: String::new(),
            }],
            samples_analyzed: 60,
            window_secs: 300,
            baseline_samples: 0,
            checks_pending: false,
        }
    }

    fn hw() -> Hardware {
        Hardware {
            cpu: Some("Intel i7-8550U".into()),
            memory_bytes: 8 << 30,
            windows: Some("Windows 11".into()),
            drives: vec!["C: SSD (NVMe)".into()],
            power: Some("plugged in".into()),
        }
    }

    #[test]
    fn the_brief_never_contains_paths_or_names() {
        let b = brief_text(&report(), &hw(), true, Some("Asha"), Some("ASHA-LAPTOP"));
        assert!(!b.contains(r"C:\Users"), "{b}");
        assert!(!b.to_lowercase().contains("asha"), "{b}");
        assert!(b.contains("[path removed]"));
        assert!(b.contains("Seen on [computer] by [user]"));
        assert!(b.contains("Memory is running low (high severity, confidence 90%)"));
        assert!(b.contains("Programs involved: chrome.exe"));
        assert!(b.contains("Overall: 71 / 100"));
    }

    #[test]
    fn program_names_can_be_left_out() {
        let b = brief_text(&report(), &hw(), false, None, None);
        assert!(!b.contains("chrome"), "{b}");
        assert!(b.contains("[a program]: 2.1 GB"));
        assert!(!b.contains("Programs involved"));
    }

    #[test]
    fn redaction_handles_paths_with_spaces_and_unc() {
        let r = redact(
            r#"Found "C:\Program Files\Vendor App\tray.exe" and \\server\share\x, then D:/data/y.txt done"#,
            None,
            None,
        );
        assert_eq!(
            r,
            r#"Found "[path removed]" and [path removed], then [path removed] done"#
        );
        assert_eq!(
            redact("ratio 3:1 and C: drive", None, None),
            "ratio 3:1 and C: drive"
        );
        assert_eq!(
            redact(
                r"Program Files\Vendor App\x.exe at C:\Program Files\Vendor App\x.exe",
                None,
                None
            ),
            r"Program Files\Vendor App\x.exe at [path removed]"
        );
    }

    #[test]
    fn request_bodies_have_each_providers_shape() {
        let history = vec![
            Turn {
                role: "user".into(),
                text: "why slow?".into(),
            },
            Turn {
                role: "assistant".into(),
                text: "memory".into(),
            },
            Turn {
                role: "system".into(),
                text: "ignored".into(),
            },
        ];
        let a = anthropic_body("claude-opus-5-5", "BRIEF", &history, "what now?");
        assert_eq!(a["max_tokens"], 16_000);
        assert!(a["system"].as_str().unwrap().ends_with("BRIEF"));
        assert_eq!(a["messages"].as_array().unwrap().len(), 3);
        assert_eq!(a["messages"][2]["content"], "what now?");
        assert_eq!(a["fallbacks"], "default");
        assert!(
            anthropic_body("claude-haiku-5-5", "B", &[], "q")
                .get("fallbacks")
                .is_none()
        );
        let o = openai_body("gpt-x", "BRIEF", &history, "what now?");
        assert_eq!(o["messages"][0]["role"], "system");
        assert_eq!(o["messages"].as_array().unwrap().len(), 4);
        assert_eq!(ollama_body("llama", "B", &[], "q")["stream"], false);
    }

    #[test]
    fn replies_are_parsed_and_refusals_noticed() {
        let a = serde_json::json!({
            "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "Close tabs."}],
            "stop_reason": "end_turn", "usage": {"input_tokens": 1200, "output_tokens": 80}
        });
        let r = parse_anthropic(&a).unwrap();
        assert_eq!(
            (r.text.as_str(), r.input_tokens, r.declined),
            ("Close tabs.", Some(1200), false)
        );
        let refused = serde_json::json!({"content": [], "stop_reason": "refusal"});
        assert!(parse_anthropic(&refused).unwrap().declined);
        let o = serde_json::json!({"choices": [{"message": {"content": "Hi"}, "finish_reason": "length"}], "usage": {"prompt_tokens": 5, "completion_tokens": 1}});
        assert!(parse_openai(&o).unwrap().truncated);
        let l = serde_json::json!({"message": {"content": "Local"}, "eval_count": 3});
        assert_eq!(parse_ollama(&l).unwrap().output_tokens, Some(3));
    }

    #[test]
    fn model_lists_keep_chat_models_only() {
        let o = serde_json::json!({"data": [{"id": "text-embedding-3"}, {"id": "gpt-x"}, {"id": "whisper-1"}, {"id": "o-mini"}]});
        let ids: Vec<String> = parse_models(Provider::OpenAi, &o)
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["gpt-x", "o-mini"]);
        let a = serde_json::json!({"data": [{"id": "claude-opus-5-5", "display_name": "Claude Opus 5.5"}]});
        assert_eq!(
            parse_models(Provider::Anthropic, &a)[0].name,
            "Claude Opus 5.5"
        );
    }

    #[test]
    fn provider_errors_are_short_and_never_echo_keys() {
        assert_eq!(
            error_message(
                401,
                r#"{"error":{"message":"invalid x-api-key sk-ant-123"}}"#
            ),
            "the API key was not accepted"
        );
        assert!(
            error_message(400, r#"{"error":{"message":"model not found"}}"#)
                .contains("model not found")
        );
        assert_eq!(error_message(500, "<html>"), "the provider answered 500");
    }

    #[test]
    fn keys_round_trip_in_credential_manager() {
        let target = format!("SystemVitals/test/{}", std::process::id());
        keys::write(&target, "sk-test-not-a-real-key").unwrap();
        assert_eq!(
            keys::read(&target).as_deref(),
            Some("sk-test-not-a-real-key")
        );
        keys::delete(&target).unwrap();
        assert_eq!(keys::read(&target), None);
        keys::delete(&target).unwrap();
    }
}

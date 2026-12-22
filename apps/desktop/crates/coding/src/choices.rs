//! The model and effort lists every coding surface offers (the IDE's
//! selects, the daemon's pages): plain data, no UI.

/// THE claude model list — contract `codingModel` (fable, opus, haiku;
/// Sonnet is retired and reads as Opus), the ONE set every claude model
/// pick offers: the run's Model and the Computer use model. Models are explicit ALWAYS: no blank "Default" /
/// "CLI default" row in any of them. These are the CLI's family aliases,
/// which it resolves to the newest model of that family (Claude Code ≥
/// 2.1.257: `opus` → the newest Opus); the labels carry no version
/// number on purpose — see `coding::settings::DEFAULT_CLAUDE_MODEL`.
pub const MODEL_CHOICES: [(&str, &str); 3] = [
    ("Fable", "fable"),
    ("Opus", "opus"),
    ("Haiku", "haiku"),
];

/// Claude `--effort` levels; blank = leave the flag off (the CLI's own
/// default).
pub const EFFORT_CHOICES: [(&str, &str); 6] = [
    ("CLI default", ""),
    ("Low", "low"),
    ("Medium", "medium"),
    ("High", "high"),
    ("XHigh", "xhigh"),
    ("Max", "max"),
];

/// Codex models (contract `codexModel`, #EXP-2312: what codex offers a
/// ChatGPT account) — explicit like claude's: no blank "CLI default" row.
pub const CODEX_MODEL_CHOICES: [(&str, &str); 10] = [
    ("GPT-6.3 Astra", "gpt-6.3-astra"),
    ("GPT-6.2 Sol", "gpt-6.2-sol"),
    ("GPT-6.2 Astra", "gpt-6.2-astra"),
    ("GPT-6.1 Terra", "gpt-6.1-terra"),
    ("GPT-6.1 Sol", "gpt-6.1-sol"),
    ("GPT-6 Astra", "gpt-6-astra"),
    ("GPT-6 Sol", "gpt-6-sol"),
    ("GPT-6 Luna", "gpt-6-luna"),
    ("GPT-5.6 Terra", "gpt-5.6-terra"),
    ("GPT-5.6 Luna", "gpt-5.6-luna"),
];

/// Codex reasoning levels (contract `codexEffort`, codex's
/// `supportedReasoningEfforts`); blank = omit.
pub const CODEX_EFFORT_CHOICES: [(&str, &str); 7] = [
    ("CLI default", ""),
    ("Low", "low"),
    ("Medium", "medium"),
    ("High", "high"),
    ("XHigh", "xhigh"),
    ("Max", "max"),
    ("Ultra", "ultra"),
];

/// The model choice list for `agent` (EXP-201 — the dialog + settings pane
/// swap their selects from these).
pub fn model_choices_for(agent: crate::CodingAgent) -> &'static [(&'static str, &'static str)] {
    match agent {
        crate::CodingAgent::Claude => &MODEL_CHOICES,
        crate::CodingAgent::Codex => &CODEX_MODEL_CHOICES,
    }
}

/// The effort/reasoning/thinking choice list for `agent`.
pub fn effort_choices_for(agent: crate::CodingAgent) -> &'static [(&'static str, &'static str)] {
    match agent {
        crate::CodingAgent::Claude => &EFFORT_CHOICES,
        crate::CodingAgent::Codex => &CODEX_EFFORT_CHOICES,
    }
}


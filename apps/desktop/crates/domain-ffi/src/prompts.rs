//! Every confirm and choice prompt's words and answers (`domain::prompts`,
//! prompts.json). Port replaced: Android `Prompts` (P5a, #EXP-2493); iOS
//! `Prompts` in P5b.

use domain::prompts as d;

use crate::{guard, DcResult};

/// The contract's `roles`, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcPromptRole {
    Cancel,
    Default,
    Primary,
    Destructive,
    QuietDestructive,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcPromptAction {
    pub id: String,
    pub label: String,
    pub role: DcPromptRole,
}

/// A rendered prompt: `actions` in display order, `focus` = an action id.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcPrompt {
    pub id: String,
    pub title: String,
    pub body: Option<String>,
    pub actions: Vec<DcPromptAction>,
    pub focus: String,
}

/// One fixture entry: its `title*`/`body*` templates as (key, template) in
/// fixture order, its params, actions and focus.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcPromptSpec {
    pub id: String,
    pub copy_keys: Vec<String>,
    pub copy_texts: Vec<String>,
    pub params: Vec<String>,
    pub actions: Vec<DcPromptAction>,
    pub focus: String,
}

/// Which prompt, with its params (one per builder; Android
/// `Prompts.<Entry>.prompt(…)`).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcPromptRequest {
    DeleteIssue { identifier: String },
    PurgeIssue { identifier: String },
    DeleteIssues { count: i64 },
    DeleteFile { filename: String },
    MoveIssue { identifier: String, board: String },
    MergeIssuePr { number: Option<i64>, issue_count: i64 },
    MergeRunPr { number: Option<i64> },
    MergeNowPr { number: Option<i64>, stack: bool },
    StopRun,
    ResumeRun { device: Option<String> },
    DeleteTrigger,
    DeleteAction { name: String },
    RemoveDevice { name: String, devices: Option<String> },
    RemoveDeviceShare { name: String },
    UnshareDevice { team: String },
    DeleteTeam { name: String },
    TrashBoard { name: String },
    DeleteLabel { name: String },
    RemoveMember { name: String },
    LeaveTeam { name: String },
    MakeOwner { name: String },
    MakeMember { name: String },
    RemoveRepository { full_name: String },
    UnlinkSignInMethod { provider: String },
    RemovePassword,
    RemovePasskey { name: Option<String> },
    DeleteAccount { server: Option<String> },
    RemoveServer { server: String },
    RotateWebhookSecret { hook: String },
    RevokeMcpClient { client: String },
    ExponentialUiConsent { tool: String, destructive: bool },
}

fn role(role: d::Role) -> DcPromptRole {
    match role {
        d::Role::Cancel => DcPromptRole::Cancel,
        d::Role::Default => DcPromptRole::Default,
        d::Role::Primary => DcPromptRole::Primary,
        d::Role::Destructive => DcPromptRole::Destructive,
        d::Role::QuietDestructive => DcPromptRole::QuietDestructive,
    }
}

fn actions(actions: &[d::Action]) -> Vec<DcPromptAction> {
    actions
        .iter()
        .map(|action| DcPromptAction { id: action.id.to_string(), label: action.label.to_string(), role: role(action.role) })
        .collect()
}

fn number(n: Option<i64>) -> Option<u64> {
    n.and_then(|n| u64::try_from(n).ok())
}

fn size(n: i64) -> usize {
    usize::try_from(n).unwrap_or(0)
}

/// One prompt, rendered.
#[uniffi::export]
pub fn prompts_render(request: DcPromptRequest) -> DcResult<DcPrompt> {
    use DcPromptRequest as R;
    guard(|| {
        let prompt = match &request {
            R::DeleteIssue { identifier } => d::delete_issue(identifier),
            R::PurgeIssue { identifier } => d::purge_issue(identifier),
            R::DeleteIssues { count } => d::delete_issues(size(*count)),
            R::DeleteFile { filename } => d::delete_file(filename),
            R::MoveIssue { identifier, board } => d::move_issue(identifier, board),
            R::MergeIssuePr { number: n, issue_count } => d::merge_issue_pr(number(*n), size(*issue_count)),
            R::MergeRunPr { number: n } => d::merge_run_pr(number(*n)),
            R::MergeNowPr { number: n, stack } => d::merge_now_pr(number(*n), *stack),
            R::StopRun => d::stop_run(),
            R::ResumeRun { device } => d::resume_run(device.as_deref()),
            R::DeleteTrigger => d::delete_trigger(),
            R::DeleteAction { name } => d::delete_action(name),
            R::RemoveDevice { name, devices } => d::remove_device(name, devices.as_deref()),
            R::RemoveDeviceShare { name } => d::remove_device_share(name),
            R::UnshareDevice { team } => d::unshare_device(team),
            R::DeleteTeam { name } => d::delete_team(name),
            R::TrashBoard { name } => d::trash_board(name),
            R::DeleteLabel { name } => d::delete_label(name),
            R::RemoveMember { name } => d::remove_member(name),
            R::LeaveTeam { name } => d::leave_team(name),
            R::MakeOwner { name } => d::make_owner(name),
            R::MakeMember { name } => d::make_member(name),
            R::RemoveRepository { full_name } => d::remove_repository(full_name),
            R::UnlinkSignInMethod { provider } => d::unlink_sign_in_method(provider),
            R::RemovePassword => d::remove_password(),
            R::RemovePasskey { name } => d::remove_passkey(name.as_deref()),
            R::DeleteAccount { server } => d::delete_account(server.as_deref()),
            R::RemoveServer { server } => d::remove_server(server),
            R::RotateWebhookSecret { hook } => d::rotate_webhook_secret(hook),
            R::RevokeMcpClient { client } => d::revoke_mcp_client(client),
            R::ExponentialUiConsent { tool, destructive: false } => d::exponential_ui_consent(tool),
            R::ExponentialUiConsent { tool, destructive: true } => d::exponential_ui_consent_destructive(tool),
        };
        Ok(DcPrompt {
            id: prompt.id.to_string(),
            title: prompt.title,
            body: prompt.body,
            actions: actions(prompt.actions),
            focus: prompt.focus.to_string(),
        })
    })
}

/// Every entry, fixture order (the lock test and `Prompts.all`).
#[uniffi::export]
pub fn prompts_specs() -> DcResult<Vec<DcPromptSpec>> {
    guard(|| {
        Ok(d::ALL
            .iter()
            .map(|spec| DcPromptSpec {
                id: spec.id.to_string(),
                copy_keys: spec.copy.iter().map(|(key, _)| key.to_string()).collect(),
                copy_texts: spec.copy.iter().map(|(_, text)| text.to_string()).collect(),
                params: spec.params.iter().map(|p| p.to_string()).collect(),
                actions: actions(spec.actions),
                focus: spec.focus.to_string(),
            })
            .collect())
    })
}

/// VAPP-107: a call that sounds destructive (a word of the tool name or of
/// its `op` is one of the entry's `variants`).
#[uniffi::export]
pub fn prompts_destructive_tool(tool: String, op: Option<String>) -> DcResult<bool> {
    guard(|| Ok(d::destructive_tool(&tool, op.as_deref())))
}

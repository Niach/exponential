//! Every op of the protocol, one request each (#EDE-172's walks: the
//! anonymous level, a run that only sees).

use ede_protocol::{Capability, CaptureTarget, InputEvent, Request, SessionId, SpaceId, Token, WindowId};

const KEY_A: u32 = 30;

/// Every op but `hello`, one request each; `every` has no wildcard arm, so
/// a new op fails to compile here until it is placed.
pub fn requests(window: &WindowId) -> Vec<Request> {
    let w = || window.clone();
    let space = || SpaceId::new("space-1").unwrap();
    let key = || InputEvent::Key { key: KEY_A, pressed: true };
    let all = vec![
        Request::ListWindows,
        Request::ListOutputs,
        Request::FocusWindow { window: w() },
        Request::CloseWindow { window: w() },
        Request::MoveWindow { window: w(), x: 5, y: 5 },
        Request::MinimizeWindow { window: w() },
        Request::RestoreWindow { window: w() },
        Request::ToggleDesktop,
        Request::WindowAction { window: w(), action: ede_protocol::WindowAction::Above },
        Request::ListKeyboardLayouts,
        Request::SetKeyboardLayout { index: 0 },
        Request::Capture { target: CaptureTarget::Output { name: "HEADLESS-1".into() }, since: None },
        Request::Capture { target: CaptureTarget::Window { window: w() }, since: None },
        Request::Input { event: key(), bindings: false, person: false },
        Request::Input { event: key(), bindings: true, person: false },
        Request::PointerPosition,
        Request::HoldInput,
        Request::ReleaseInput,
        Request::ReloadConfig,
        Request::Lock,
        Request::Logout,
        Request::Unlock,
        Request::ListWorkspaces,
        Request::SwitchWorkspace { index: 1 },
        Request::MoveToWorkspace { window: w(), index: 1 },
        Request::SetOutput { name: "HEADLESS-1".into(), mode: None, scale: Some(2.0), position: None, transform: None, primary: None },
        Request::Subscribe,
        Request::MintGrant { session_id: SessionId::new("other").unwrap(), run_id: None, capabilities: vec![Capability::Capture], expires_at: None, service: None },
        Request::RevokeGrant { token: Token::new("0".repeat(64)).unwrap() },
        Request::OpenChannel { session_id: None, capabilities: vec![], expires_at: None },
        Request::OpenWayland,
        Request::HelperHello,
        Request::HolderRegister,
        Request::HolderPair,
        Request::OpenServices { capabilities: vec![Capability::System] },
        Request::OpenSecretPrompt { kind: ede_protocol::secret::PromptKind::Approve },
        Request::TakeSecretRequest,
        Request::OpenSealedPrompt { prompt: ede_protocol::prompt::SealedPrompt::Consent },
        Request::TakeSealedRequest,
        Request::SealedArmed,
        Request::LaunchEntry { entry: "/usr/share/applications/x.desktop".into(), token: None },
        Request::ConfirmScreenRun { session: SessionId::new("run-x").unwrap(), run: ede_protocol::RunId::new("r1").unwrap(), root: None, summary: "x".into(), continues: None, permission: None, spoken: false },
        Request::EndScreenRun { session: SessionId::new("run-x").unwrap(), run: None, keep: false },
        Request::SetSpaceOnly { on: true },
        Request::VoiceListening { listening: true },
        Request::ListScreenRuns,
        Request::TakeBackScreen { session: SessionId::new("run-x").unwrap() },
        Request::ListScreenRows,
        Request::PlaceAllowAgain { places: vec![] },
        Request::SecretFillTarget { space: 1 },
        Request::BindShortcuts { owner: "p".into(), shortcuts: vec![] },
        Request::UnbindShortcuts { owner: "p".into() },
        Request::ClipboardSerial,
        Request::ClipboardSnapshot,
        Request::ClipboardSet { items: vec![], sensitive: false, transient: false },
        Request::ClipboardTaken { serial: 1 },
        Request::ClipboardText,
        Request::ClipboardHistory { space: None },
        Request::ClipboardClear { space: None },
        Request::LaunchToken,
        Request::CreateSpace { width: 640, height: 480, service: None },
        Request::DestroySpace { space: space() },
        Request::ControlSpace { space: space(), control: ede_protocol::SpaceControl::Paused, view: None },
        Request::ParkSession { session: None, parked: None },
        Request::ScreenPermission {},
        Request::ScreenPermissionSwitch { app: "exponential-cli:0123456789abcdef0123456789abcdef".into(), permission: ede_protocol::Permission::ComputerUse, on: false },
        Request::ScreenRunHolds { session: SessionId::new("run-1").unwrap(), root: SessionId::new("root-1").unwrap(), permission: ede_protocol::Permission::ScreenMemoryRead },
        Request::ListSpaces,
        Request::Launch { argv: vec!["true".into()], env: Default::default(), cwd: None },
        Request::SpaceOfProcess { pid: std::process::id() },
        Request::SpaceReadiness,
        Request::SpaceBusy,
        Request::SpaceAccessibility,
        Request::StopApp { grace_ms: 1000 },
        Request::DeleteServiceProfile { key: "wrapper:x@1/0".into() },
        Request::PickRegion { mode: ede_protocol::PickMode::Area },
    ];
    let ops: std::collections::HashSet<std::mem::Discriminant<Request>> = all.iter().map(every).collect();
    assert_eq!(ops.len(), 74, "one request per op at least");
    all
}

pub fn every(request: &Request) -> std::mem::Discriminant<Request> {
    match request {
        Request::Hello { .. } | Request::ListWindows | Request::ListOutputs | Request::FocusWindow { .. } | Request::CloseWindow { .. } | Request::MoveWindow { .. } => {}
        Request::MinimizeWindow { .. } | Request::RestoreWindow { .. } | Request::ToggleDesktop | Request::WindowAction { .. } | Request::ListKeyboardLayouts | Request::SetKeyboardLayout { .. } | Request::Capture { .. } | Request::Input { .. } | Request::PointerPosition | Request::HoldInput => {}
        Request::ReleaseInput | Request::ReloadConfig | Request::Lock | Request::Logout | Request::Unlock | Request::ListWorkspaces | Request::SwitchWorkspace { .. } => {}
        Request::MoveToWorkspace { .. } | Request::SetOutput { .. } | Request::Subscribe | Request::MintGrant { .. } | Request::RevokeGrant { .. } | Request::OpenChannel { .. } | Request::OpenWayland | Request::OpenServices { .. } | Request::HelperHello | Request::HolderRegister | Request::HolderPair => {}
        Request::BindShortcuts { .. } | Request::UnbindShortcuts { .. } | Request::ClipboardSerial | Request::ClipboardSnapshot | Request::ClipboardSet { .. } | Request::ClipboardTaken { .. } => {}
        Request::ClipboardHistory { .. } | Request::ClipboardClear { .. } => {}
        Request::ClipboardText | Request::LaunchToken | Request::CreateSpace { .. } | Request::DestroySpace { .. } | Request::ControlSpace { .. } | Request::ParkSession { .. } | Request::ScreenPermission { .. } | Request::ScreenPermissionSwitch { .. } | Request::ScreenRunHolds { .. } | Request::ListSpaces | Request::Launch { .. } => {}
        Request::SpaceOfProcess { .. } | Request::SpaceReadiness | Request::SpaceBusy | Request::SpaceAccessibility | Request::PickRegion { .. } => {}
        Request::OpenSecretPrompt { .. } | Request::TakeSecretRequest => {}
        Request::OpenSealedPrompt { .. } | Request::TakeSealedRequest | Request::SealedArmed | Request::LaunchEntry { .. } => {}
        Request::ConfirmScreenRun { .. } | Request::EndScreenRun { .. } | Request::SetSpaceOnly { .. } | Request::VoiceListening { .. } | Request::ListScreenRuns | Request::TakeBackScreen { .. } | Request::ListScreenRows | Request::PlaceAllowAgain { .. } => {}
        Request::StopApp { .. } | Request::DeleteServiceProfile { .. } => {}
        Request::OpenSecretPrompt { .. } | Request::TakeSecretRequest | Request::SecretFillTarget { .. } => {}
    }
    std::mem::discriminant(request)
}


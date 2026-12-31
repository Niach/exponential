//! The runner core's `Backend` facets for an ARC backend (#EXP-2750), for a
//! host that plans over them. An ARC backend has no server: its work is
//! the ARC's voice turns, which the [`crate::hub::Hub`] runs itself, so the
//! pickup's work source is always empty, presence is the registry's own
//! `seen` record, and there are no git credentials. What a run writes back
//! as a reply goes to the ARC.

use std::sync::Arc;

use eagent::engine::reply::{ReplyCard, SubagentRow};
use runner_core::backend::{
    Beat, BeatAnswer, Commands, DeviceAdvert, GitCredential, GitCredentials, Identity, McpEndpoint, Peers, Presence,
    Registered, Tools, WorkSnapshot, WorkSource,
};
use runner_core::work::{
    AnswerInput, ForwardedIssues, ListenerTree, MemoryArchive, MemoryResult, MemoryWrite, ReplyExtras, ReplyResult, ReportReply,
    ResealTarget, SessionBrief, SessionMove, SessionReport, WorkError, WorkItem, WorkSink,
};
use runner_core::{Backend, RunSink};

use crate::agent::AgentEvent;
use crate::hub::Input;
use crate::session::hex;

/// One ARC backend's facets.
pub struct ArcBackend {
    pub user: [u8; 32],
    pub device: [u8; 32],
    pub registry: Arc<device_registry::RegistryNode>,
    /// The ARC's tools endpoint and its run's token.
    pub tools: Option<McpEndpoint>,
    pub hub: flume::Sender<Input>,
}

impl Identity for ArcBackend {
    fn kind(&self) -> &'static str {
        "arc"
    }
    /// The user's registry space.
    fn instance(&self) -> String {
        hex(&device_registry::space_id(&device_registry::UserId(self.user)))
    }
    fn account_id(&self) -> String {
        hex(&self.user)
    }
    fn device_id(&self) -> Option<String> {
        Some(hex(&self.device))
    }
}

impl Presence for ArcBackend {
    fn register(&self, _advert: &DeviceAdvert) -> Result<Registered, WorkError> {
        Ok(Registered {
            key_accepted: true,
            ..Registered::default()
        })
    }
    fn beat(&self, _beat: &Beat) -> Result<BeatAnswer, WorkError> {
        Ok(BeatAnswer {
            ok: true,
            ..BeatAnswer::default()
        })
    }
    fn rename(&self, _device_id: &str, _label: &str) -> Result<(), WorkError> {
        Err(WorkError::Other(
            "an ARC runner's name is its certificate's: re-pair to rename".into(),
        ))
    }
}

impl WorkSource for ArcBackend {
    fn snapshot(&self, _device_id: &str) -> Option<WorkSnapshot> {
        Some(WorkSnapshot {
            complete: true,
            ..WorkSnapshot::default()
        })
    }
    fn work_sink(&self) -> Arc<dyn WorkSink> {
        Arc::new(ArcSink { hub: self.hub.clone() })
    }
}

impl Commands for ArcBackend {
    fn complete(&self, _command_id: &str, _ok: bool, _message: Option<&str>) -> Result<bool, WorkError> {
        Ok(false)
    }
}

impl Tools for ArcBackend {
    fn mcp_endpoint(
        &self,
        _item: &WorkItem,
        _scope: &runner_core::backend::KeyScope,
    ) -> Result<Option<McpEndpoint>, WorkError> {
        Ok(self.tools.clone())
    }
}

impl GitCredentials for ArcBackend {
    fn credential(&self, _remote: &str) -> Option<GitCredential> {
        None
    }
}

impl Peers for ArcBackend {
    /// A current device of the user (its phones relay the ARC).
    fn allowed(&self, endpoint_id: &str) -> bool {
        let key = crate::kind::unhex32(endpoint_id);
        self.registry
            .with(|r| r.current(device_registry::net::now_secs()).contains(&key))
    }
}

impl Backend for ArcBackend {
    fn run_sink(&self) -> Arc<dyn RunSink> {
        Arc::new(ArcSink { hub: self.hub.clone() })
    }
}

/// What a run writes back: replies reach the ARC, the rest has no home.
pub struct ArcSink {
    hub: flume::Sender<Input>,
}

impl ArcSink {
    fn say(&self, text: &str) -> Result<String, WorkError> {
        self.hub
            .send(Input::Agent(AgentEvent::Reply {
                turn: 0,
                text: text.to_string(),
            }))
            .map_err(|_| WorkError::Other("the ARC backend stopped".into()))?;
        Ok(String::new())
    }
}

impl RunSink for ArcSink {
    fn report_reply(&self, _session_id: &str, _report: &SessionReport) -> Result<ReportReply, WorkError> {
        Ok(ReportReply::default())
    }
    fn reply(&self, _session_id: &str, body: &str, _card: Option<&ReplyCard>) -> Result<String, WorkError> {
        self.say(body)
    }
    fn reply_sealed(
        &self,
        _session_id: &str,
        body: &str,
        _card: Option<&serde_json::Value>,
        _extras: &ReplyExtras,
    ) -> Result<ReplyResult, WorkError> {
        self.say(body).map(|_| ReplyResult::default())
    }
    fn listeners(&self, _session_id: &str) -> Result<Vec<ListenerTree>, WorkError> {
        Ok(vec![])
    }
    fn resolve_card(&self, _input: &AnswerInput) -> Result<(), WorkError> {
        Ok(())
    }
    fn delivered(&self, _session_id: &str, _message_ids: &[String]) -> Result<(), WorkError> {
        Ok(())
    }
    fn subagent(&self, _session_id: &str, _row: &SubagentRow) -> Result<Option<String>, WorkError> {
        Ok(None)
    }
    fn leftover(&self, _session_id: &str, _branch: &str) -> Result<(), WorkError> {
        Ok(())
    }
    fn no_key_holder(&self, _session_id: &str, _reason: &str) -> Result<(), WorkError> {
        Ok(())
    }
    fn memories_upsert(
        &self,
        _session_id: &str,
        _mode: &str,
        _writes: &[MemoryWrite],
        _archives: &[MemoryArchive],
    ) -> Result<Vec<MemoryResult>, WorkError> {
        Ok(vec![])
    }
    fn post_message(&self, _session_id: &str, text: &str) -> Result<String, WorkError> {
        self.say(text)
    }
}

impl WorkSink for ArcSink {
    fn claim(&self, _session_id: &str, _device_id: Option<&str>, _branch: Option<&str>) -> Result<(), WorkError> {
        Ok(())
    }
    fn brief(&self, _session_id: &str, _device_id: &str) -> Result<SessionBrief, WorkError> {
        Ok(SessionBrief::default())
    }
    fn forwarded_issues(
        &self,
        _session_id: &str,
        _device_id: &str,
        _message_ids: &[String],
    ) -> Result<Vec<ForwardedIssues>, WorkError> {
        Ok(vec![])
    }
    fn consume(&self, _session_id: &str, _message_ids: &[String]) -> Result<(), WorkError> {
        Ok(())
    }
    fn reseal_target(&self, _session_id: &str, _device_id: &str) -> Result<Option<ResealTarget>, WorkError> {
        Ok(None)
    }
    fn reseal(&self, _session_id: &str, _device_id: &str, _message_id: &str, _body: &str) -> Result<(), WorkError> {
        Ok(())
    }
    fn mcp_picks(&self, _session_id: &str) -> Result<Vec<String>, WorkError> {
        Ok(vec![])
    }
    fn skill_picks(&self, _session_id: &str) -> Result<Vec<String>, WorkError> {
        Ok(vec![])
    }
    fn move_state(&self, _session_id: &str) -> Result<Option<SessionMove>, WorkError> {
        Ok(None)
    }
    fn handed_off(&self, _move_id: &str, _outcome: &str, _leftover: Option<&str>) -> Result<(), WorkError> {
        Ok(())
    }
}

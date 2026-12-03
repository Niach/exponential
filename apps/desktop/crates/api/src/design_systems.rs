//! #EXP-2328/2329: the typed `designSystems.*` client (web
//! `apps/web/src/lib/trpc/design-systems.ts`). Team design systems
//! (fixtures/design-systems.json, the screens design-system-pages.json):
//! every member reads, creates, edits, publishes, sets the team default and
//! deletes. Listing rides the three synced shapes; [`get`] is the published
//! document read (the draft rides the `design_systems` shape too).
//!
//! Plain blocking calls: run them on a background executor only.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ApiError;
use crate::trpc::TrpcClient;

/// One design system as the wire carries it (the `design_systems` row).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignSystem {
    pub id: String,
    #[serde(default)]
    pub team_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub draft: Option<Value>,
    #[serde(default)]
    pub revision: i64,
    #[serde(default)]
    pub published_version: i64,
}

/// One published version as `get` lists it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionEntry {
    #[serde(default)]
    pub number: i64,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub published_by_id: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
}

/// `designSystems.get {id, version}`: the version's document, its STAMPED
/// eUI theme and the version list.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Read {
    pub design_system: DesignSystem,
    /// `"draft"` or the number.
    #[serde(default)]
    pub version: Value,
    #[serde(default)]
    pub document: Value,
    #[serde(default)]
    pub theme: Value,
    #[serde(default)]
    pub versions: Vec<VersionEntry>,
}

#[derive(Serialize)]
struct GetInput<'a> {
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<Value>,
}

/// `designSystems.get`: `version` = `"draft"` or a number (`None` = the
/// draft, else the newest published).
pub fn get(trpc: &TrpcClient, id: &str, version: Option<Value>) -> Result<Read, ApiError> {
    trpc.query_with_input("designSystems.get", &GetInput { id, version })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DesignSystemResponse {
    design_system: DesignSystem,
}

/// `designSystems.create {teamId}`: no name = the server names it
/// (`copy.untitled`, de-duplicated).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Create {
    pub team_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

pub fn create(trpc: &TrpcClient, input: &Create) -> Result<DesignSystem, ApiError> {
    let response: DesignSystemResponse = trpc.mutation("designSystems.create", input)?;
    Ok(response.design_system)
}

/// `designSystems.update` (SAVE): never publishes; a stale
/// `expected_revision` = CONFLICT.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub id: String,
    pub expected_revision: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unlink: Option<Vec<String>>,
}

pub fn update(trpc: &TrpcClient, input: &Update) -> Result<DesignSystem, ApiError> {
    let response: DesignSystemResponse = trpc.mutation("designSystems.update", input)?;
    Ok(response.design_system)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PublishInput<'a> {
    id: &'a str,
    expected_revision: i64,
}

#[derive(Deserialize)]
struct PublishResponse {
    version: PublishedVersion,
}

#[derive(Deserialize)]
struct PublishedVersion {
    #[serde(default)]
    number: i64,
}

/// `designSystems.publish`: the new version's number.
pub fn publish(trpc: &TrpcClient, id: &str, expected_revision: i64) -> Result<i64, ApiError> {
    let response: PublishResponse = trpc.mutation("designSystems.publish", &PublishInput { id, expected_revision })?;
    Ok(response.version.number)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SetDefaultInput<'a> {
    team_id: &'a str,
    scope: &'static str,
    design_system_id: Option<&'a str>,
}

/// `designSystems.setDefault {teamId, scope: team, designSystemId | null}`.
pub fn set_team_default(trpc: &TrpcClient, team_id: &str, design_system_id: Option<&str>) -> Result<(), ApiError> {
    let _: serde::de::IgnoredAny = trpc.mutation("designSystems.setDefault", &SetDefaultInput { team_id, scope: "team", design_system_id })?;
    Ok(())
}

#[derive(Serialize)]
struct IdInput<'a> {
    id: &'a str,
}

/// `designSystems.delete {id}`.
pub fn delete(trpc: &TrpcClient, id: &str) -> Result<(), ApiError> {
    let _: serde::de::IgnoredAny = trpc.mutation("designSystems.delete", &IdInput { id })?;
    Ok(())
}

/// `designSystems.import` (THE IMPORT SHEET; the server parses).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Import {
    pub team_id: String,
    /// `css` | `tailwind` | `app` | `package` | `screenshot`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
}

/// What an import made: the new system and its warning count.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    pub design_system: DesignSystem,
    #[serde(default)]
    pub warnings: i64,
}

pub fn import(trpc: &TrpcClient, input: &Import) -> Result<Imported, ApiError> {
    trpc.mutation("designSystems.import", input)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EditorSessionResponse {
    #[serde(default)]
    session_id: Option<String>,
}

/// `designSystems.editorSession {id}`: the viewer's newest editor chat
/// root for the system (`None` = none yet).
pub fn editor_session(trpc: &TrpcClient, id: &str) -> Result<Option<String>, ApiError> {
    let response: EditorSessionResponse = trpc.query_with_input("designSystems.editorSession", &IdInput { id })?;
    Ok(response.session_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trpc::tests::one_shot_server;
    use crate::StaticToken;
    use std::sync::Arc;
    use std::time::Duration;

    fn client(base: &str) -> TrpcClient {
        TrpcClient::new(base, Arc::new(StaticToken("tok".to_string())))
    }

    fn request(captured: &flume::Receiver<String>) -> String {
        captured.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    #[test]
    fn get_reads_the_document_and_the_stamped_theme() {
        let (base, captured) = one_shot_server(
            200,
            r##"{"result":{"data":{"designSystem":{"id":"d-1","teamId":"t-1","name":"Brand","revision":4,"publishedVersion":2},"version":2,"document":{"format":1,"theme":{"extends":"neutral"}},"theme":{"id":"ds-d-1-v2","extends":"neutral"},"versions":[{"number":1},{"number":2,"note":"n"}]}}}"##,
        );
        let read = get(&client(&base), "d-1", Some(Value::from(2))).unwrap();
        assert_eq!(read.design_system.revision, 4);
        assert_eq!(read.version, Value::from(2));
        assert_eq!(read.theme["extends"], "neutral");
        assert_eq!(read.versions.len(), 2);
        let text = request(&captured);
        assert!(text.starts_with("GET /api/trpc/designSystems.get?input="), "{text}");
    }

    #[test]
    fn writes_post_their_keys() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"designSystem":{"id":"d-1","teamId":"t-1","name":"Untitled design system","revision":1,"publishedVersion":0},"txId":1}}}"#);
        let made = create(&client(&base), &Create { team_id: "t-1".into(), name: None }).unwrap();
        assert_eq!(made.id, "d-1");
        let text = request(&captured);
        assert!(text.starts_with("POST /api/trpc/designSystems.create HTTP/1.1"), "{text}");
        assert!(text.ends_with(r#"{"teamId":"t-1"}"#), "{text}");

        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"designSystem":{"id":"d-1","revision":5},"txId":2}}}"#);
        let input = Update { id: "d-1".into(), expected_revision: 4, document: Some(serde_json::json!({"format": 1})), unlink: Some(vec!["a.css".into()]), ..Update::default() };
        assert_eq!(update(&client(&base), &input).unwrap().revision, 5);
        assert!(request(&captured).ends_with(r#"{"id":"d-1","expectedRevision":4,"document":{"format":1},"unlink":["a.css"]}"#));

        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"designSystem":{"id":"d-1"},"version":{"id":"v-3","number":3},"txId":3}}}"#);
        assert_eq!(publish(&client(&base), "d-1", 5).unwrap(), 3);
        assert!(request(&captured).ends_with(r#"{"id":"d-1","expectedRevision":5}"#));

        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"default":{"id":"x"},"txId":4}}}"#);
        set_team_default(&client(&base), "t-1", None).unwrap();
        assert!(request(&captured).ends_with(r#"{"teamId":"t-1","scope":"team","designSystemId":null}"#));

        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"txId":5}}}"#);
        delete(&client(&base), "d-1").unwrap();
        assert!(request(&captured).starts_with("POST /api/trpc/designSystems.delete HTTP/1.1"));

        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"designSystem":{"id":"d-2"},"warnings":2,"txId":6}}}"#);
        let imported = import(&client(&base), &Import { team_id: "t-1".into(), kind: "css".into(), content: Some(":root{}".into()), ..Import::default() }).unwrap();
        assert_eq!((imported.design_system.id.as_str(), imported.warnings), ("d-2", 2));
        assert!(request(&captured).ends_with(r#"{"teamId":"t-1","kind":"css","content":":root{}"}"#));
    }

    #[test]
    fn the_editor_chat_send_names_the_design_system() {
        let input = crate::sessions::SendInput {
            team_id: Some("t-1".into()),
            design_system_id: Some("d-1".into()),
            text: Some("Make it orange".into()),
            ..Default::default()
        };
        assert_eq!(serde_json::to_string(&input).unwrap(), r#"{"teamId":"t-1","text":"Make it orange","designSystemId":"d-1"}"#);
    }

    #[test]
    fn editor_session_reads_null_as_none() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"sessionId":null}}}"#);
        assert_eq!(editor_session(&client(&base), "d-1").unwrap(), None);
        assert!(request(&captured).starts_with("GET /api/trpc/designSystems.editorSession?input="));
        let (base, _) = one_shot_server(200, r#"{"result":{"data":{"sessionId":"s-9"}}}"#);
        assert_eq!(editor_session(&client(&base), "d-1").unwrap().as_deref(), Some("s-9"));
    }
}

//! Typed `boards.*` tRPC helpers (masterplan-v3 §4.2 create-board dialog +
//! settings Boards pane). Verified against
//! `apps/web/src/lib/trpc/boards.ts`:
//!
//! - `boards.create({teamId, name, prefix, icon?, color?,
//!   repository?, defaultBranch?})` → `{board, txId}` — `repository`
//!   (optional) is the `{repositoryId}` OR `{fullName, …}` union
//!   ([`BoardRepositoryInput`]); `defaultBranch` (EXP-712) is only
//!   meaningful with one. (slug is server-derived — there is no slug
//!   field, §4.2; prefix is uppercased server-side.)
//! - `boards.update({boardId, name?, color?, icon?, defaultBranch?})` →
//!   `{board, txId}` (EXP-707; EXP-712 added the branch, whose explicit
//!   `null` clears the pin).
//! - `boards.delete({boardId})` → `{ok, txId}` (owner-only).
//! - `boards.archive({boardId})` / `boards.unarchive({boardId})` → `{ok, txId}`
//!   and `boards.listArchived({teamId})` → `[{id, name, …, archivedAt}]`
//!   (owner-only, EXP-500). Archiving is the non-purging sibling of the trash:
//!   the board and all of its issues leave every shape, so an archived board
//!   is NOT in the synced collection — this tRPC read is the only way to see
//!   one.
//!
//! (`boards.updatePreviewConfig` is the §7 run-target mirror — owned by the
//! run-configs surface, not wrapped here.)

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::trpc::TrpcClient;

/// Slim camelCase mirror of the board row a mutation returns.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardOut {
    pub id: String,
    #[serde(default)]
    pub team_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    /// v4 §3.1: the board's one repository (`boards.repositoryId`).
    #[serde(default)]
    pub repository_id: Option<String>,
    /// EXP-712: the board's own branch pin (`null` = follow the repo).
    #[serde(default)]
    pub default_branch: Option<String>,
}

/// The backing repository for a new board (v4 §3.1 — `boards.repositoryId`
/// is NOT NULL, so `boards.create` requires one). Mirrors the server's
/// `repositoryInputSchema` union: either `Registry` (an existing registry repo,
/// `{repositoryId}`) or `Inline` (connect a GitHub-App repo in the same
/// transaction, `{fullName, defaultBranch?, private?}` — the installation id
/// is resolved server-side, never sent by clients). The
/// create-board dialog offers both — the registry picker and, when the App is
/// installed, an inline GitHub repo.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum BoardRepositoryInput {
    #[serde(rename_all = "camelCase")]
    Registry {
        repository_id: String,
    },
    #[serde(rename_all = "camelCase")]
    Inline {
        full_name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        default_branch: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        private: Option<bool>,
    },
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardsCreateInput {
    pub team_id: String,
    pub name: String,
    /// ≤10 chars; server uppercases (web derives it from the name but keeps
    /// it editable — `derivePrefix`, §4.2).
    pub prefix: String,
    /// Curated icon name (`domain::contract::BOARD_ICON_VALUES`); omitted when
    /// unset so the server picks a default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// `#rrggbb`; server defaults to `#6366f1` when omitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The board's backing repository. Optional (nullable
    /// `repository_id`) — omitted for a repo-less board.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository: Option<BoardRepositoryInput>,
    /// EXP-712: the branch this board's coding sessions start from. Only
    /// meaningful with a `repository` (the server ignores it otherwise);
    /// omitted = follow the repo's own default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardsCreateOutput {
    pub board: BoardOut,
    #[serde(default)]
    pub tx_id: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardsUpdateInput {
    /// EXP-707: the wire name is `boardId` (renamed from `id`).
    pub board_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Curated board icon name (EXP-288 — the per-board settings page's icon
    /// grid; server: `boardIconSchema.nullable().optional()`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// EXP-712's branch pin, three-state on the wire: absent = untouched,
    /// `Some(Some(branch))` = pin it, `Some(None)` = an explicit JSON `null`
    /// that clears the pin (follow the repo's default again).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<Option<String>>,
    /// #EXP-2767 (renames.json), owners: the URL slug and the identifier
    /// prefix; the old ones stay aliases.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
}

impl BoardsUpdateInput {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            board_id: id.into(),
            name: None,
            color: None,
            icon: None,
            default_branch: None,
            slug: None,
            prefix: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardsUpdateOutput {
    pub board: BoardOut,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OkTxOutput {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub tx_id: Option<i64>,
}

/// `boards.create` — mutation. Blocking; background executor only (§3.5).
pub fn boards_create(
    trpc: &TrpcClient,
    input: &BoardsCreateInput,
) -> Result<BoardsCreateOutput, ApiError> {
    trpc.mutation("boards.create", input)
}

/// `boards.update` — mutation.
pub fn boards_update(
    trpc: &TrpcClient,
    input: &BoardsUpdateInput,
) -> Result<BoardsUpdateOutput, ApiError> {
    trpc.mutation("boards.update", input)
}

/// `boards.setRepository({boardId, repositoryId, defaultBranch?})` →
/// `{board, txId}` (v4 §3.2 / §5.3): retarget a board at another registry
/// repository. The v4 replacement for the deleted
/// `repositories.link/unlink/setPrimary` link procs — a board has exactly
/// one repository now. Owner/manage-repos gated server-side; the repo must
/// belong to the board's team.
///
/// EXP-712: the board's branch pin belongs to the OLD repo, so the server
/// RESETS it on every retarget unless `default_branch` names the new one.
pub fn boards_set_repository(
    trpc: &TrpcClient,
    board_id: &str,
    repository_id: Option<&str>,
    default_branch: Option<&str>,
) -> Result<BoardsCreateOutput, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        board_id: &'a str,
        /// Nullable server-side — an explicit `null` unlinks the board, so
        /// this is deliberately NOT skipped when `None`.
        repository_id: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        default_branch: Option<&'a str>,
    }
    trpc.mutation(
        "boards.setRepository",
        &Input {
            board_id,
            repository_id,
            default_branch,
        },
    )
}

/// `boards.delete` — mutation (owner-only; permission failures
/// surface as `ApiError::Http` with the server message).
pub fn boards_delete(trpc: &TrpcClient, board_id: &str) -> Result<OkTxOutput, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        board_id: &'a str,
    }
    trpc.mutation("boards.delete", &Input { board_id })
}

/// One archived board, as `boards.listArchived` returns it. No `purgeAt`
/// counterpart to the trash card's countdown — nothing ever deletes an
/// archived board.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedBoard {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub repository_id: Option<String>,
    /// ISO-8601; the server sends a plain JSON date string (no transformer).
    #[serde(default)]
    pub archived_at: Option<String>,
}

/// `boards.archive` — mutation (owner-only, EXP-500). Hides the board and all
/// of its issues from everyone until it is unarchived; deletes nothing. The
/// board leaves the synced collection on the next Electric delta, which is
/// what makes it vanish from the rail, pickers and search.
pub fn boards_archive(trpc: &TrpcClient, board_id: &str) -> Result<OkTxOutput, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        board_id: &'a str,
    }
    trpc.mutation("boards.archive", &Input { board_id })
}

/// `boards.unarchive` — mutation (owner-only). The board and its whole history
/// sync back in.
pub fn boards_unarchive(trpc: &TrpcClient, board_id: &str) -> Result<OkTxOutput, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        board_id: &'a str,
    }
    trpc.mutation("boards.unarchive", &Input { board_id })
}

/// `boards.listArchived` — query (owner-only). Archived boards are excluded
/// from the boards shape, so this is the ONLY way the client can see them.
pub fn boards_list_archived(
    trpc: &TrpcClient,
    team_id: &str,
) -> Result<Vec<ArchivedBoard>, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        team_id: &'a str,
    }
    trpc.query_with_input("boards.listArchived", &Input { team_id })
}

/// One trashed board, as `boards.listDeleted` returns it (owner-only): the
/// 48h trash the settings page's Trash section lists until the purge.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedBoard {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    /// ISO-8601: when the purge job removes the board for good.
    #[serde(default)]
    pub purge_at: Option<String>,
}

/// `boards.listDeleted` — query (owner-only). Trashed boards are out of the
/// boards shape too, so this is the only way to see them.
pub fn boards_list_deleted(
    trpc: &TrpcClient,
    team_id: &str,
) -> Result<Vec<TrashedBoard>, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        team_id: &'a str,
    }
    trpc.query_with_input("boards.listDeleted", &Input { team_id })
}

/// `boards.restore` — mutation (owner-only): takes a board back out of the
/// trash before its purge.
pub fn boards_restore(trpc: &TrpcClient, board_id: &str) -> Result<OkTxOutput, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        board_id: &'a str,
    }
    trpc.mutation("boards.restore", &Input { board_id })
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

    #[test]
    fn create_posts_camel_case_and_decodes_board() {
        let (base, captured) = one_shot_server(
            200,
            r##"{"result":{"data":{"board":{"id":"p-1","teamId":"w-1","name":"Gate","slug":"gate","prefix":"GATE","color":"#6366f1"},"txId":9}}}"##,
        );
        let out = boards_create(
            &client(&base),
            &BoardsCreateInput {
                team_id: "w-1".to_string(),
                name: "Gate".to_string(),
                prefix: "gate".to_string(),
                icon: Some("code".to_string()),
                color: None,
                repository: Some(BoardRepositoryInput::Registry {
                    repository_id: "repo-1".to_string(),
                }),
                default_branch: None,
            },
        )
        .unwrap();
        assert_eq!(out.board.slug.as_deref(), Some("gate"));
        assert_eq!(out.tx_id, Some(9));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/boards.create HTTP/1.1"));
        // No slug in the input (server-derived, §4.2) and no null color noise;
        // the board sends `icon` and the repository as the `{repositoryId}`
        // registry arm.
        assert!(request.ends_with(
            r#"{"teamId":"w-1","name":"Gate","prefix":"gate","icon":"code","repository":{"repositoryId":"repo-1"}}"#
        ));
    }

    #[test]
    fn inline_repository_serializes_as_camel_case_union_arm() {
        let inline = BoardRepositoryInput::Inline {
            full_name: "acme/app".to_string(),
            default_branch: Some("main".to_string()),
            private: Some(true),
        };
        assert_eq!(
            serde_json::to_string(&inline).unwrap(),
            r#"{"fullName":"acme/app","defaultBranch":"main","private":true}"#
        );
        // Optional fields drop out when unknown (server fills defaults).
        let sparse = BoardRepositoryInput::Inline {
            full_name: "acme/app".to_string(),
            default_branch: None,
            private: None,
        };
        assert_eq!(
            serde_json::to_string(&sparse).unwrap(),
            r#"{"fullName":"acme/app"}"#
        );
    }

    #[test]
    fn update_omits_untouched_fields() {
        let mut input = BoardsUpdateInput::new("p-1");
        input.name = Some("Renamed".to_string());
        let json = serde_json::to_string(&input).unwrap();
        assert_eq!(json, r#"{"boardId":"p-1","name":"Renamed"}"#);

        // EXP-288: the per-board settings page's icon update.
        let mut input = BoardsUpdateInput::new("p-1");
        input.icon = Some("rocket".to_string());
        let json = serde_json::to_string(&input).unwrap();
        assert_eq!(json, r#"{"boardId":"p-1","icon":"rocket"}"#);
    }

    /// EXP-712: the branch pin is three-state — untouched, pinned, or an
    /// EXPLICIT `null` that clears it. A skipped `null` would silently keep
    /// the old pin, so "follow the repo again" must reach the wire.
    #[test]
    fn update_sends_an_explicit_null_to_clear_the_branch_pin() {
        let mut input = BoardsUpdateInput::new("p-1");
        input.default_branch = Some(Some("develop".to_string()));
        assert_eq!(
            serde_json::to_string(&input).unwrap(),
            r#"{"boardId":"p-1","defaultBranch":"develop"}"#
        );

        let mut input = BoardsUpdateInput::new("p-1");
        input.default_branch = Some(None);
        assert_eq!(
            serde_json::to_string(&input).unwrap(),
            r#"{"boardId":"p-1","defaultBranch":null}"#
        );

        // Untouched drops out entirely (a rename must not clear the pin).
        let mut input = BoardsUpdateInput::new("p-1");
        input.name = Some("Renamed".to_string());
        assert_eq!(
            serde_json::to_string(&input).unwrap(),
            r#"{"boardId":"p-1","name":"Renamed"}"#
        );
    }

    /// EXP-712: `boards.create` carries the branch beside the repository, and
    /// a retarget only keeps a branch when one is named (the server resets it
    /// otherwise — the pin belonged to the old repo).
    #[test]
    fn create_and_set_repository_carry_the_branch() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"board":{"id":"p-1","teamId":"w-1","name":"Gate","defaultBranch":"develop"},"txId":9}}}"#,
        );
        let out = boards_create(
            &client(&base),
            &BoardsCreateInput {
                team_id: "w-1".to_string(),
                name: "Gate".to_string(),
                prefix: "GATE".to_string(),
                icon: None,
                color: None,
                repository: Some(BoardRepositoryInput::Registry {
                    repository_id: "repo-1".to_string(),
                }),
                default_branch: Some("develop".to_string()),
            },
        )
        .unwrap();
        assert_eq!(out.board.default_branch.as_deref(), Some("develop"));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(
            r#"{"teamId":"w-1","name":"Gate","prefix":"GATE","repository":{"repositoryId":"repo-1"},"defaultBranch":"develop"}"#
        ), "{request}");

        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"board":{"id":"p-1"},"txId":4}}}"#);
        boards_set_repository(&client(&base), "p-1", Some("repo-2"), None).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#"{"boardId":"p-1","repositoryId":"repo-2"}"#), "{request}");

        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"board":{"id":"p-1"},"txId":5}}}"#);
        boards_set_repository(&client(&base), "p-1", Some("repo-2"), Some("develop")).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            request.ends_with(
                r#"{"boardId":"p-1","repositoryId":"repo-2","defaultBranch":"develop"}"#
            ),
            "{request}"
        );
    }

    #[test]
    fn delete_decodes_ok_tx() {
        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"ok":true,"txId":3}}}"#);
        let out = boards_delete(&client(&base), "p-1").unwrap();
        assert!(out.ok);
        assert_eq!(out.tx_id, Some(3));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#"{"boardId":"p-1"}"#));
    }

    #[test]
    fn archive_and_unarchive_post_camel_case_board_id() {
        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"ok":true,"txId":7}}}"#);
        let out = boards_archive(&client(&base), "p-1").unwrap();
        assert!(out.ok);
        assert_eq!(out.tx_id, Some(7));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/boards.archive HTTP/1.1"));
        assert!(request.ends_with(r#"{"boardId":"p-1"}"#));

        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"ok":true,"txId":8}}}"#);
        boards_unarchive(&client(&base), "p-1").unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/boards.unarchive HTTP/1.1"));
        assert!(request.ends_with(r#"{"boardId":"p-1"}"#));
    }

    #[test]
    fn list_archived_is_a_query_and_decodes_rows() {
        let (base, captured) = one_shot_server(
            200,
            r##"{"result":{"data":[{"id":"p-1","name":"Old","slug":"old","prefix":"OLD","color":"#6366f1","icon":null,"repositoryId":null,"archivedAt":"2026-08-01T00:00:00.000Z"}]}}"##,
        );
        let rows = boards_list_archived(&client(&base), "w-1").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Old");
        assert_eq!(rows[0].archived_at.as_deref(), Some("2026-08-01T00:00:00.000Z"));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        // A GET with the percent-encoded raw-JSON input, per trpc.rs.
        assert!(request.starts_with("GET /api/trpc/boards.listArchived?input="));
        assert!(request.contains("%22teamId%22"));
    }
}

/// #EXP-2583: `boards.flow{boardId, weeks}`'s answer.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardFlow {
    pub weeks: u32,
    pub flow: Vec<serde_json::Value>,
}

/// #EXP-2583: `boards.flow{boardId, weeks}`: the board's weekly flow (member read).
pub fn boards_flow(trpc: &TrpcClient, board_id: &str, weeks: u32) -> Result<BoardFlow, ApiError> {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        board_id: &'a str,
        weeks: u32,
    }
    trpc.query_with_input("boards.flow", &Input { board_id, weeks })
}

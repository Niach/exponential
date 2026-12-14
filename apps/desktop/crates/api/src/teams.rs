//! Typed `teams.*` / `teamMembers.*` / `teamInvites.*` tRPC
//! helpers (masterplan-v3 §4.2 create-team dialog, Settings → General /
//! Members / Danger Zone, and the accept-invite surface). Verified against
//! `apps/web/src/lib/trpc/teams.ts`, `team-members.ts`,
//! `team-invites.ts`:
//!
//! - `teams.create({name, iconUrl?})` → `{team, txId}`
//! - `teams.update({teamId, name?, iconUrl?, estimationType?, agentPrompt?, yoloMode?, mergeMode?})` → `{team, txId}` (EXP-707, EXP-1025, EXP-1105, EXP-1710)
//! - `teams.getAgentPrompt({teamId})` → `{agentPrompt, agentPromptUpdatedAt, maxBytes}` (query, EXP-1025)
//! - `teams.getRotationAccounts({teamId})` → `{rotationAccounts}` (query, #EXP-2593)
//! - `teams.delete({teamId})` → `{ok, txId}`
//! - `teamMembers.updateRole({memberId, role})` → `{member}`
//! - `teamMembers.remove({memberId})` → `{ok}` (also "Leave team")
//! - `teamInvites.create({teamId, role, email?, name?, placeholderUserId?})` →
//!   `{invite, token, emailDelivered, memberUserId}` (EXP-630)
//! - `teamInvites.accept({token})` → `{team, alreadyMember, txId?}`
//! - `teamInvites.list({teamId})` → `{invites}` (query)
//! - `teamInvites.revoke({id})` → `{ok}`
//! - `teamInvites.getByToken({token})` → `{invite}` (public query — the
//!   §4.2 invite preview card)

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::patch::Patch;
use crate::boards::OkTxOutput;
use crate::trpc::TrpcClient;

/// `team_member_role` — the only two roles (contract-locked).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TeamRole {
    Owner,
    Member,
}

/// Slim camelCase mirror of the team row a mutation returns.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamOut {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub slug: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamTxOutput {
    pub team: TeamOut,
    #[serde(default)]
    pub tx_id: Option<i64>,
}

/// `teams.create` — mutation. Failures (the owned-teams cap) surface as
/// `ApiError::Http` with the server's sentence.
pub fn teams_create(
    trpc: &TrpcClient,
    name: &str,
    icon_url: Option<&str>,
) -> Result<TeamTxOutput, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        name: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        icon_url: Option<&'a str>,
    }
    trpc.mutation("teams.create", &Input { name, icon_url })
}

/// `teams.create` with the #EXP-2277 copy-from: `copy_from_team_id` links
/// that team's GitHub repositories the caller's connection reaches.
pub fn teams_create_from(
    trpc: &TrpcClient,
    name: &str,
    copy_from_team_id: Option<&str>,
) -> Result<TeamTxOutput, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        name: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        copy_from_team_id: Option<&'a str>,
    }
    trpc.mutation("teams.create", &Input { name, copy_from_team_id })
}

/// One `teams.setupPeople` suggestion (#EXP-2277 PEOPLE).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SetupPerson {
    pub user_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub teams: Vec<String>,
}

/// `teams.setupPeople` — query: members of the caller's other teams who are
/// neither members of nor invited to `team_id`, ranked server-side.
pub fn teams_setup_people(trpc: &TrpcClient, team_id: &str) -> Result<Vec<SetupPerson>, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        team_id: &'a str,
    }
    #[derive(Deserialize)]
    struct Output {
        #[serde(default)]
        people: Vec<SetupPerson>,
    }
    let out: Output = trpc.query_with_input("teams.setupPeople", &Input { team_id })?;
    Ok(out.people)
}

/// `teams.update` input (Settings → General and, since EXP-771, → Helpdesk;
/// owner-only). Every field past `team_id` is a PATCH — an omitted one is not
/// sent and the server leaves that column alone.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamsUpdateInput {
    /// EXP-707: the wire name is `teamId` (renamed from `id`).
    pub team_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Patch::is_omit")]
    pub icon_url: Patch<String>,
    /// EXP-630: the estimate scale (contract `issueEstimation`; `none` = off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimation_type: Option<String>,
    /// EXP-1025: the team prompt, raw markdown; `Some("")` clears it. The
    /// server refuses more than `domain::contract::TEAM_AGENT_PROMPT_MAX_BYTES`
    /// UTF-8 bytes (BAD_REQUEST), so the editor counts bytes, not chars.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_prompt: Option<String>,
    /// EXP-1105: yolo mode — hides Reviews, Files and Source Control for
    /// every member and auto-merges every PR an agent opens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yolo_mode: Option<bool>,
    /// #EXP-1710: the merge train's mode (contract `teamMergeMode`: `auto` |
    /// `approval`), owner-set from Settings → General's Merge row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merge_mode: Option<String>,
    /// VAPP-201: the team time zone (`Patch::Null` = each device's own).
    #[serde(skip_serializing_if = "Patch::is_omit")]
    pub time_zone: Patch<String>,
    /// #EXP-2593: the logins (by name) the account rotation may move the
    /// team's runs onto; `Some(vec![])` = any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation_accounts: Option<Vec<String>>,
    /// #EXP-2767 (renames.json): the URL slug (owners); the old one stays
    /// an alias and the hosted repos' owner follows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
}

impl TeamsUpdateInput {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            team_id: id.into(),
            name: None,
            icon_url: Patch::Omit,
            estimation_type: None,
            agent_prompt: None,
            yolo_mode: None,
            merge_mode: None,
            time_zone: Patch::Omit,
            rotation_accounts: None,
            slug: None,
        }
    }
}

/// #EXP-2593 `teams.getRotationAccounts` — query, any member. Server-only
/// like the team prompt: the Agents settings row and the device's account
/// rotation read it here. Empty = any login.
pub fn teams_get_rotation_accounts(trpc: &TrpcClient, team_id: &str) -> Result<Vec<String>, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        team_id: &'a str,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Output {
        #[serde(default)]
        rotation_accounts: Vec<String>,
    }
    let out: Output = trpc.query_with_input("teams.getRotationAccounts", &Input { team_id })?;
    Ok(out.rotation_accounts)
}

/// `teams.getAgentPrompt` output (EXP-1025).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeamAgentPrompt {
    /// The raw markdown; empty = the team has no prompt.
    #[serde(default)]
    pub agent_prompt: String,
    /// ISO timestamp of the last write, `None` until the first one.
    #[serde(default)]
    pub agent_prompt_updated_at: Option<String>,
    /// The server's cap in UTF-8 bytes (the contract value, echoed so an
    /// older client never counts against a stale number).
    #[serde(default)]
    pub max_bytes: Option<usize>,
}

/// `teams.getAgentPrompt` — query, any member. The team prompt is NOT on the
/// teams shape (server-only like `actions.body`), so this is the one read
/// path: the Settings → General editor and the launcher at prepare/resume
/// time both take it from here.
pub fn teams_get_agent_prompt(
    trpc: &TrpcClient,
    team_id: &str,
) -> Result<TeamAgentPrompt, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        team_id: &'a str,
    }
    trpc.query_with_input("teams.getAgentPrompt", &Input { team_id })
}

/// `teams.update` — mutation.
pub fn teams_update(
    trpc: &TrpcClient,
    input: &TeamsUpdateInput,
) -> Result<TeamTxOutput, ApiError> {
    trpc.mutation("teams.update", input)
}

/// `teams.delete` — mutation (Danger Zone; owner-gated server-side).
pub fn teams_delete(trpc: &TrpcClient, team_id: &str) -> Result<OkTxOutput, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        team_id: &'a str,
    }
    trpc.mutation("teams.delete", &Input { team_id })
}

// ---------------------------------------------------------------------------
// teamMembers.* (Settings → Members)
// ---------------------------------------------------------------------------

/// Slim camelCase mirror of a team-member row.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamMemberOut {
    pub id: String,
    #[serde(default)]
    pub team_id: Option<String>,
    #[serde(default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
}

/// `teamMembers.updateRole` — mutation (Make owner / Make member).
pub fn team_members_update_role(
    trpc: &TrpcClient,
    member_id: &str,
    role: TeamRole,
) -> Result<TeamMemberOut, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        member_id: &'a str,
        role: TeamRole,
    }
    #[derive(Deserialize)]
    struct Output {
        member: TeamMemberOut,
    }
    let out: Output = trpc.mutation("teamMembers.updateRole", &Input { member_id, role })?;
    Ok(out.member)
}

/// `teamMembers.remove` — mutation (Remove member / Leave team —
/// self-removal is the leave path).
pub fn team_members_remove(trpc: &TrpcClient, member_id: &str) -> Result<(), ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        member_id: &'a str,
    }
    #[derive(Deserialize)]
    struct Output {
        #[allow(dead_code)]
        #[serde(default)]
        ok: bool,
    }
    let _: Output = trpc.mutation("teamMembers.remove", &Input { member_id })?;
    Ok(())
}

/// The member row `teamMembers.addPlaceholder` hands back (FEED-108): the
/// placeholder just seated — `id` is the USER id (the assignee id), `name` the
/// typed name or the mailbox local part the server fell back to.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedPlaceholder {
    pub id: String,
    pub member_id: String,
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub role: Option<String>,
}

/// `teamMembers.addPlaceholder` — mutation (owner-only). FEED-108 "Add
/// without inviting": puts the person on the roster as a PLACEHOLDER member
/// (web `InviteMemberForm`'s outline button) — assignable at once, no mail;
/// the row reads "Not invited" until Send invite. `name` empty/absent =
/// the mailbox local part. A 400 carries the refusal (already a member, or an
/// address that has an account and must be invited).
pub fn team_members_add_placeholder(
    trpc: &TrpcClient,
    team_id: &str,
    email: &str,
    name: Option<&str>,
) -> Result<AddedPlaceholder, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        team_id: &'a str,
        email: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<&'a str>,
    }
    #[derive(Deserialize)]
    struct Output {
        member: AddedPlaceholder,
    }
    let out: Output = trpc.mutation(
        "teamMembers.addPlaceholder",
        &Input {
            team_id,
            email,
            name: name.filter(|name| !name.is_empty()),
        },
    )?;
    Ok(out.member)
}

// ---------------------------------------------------------------------------
// teamInvites.* (Settings → Members invites + the accept surface)
// ---------------------------------------------------------------------------

/// camelCase mirror of an invite row (the synced shape is snake_case; this is
/// the tRPC return form).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamInviteOut {
    pub id: String,
    #[serde(default)]
    pub team_id: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub accepted_at: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
    /// Optional invitee email (EXP-188 invite-by-email; null on link-only
    /// invites).
    #[serde(default)]
    pub email: Option<String>,
    /// EXP-630: the placeholder member this invite is bound to (null on link
    /// invites and on invites to an existing account).
    #[serde(default)]
    pub placeholder_user_id: Option<String>,
    /// Only on `getByToken` (joined for the preview card).
    #[serde(default)]
    pub team_name: Option<String>,
    /// #EXP-2277 (team-setup.json JOIN), `getByToken` only: the team image,
    /// who invited, how many are in and the first members.
    #[serde(default)]
    pub team_icon_url: Option<String>,
    #[serde(default)]
    pub inviter_name: Option<String>,
    #[serde(default)]
    pub member_count: Option<u32>,
    #[serde(default)]
    pub members: Vec<InvitePreviewMember>,
}

/// One member of the join preview's AvatarGroup.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvitePreviewMember {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteCreateOutput {
    pub invite: TeamInviteOut,
    /// The raw invite token — pair it with the instance URL for the
    /// copy-to-clipboard link (`{base}/invite/{token}`).
    pub token: String,
    /// EXP-188: `null` = no email requested, `true` = invite link mailed,
    /// `false` = mail requested but delivery failed (show the link instead).
    #[serde(default)]
    pub email_delivered: Option<bool>,
    /// EXP-630: the PLACEHOLDER member the invite put on the roster (the
    /// re-invited one on a resend). `null` on a link invite and when the
    /// address already belongs to an account.
    #[serde(default)]
    pub member_user_id: Option<String>,
}

/// EXP-630: the placeholder-member extras of an invite by email. All-`None`
/// (`Default`) keeps the wire shape byte-identical to the EXP-188 invite.
#[derive(Clone, Copy, Debug, Default)]
pub struct InviteExtras<'a> {
    /// The placeholder's display name; empty/absent = the mailbox local part.
    pub name: Option<&'a str>,
    /// Re-invite THIS unclaimed placeholder member ("Resend invite"),
    /// optionally at a corrected address — the roster row keeps its
    /// attributions.
    pub placeholder_user_id: Option<&'a str>,
}

/// `teamInvites.create` — mutation (owner-only). `email`
/// is optional (EXP-188): when set, the server mails the invite link, puts the
/// invitee on the roster as a placeholder member (EXP-630, see
/// [`InviteExtras`]) and reports the outcome via `email_delivered`.
pub fn team_invites_create(
    trpc: &TrpcClient,
    team_id: &str,
    role: TeamRole,
    email: Option<&str>,
    extras: InviteExtras<'_>,
) -> Result<InviteCreateOutput, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        team_id: &'a str,
        role: TeamRole,
        #[serde(skip_serializing_if = "Option::is_none")]
        email: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        placeholder_user_id: Option<&'a str>,
    }
    trpc.mutation(
        "teamInvites.create",
        &Input {
            team_id,
            role,
            email,
            name: extras.name.filter(|name| !name.is_empty()),
            placeholder_user_id: extras.placeholder_user_id,
        },
    )
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteAcceptOutput {
    #[serde(default)]
    pub team: Option<TeamOut>,
    #[serde(default)]
    pub already_member: Option<bool>,
    #[serde(default)]
    pub tx_id: Option<i64>,
}

/// `teamInvites.accept` — mutation. Expired/used tokens surface as
/// `ApiError::Http` with the server's message (mirror the web card states).
pub fn team_invites_accept(
    trpc: &TrpcClient,
    token: &str,
) -> Result<InviteAcceptOutput, ApiError> {
    #[derive(Serialize)]
    struct Input<'a> {
        token: &'a str,
    }
    trpc.mutation("teamInvites.accept", &Input { token })
}

/// `teamInvites.list` — query (pending invites for the Members pane).
pub fn team_invites_list(
    trpc: &TrpcClient,
    team_id: &str,
) -> Result<Vec<TeamInviteOut>, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        team_id: &'a str,
    }
    #[derive(Deserialize)]
    struct Output {
        invites: Vec<TeamInviteOut>,
    }
    let out: Output = trpc.query_with_input("teamInvites.list", &Input { team_id })?;
    Ok(out.invites)
}

/// `teamInvites.revoke` — mutation.
pub fn team_invites_revoke(trpc: &TrpcClient, id: &str) -> Result<(), ApiError> {
    #[derive(Serialize)]
    struct Input<'a> {
        id: &'a str,
    }
    #[derive(Deserialize)]
    struct Output {
        #[allow(dead_code)]
        #[serde(default)]
        ok: bool,
    }
    let _: Output = trpc.mutation("teamInvites.revoke", &Input { id })?;
    Ok(())
}

/// `teamInvites.getByToken` — public query (the §4.2 invite preview:
/// team name + role + expiry/used state).
pub fn team_invites_get_by_token(
    trpc: &TrpcClient,
    token: &str,
) -> Result<TeamInviteOut, ApiError> {
    #[derive(Serialize)]
    struct Input<'a> {
        token: &'a str,
    }
    #[derive(Deserialize)]
    struct Output {
        invite: TeamInviteOut,
    }
    let out: Output = trpc.query_with_input("teamInvites.getByToken", &Input { token })?;
    Ok(out.invite)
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
    fn create_posts_name_only_and_decodes_team() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"team":{"id":"w-1","name":"Acme","slug":"acme"},"txId":11}}}"#,
        );
        let out = teams_create(&client(&base), "Acme", None).unwrap();
        assert_eq!(out.team.slug.as_deref(), Some("acme"));
        assert_eq!(out.tx_id, Some(11));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/teams.create HTTP/1.1"));
        assert!(request.ends_with(r#"{"name":"Acme"}"#));
    }

    /// #EXP-2298: New team's copy-from rides `teams.create`.
    #[test]
    fn create_from_posts_copy_from_team_id() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"team":{"id":"w-2","name":"Beta","slug":"beta"},"txId":12,"linkedRepositories":1}}}"#,
        );
        let out = teams_create_from(&client(&base), "Beta", Some("w-1")).unwrap();
        assert_eq!(out.team.id, "w-2");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#"{"name":"Beta","copyFromTeamId":"w-1"}"#));
    }

    /// #EXP-2298: the join preview's fields decode.
    #[test]
    fn invite_preview_fields_decode() {
        let invite: TeamInviteOut = serde_json::from_str(
            r#"{"id":"i","teamName":"Acme","teamIconUrl":null,"inviterName":"Sam","memberCount":3,"members":[{"name":"Sam","image":null}]}"#,
        )
        .unwrap();
        assert_eq!(invite.inviter_name.as_deref(), Some("Sam"));
        assert_eq!(invite.member_count, Some(3));
        assert_eq!(invite.members.len(), 1);
    }

    #[test]
    fn update_serializes_yolo_mode_camel_case_and_omits_unset_fields() {
        let mut input = TeamsUpdateInput::new("w-1");
        assert_eq!(serde_json::to_string(&input).unwrap(), r#"{"teamId":"w-1"}"#);
        input.yolo_mode = Some(true);
        assert_eq!(
            serde_json::to_string(&input).unwrap(),
            r#"{"teamId":"w-1","yoloMode":true}"#
        );
        // #EXP-1710: the Merge row writes `mergeMode`.
        let mut input = TeamsUpdateInput::new("w-1");
        input.merge_mode = Some("approval".to_string());
        assert_eq!(
            serde_json::to_string(&input).unwrap(),
            r#"{"teamId":"w-1","mergeMode":"approval"}"#
        );
    }

    #[test]
    fn update_role_serializes_lowercase_and_unwraps_member() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"member":{"id":"m-1","teamId":"w-1","userId":"u-1","role":"owner"}}}}"#,
        );
        let member =
            team_members_update_role(&client(&base), "m-1", TeamRole::Owner).unwrap();
        assert_eq!(member.role.as_deref(), Some("owner"));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#"{"memberId":"m-1","role":"owner"}"#));
    }

    #[test]
    fn invites_round_trip_the_web_shapes() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"invite":{"id":"inv-1","teamId":"w-1","role":"member","expiresAt":"2026-07-10T00:00:00Z"},"token":"rawtoken123"}}}"#,
        );
        let out =
        team_invites_create(
            &client(&base),
            "w-1",
            TeamRole::Member,
            None,
            InviteExtras::default(),
        )
        .unwrap();
        assert_eq!(out.token, "rawtoken123");
        assert_eq!(out.invite.id, "inv-1");
        assert_eq!(out.email_delivered, None);
        // No email ⇒ the wire shape stays byte-identical to pre-EXP-188.
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#"{"teamId":"w-1","role":"member"}"#));

        // list is a GET query.
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"invites":[{"id":"inv-1","teamId":"w-1","role":"member"}]}}}"#,
        );
        let invites = team_invites_list(&client(&base), "w-1").unwrap();
        assert_eq!(invites.len(), 1);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("GET /api/trpc/teamInvites.list?input="));

        // getByToken carries the joined teamName for the preview card.
        let (base, _captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"invite":{"id":"inv-1","teamId":"w-1","role":"member","acceptedAt":null,"expiresAt":"2026-07-10T00:00:00Z","teamName":"Acme"}}}}"#,
        );
        let invite = team_invites_get_by_token(&client(&base), "t").unwrap();
        assert_eq!(invite.team_name.as_deref(), Some("Acme"));
    }

    #[test]
    fn invite_create_with_email_serializes_and_decodes_delivery() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"invite":{"id":"inv-2","teamId":"w-1","role":"member","email":"jo@example.com"},"token":"rawtoken456","emailDelivered":true}}}"#,
        );
        let out = team_invites_create(
            &client(&base),
            "w-1",
            TeamRole::Member,
            Some("jo@example.com"),
            InviteExtras::default(),
        )
        .unwrap();
        assert_eq!(out.email_delivered, Some(true));
        assert_eq!(out.invite.email.as_deref(), Some("jo@example.com"));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request
            .ends_with(r#"{"teamId":"w-1","role":"member","email":"jo@example.com"}"#));
    }

    /// EXP-630: a "Resend invite" carries the placeholder's id and the (possibly
    /// corrected) name beside the address, and the response names the roster row
    /// the invite belongs to.
    #[test]
    fn invite_create_sends_the_placeholder_extras_and_decodes_the_member() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"invite":{"id":"inv-3","teamId":"w-1","role":"member","email":"jo@example.com","placeholderUserId":"u-9"},"token":"rawtoken789","emailDelivered":true,"memberUserId":"u-9"}}}"#,
        );
        let out = team_invites_create(
            &client(&base),
            "w-1",
            TeamRole::Member,
            Some("jo@example.com"),
            InviteExtras {
                name: Some("Jo Miller"),
                placeholder_user_id: Some("u-9"),
            },
        )
        .unwrap();
        assert_eq!(out.member_user_id.as_deref(), Some("u-9"));
        assert_eq!(out.invite.placeholder_user_id.as_deref(), Some("u-9"));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(
            r#"{"teamId":"w-1","role":"member","email":"jo@example.com","name":"Jo Miller","placeholderUserId":"u-9"}"#
        ));

        // An EMPTY name is not a name — it must not reach the wire (the
        // server would take it as "call them ''" instead of defaulting to the
        // mailbox local part).
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"invite":{"id":"inv-4","teamId":"w-1"},"token":"t"}}}"#,
        );
        team_invites_create(
            &client(&base),
            "w-1",
            TeamRole::Member,
            Some("jo@example.com"),
            InviteExtras {
                name: Some(""),
                placeholder_user_id: None,
            },
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#"{"teamId":"w-1","role":"member","email":"jo@example.com"}"#));
    }

    #[test]
    fn accept_decodes_already_member_variant_without_tx() {
        let (base, _captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"team":{"id":"w-1","name":"Acme"},"alreadyMember":true}}}"#,
        );
        let out = team_invites_accept(&client(&base), "t").unwrap();
        assert_eq!(out.already_member, Some(true));
        assert_eq!(out.tx_id, None);
        assert_eq!(out.team.unwrap().id, "w-1");
    }
}

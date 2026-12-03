package com.exponential.app.data.api

import com.exponential.app.data.db.TeamEntity
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.Serializable

// Invite links: mint (EXP-725), preview and accept. Creating one is owner-only
// server-side.

@Serializable
data class AcceptInviteInput(val token: String)

@Serializable
data class AcceptInviteResult(
    val team: TeamEntity,
    val alreadyMember: Boolean = false,
)

@Serializable
data class GetByTokenInput(val token: String)

@Serializable
data class InvitePreview(
    val id: String,
    val teamId: String,
    val role: String,
    val acceptedAt: String? = null,
    val expiresAt: String,
    val teamName: String,
    /** #EXP-2277 (team-setup.json JOIN): the team mark, who invited, the
     *  members' avatars (first 5) and their count. Absent on an older server. */
    val teamIconUrl: String? = null,
    val inviterName: String? = null,
    val memberCount: Int? = null,
    val members: List<InviteMember> = emptyList(),
)

@Serializable
data class InviteMember(val name: String, val image: String? = null)

@Serializable
data class GetByTokenResult(val invite: InvitePreview)

// `role` always rides explicitly rather than leaning on the server default —
// the wire shape is the contract, and a member invite is what every client
// mints. The result also carries the invite row and `emailDelivered`; only the
// token is decoded here (the app never types an address into the invite).
@Serializable
data class CreateInviteInput(val teamId: String, val role: String = "member")

@Serializable
data class CreateInviteResult(val token: String)

@Serializable
data class RevokeInviteInput(val id: String)

/** EXP-630 (web `InviteMemberForm`): an invite by email = a placeholder
 *  member on the roster now + the mailed link. */
@Serializable
data class CreateEmailInviteInput(val teamId: String, val email: String, val name: String? = null)

@Serializable
data class CreateEmailInviteResult(val token: String, val emailDelivered: Boolean? = null)

@Singleton
class TeamInvitesApi @Inject constructor(private val trpc: TrpcClient) {

    /** Mint a shareable invite link token (owner-only server-side). */
    suspend fun create(accountId: String, teamId: String): String =
        trpc.mutation(
            accountId,
            path = "teamInvites.create",
            input = CreateInviteInput(teamId),
            inputSerializer = CreateInviteInput.serializer(),
            outputSerializer = CreateInviteResult.serializer(),
        ).token

    /** Owner-only: invite [email] (the placeholder member + the mail). */
    suspend fun createForEmail(accountId: String, teamId: String, email: String, name: String?): CreateEmailInviteResult =
        trpc.mutation(
            accountId,
            path = "teamInvites.create",
            input = CreateEmailInviteInput(teamId, email, name),
            inputSerializer = CreateEmailInviteInput.serializer(),
            outputSerializer = CreateEmailInviteResult.serializer(),
        )

    suspend fun accept(accountId: String, token: String): AcceptInviteResult =
        trpc.mutation(
            accountId,
            path = "teamInvites.accept",
            input = AcceptInviteInput(token),
            inputSerializer = AcceptInviteInput.serializer(),
            outputSerializer = AcceptInviteResult.serializer(),
        )

    /** Kill a pending link (owner-only server-side; EXP-630: a placeholder's
     *  row stays on the roster reading "Invite expired"). */
    suspend fun revoke(accountId: String, id: String) {
        trpc.mutation(
            accountId,
            path = "teamInvites.revoke",
            input = RevokeInviteInput(id),
            inputSerializer = RevokeInviteInput.serializer(),
            outputSerializer = OkResult.serializer(),
        )
    }

    suspend fun getByToken(accountId: String, token: String): InvitePreview =
        trpc.query(
            accountId,
            path = "teamInvites.getByToken",
            input = GetByTokenInput(token),
            inputSerializer = GetByTokenInput.serializer(),
            outputSerializer = GetByTokenResult.serializer(),
        ).invite
}

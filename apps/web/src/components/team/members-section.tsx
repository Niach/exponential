import { useEffect, useMemo, useState } from "react"
import {
  leaveTeamPrompt,
  makeMemberPrompt,
  makeOwnerPrompt,
  promptActions,
  removeMemberPrompt,
} from "@/lib/prompts"
import { Ellipsis, Trash2 } from "lucide-react"
import {
  conceptIcon,
  Pill,
  Button,
  GlassSectionHeader,
  ListRow,
  SETTINGS_LIST_CLASS,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  Prompt,
  Separator,
  UserAvatar,
} from "@exp/ui"
import { isPlanLimitError } from "@/lib/plan-limit-error"
import type { User, TeamMember } from "@/db/schema"
import { trpc } from "@/lib/trpc-client"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { TEAM_LEAVE_LANDING } from "@exp/domain-contract/team-leave"
import { invalidateBillingCache } from "@/hooks/use-billing"
import { useTeamById, useTeamInvites } from "@/hooks/use-team-data"
import { displayUserName } from "@/lib/user-display"
import { formatDate } from "@/lib/utils"
import { getRuntimeConfig } from "@/lib/runtime-config"
import { UpgradeDialog } from "@/components/upgrade-dialog"
import { InviteLinkRow, InviteMemberForm } from "./invite-member-form"
import {
  PLACEHOLDER_LABELS,
  placeholderStatuses,
  type PlaceholderStatus,
} from "@/lib/placeholder-status"

// EXP-687: leaving a team is a sign-out, removing someone is a user-minus —
// both red, both the same concepts the natives draw.
const NavSignOutIcon = conceptIcon(`nav-sign-out`)
const UiRemoveMemberIcon = conceptIcon(`ui-remove-member`)
// EXP-774: the invite glyphs are registry concepts so the IDE draws the same.
const UiMailIcon = conceptIcon(`ui-mail`)
const UiLinkIcon = conceptIcon(`ui-link`)
const OwnerIcon = conceptIcon(`ui-owner`)
const MemberIcon = conceptIcon(`ui-member`)

/** The role glyph the role pill leads with, member and invite rows alike. */
function RoleGlyph({ role }: { role: string }) {
  return role === `owner` ? (
    <OwnerIcon className="size-3" />
  ) : (
    <MemberIcon className="size-3" />
  )
}

/** Members list in JOIN order (×4): oldest membership first. */
export function membersInJoinOrder(members: TeamMember[]): TeamMember[] {
  return [...members].sort((a, b) => {
    const at = new Date(a.createdAt).getTime()
    const bt = new Date(b.createdAt).getTime()
    return at !== bt ? at - bt : a.id.localeCompare(b.id)
  })
}


export function TeamMembersSection({
  currentUserId,
  canManageMembers,
  members,
  userMap,
  teamId,
  showInvite,
}: {
  currentUserId: string | undefined
  // Owner OR instance admin (mirrors assertCanManageMembers). Gates the
  // role-change + remove-member controls; self "Leave" stays available to all.
  canManageMembers: boolean
  members: TeamMember[]
  userMap: Map<string, User>
  teamId?: string
  showInvite?: boolean
}) {
  const ownerCount = members.filter((member) => member.role === `owner`).length
  // Removal confirms first (REV-50): losing team access is instant and has
  // no undo, and the menu stacks the destructive item right under the
  // role toggles — matching every other destructive settings action.
  const [removeTarget, setRemoveTarget] = useState<{
    memberId: string
    isSelf: boolean
    displayName: string
  } | null>(null)
  const [removing, setRemoving] = useState(false)
  // "Resend invite" for a placeholder member: the shared invite form,
  // prefilled and editable, bound to that member's row. EXP-1076: an
  // `unsent` row (an import seat nobody ever asked to join) sends a FIRST
  // invite, so the item, the title and the copy all branch on the status.
  const [resendTarget, setResendTarget] = useState<{
    userId: string
    name: string
    email: string
    displayName: string
    status: PlaceholderStatus
  } | null>(null)
  const invites = useTeamInvites(teamId)
  const team = useTeamById(teamId)
  const placeholders = useMemo(() => placeholderStatuses(invites), [invites])

  // EXP-1215: a role change confirms with the fixture prompt (make-owner /
  // make-member), the way iOS and Android do.
  const [roleTarget, setRoleTarget] = useState<{
    memberId: string
    role: `owner` | `member`
    displayName: string
  } | null>(null)
  const [updatingRole, setUpdatingRole] = useState(false)

  const handleUpdateRole = async () => {
    if (!roleTarget) return
    setUpdatingRole(true)
    try {
      await trpc.teamMembers.updateRole.mutate({
        memberId: roleTarget.memberId,
        role: roleTarget.role,
      })
      setRoleTarget(null)
    } finally {
      setUpdatingRole(false)
    }
  }

  const roleCopy =
    roleTarget?.role === `owner`
      ? makeOwnerPrompt(roleTarget.displayName)
      : makeMemberPrompt(roleTarget?.displayName ?? ``)

  const handleRemove = async () => {
    if (!removeTarget) return
    setRemoving(true)
    try {
      await trpc.teamMembers.remove.mutate({ memberId: removeTarget.memberId })
      invalidateBillingCache()
      // Leaving the team you're looking at changes every shape's where
      // clause and drops your read access — hard-navigate home so all Electric
      // collections restart cleanly (#FEED-328, team-leave.json `landing.web`).
      if (removeTarget.isSelf) {
        window.location.assign(TEAM_LEAVE_LANDING.web)
        return
      }
      setRemoveTarget(null)
    } finally {
      setRemoving(false)
    }
  }

  const removeCopy = removeTarget?.isSelf
    ? leaveTeamPrompt(team?.name ?? `this team`)
    : removeMemberPrompt(removeTarget?.displayName ?? ``)

  return (
    <div>
      <GlassSectionHeader label="Members" />
      <div className="space-y-4">
        <div className={SETTINGS_LIST_CLASS}>
          {membersInJoinOrder(members).map((member) => {
            const isSelf = member.userId === currentUserId
            const user = userMap.get(member.userId)
            const displayName = displayUserName(user, member.userId)
            const placeholder = placeholders.get(member.userId)

            return (
              <ListRow
                key={member.id}
                className="justify-between gap-3 px-3 py-2"
              >
                <div className="flex min-w-0 items-center gap-3">
                  <UserAvatar
                    size={32}
                    className="shrink-0"
                    user={{
                      id: member.userId,
                      name: displayName,
                      image: user?.image,
                    }}
                  />
                  <div className="min-w-0">
                    {/* EXP-1554: the chips WRAP under the name on a phone
                        rather than squeezing it to 'Han…'. */}
                    <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
                      <span className="min-w-0 truncate text-sm font-medium">
                        {displayName}
                        {isSelf && (
                          <span className="text-muted-foreground"> (you)</span>
                        )}
                      </span>
                      <Pill leading={<RoleGlyph role={member.role} />}>
                        {member.role}
                      </Pill>
                      {placeholder && (
                        <Pill
                          leading={<UiMailIcon className="size-3" />}
                          className="text-muted-foreground"
                        >
                          {PLACEHOLDER_LABELS[placeholder]}
                        </Pill>
                      )}
                    </div>
                    {user?.email && user.email !== displayName && (
                      <div className="truncate text-xs text-muted-foreground">
                        {user.email}
                      </div>
                    )}
                  </div>
                </div>

                {(canManageMembers || isSelf) &&
                  !(isSelf && member.role === `owner` && ownerCount <= 1) && (
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          variant="ghost"
                          size="icon-sm"
                          aria-label={`Member actions for ${displayName}`}
                        >
                          <Ellipsis />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        {canManageMembers && !isSelf && (
                          <>
                            {placeholder && (
                              <DropdownMenuItem
                                onClick={() =>
                                  setResendTarget({
                                    userId: member.userId,
                                    name: user?.name ?? ``,
                                    email: user?.email ?? ``,
                                    displayName,
                                    status: placeholder,
                                  })
                                }
                              >
                                <UiMailIcon className="mr-2 h-4 w-4" />
                                {placeholder === `unsent`
                                  ? `Send invite`
                                  : `Resend invite`}
                              </DropdownMenuItem>
                            )}
                            {member.role !== `owner` && (
                              <DropdownMenuItem
                                onClick={() =>
                                  setRoleTarget({
                                    memberId: member.id,
                                    role: `owner`,
                                    displayName,
                                  })
                                }
                              >
                                <OwnerIcon className="mr-2 h-4 w-4" />
                                Make owner
                              </DropdownMenuItem>
                            )}
                            {member.role !== `member` && (
                              <DropdownMenuItem
                                onClick={() =>
                                  setRoleTarget({
                                    memberId: member.id,
                                    role: `member`,
                                    displayName,
                                  })
                                }
                              >
                                <MemberIcon className="mr-2 h-4 w-4" />
                                Make member
                              </DropdownMenuItem>
                            )}
                          </>
                        )}
                        {isSelf ? (
                          <DropdownMenuItem
                            onClick={() =>
                              setRemoveTarget({
                                memberId: member.id,
                                isSelf: true,
                                displayName,
                              })
                            }
                            variant="destructive"
                          >
                            <NavSignOutIcon className="mr-2 h-4 w-4" />
                            Leave team
                          </DropdownMenuItem>
                        ) : (
                          canManageMembers && (
                            <DropdownMenuItem
                              onClick={() =>
                                setRemoveTarget({
                                  memberId: member.id,
                                  isSelf: false,
                                  displayName,
                                })
                              }
                              variant="destructive"
                            >
                              <UiRemoveMemberIcon className="mr-2 h-4 w-4" />
                              Remove member
                            </DropdownMenuItem>
                          )
                        )}
                      </DropdownMenuContent>
                    </DropdownMenu>
                  )}
              </ListRow>
            )
          })}
        </div>

        {showInvite && teamId && (
          <>
            <Separator />
            <InviteControls teamId={teamId} />
          </>
        )}
      </div>

      <Dialog
        open={resendTarget !== null}
        onOpenChange={(open) => {
          if (!open) setResendTarget(null)
        }}
      >
        <DialogContent className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>
              {resendTarget?.status === `unsent`
                ? `Send invite`
                : `Resend invite`}
            </DialogTitle>
            <DialogDescription>
              {resendTarget?.status === `unsent`
                ? `${resendTarget.displayName} is on the team but has never been invited. Send them a link.`
                : `${resendTarget?.name} is on the team but has not joined yet. Send a fresh link — fix the address first if it was wrong.`}
            </DialogDescription>
          </DialogHeader>
          {resendTarget && teamId && (
            <InviteMemberForm
              teamId={teamId}
              defaultName={resendTarget.name}
              defaultEmail={resendTarget.email}
              placeholderUserId={resendTarget.userId}
              layout="stack"
              autoFocus="email"
              onInvited={(invited) => {
                if (invited.emailDelivered) setResendTarget(null)
              }}
            />
          )}
        </DialogContent>
      </Dialog>

      <Prompt
        open={removeTarget !== null}
        onOpenChange={(open) => {
          if (!open) setRemoveTarget(null)
        }}
        busy={removing}
        title={removeCopy.title}
        body={removeCopy.body}
        actions={promptActions(removeCopy, {
          [removeTarget?.isSelf ? `leave` : `remove`]: {
            busy: removing,
            onSelect: handleRemove,
          },
        })}
      />

      <Prompt
        open={roleTarget !== null}
        onOpenChange={(open) => {
          if (!open) setRoleTarget(null)
        }}
        busy={updatingRole}
        data-testid="member-role-confirm"
        title={roleCopy.title}
        body={roleCopy.body}
        actions={promptActions(roleCopy, {
          [roleTarget?.role === `owner` ? `make-owner` : `make-member`]: {
            busy: updatingRole,
            onSelect: handleUpdateRole,
          },
        })}
      />
    </div>
  )
}

/** "Expires Mon D" — the short date every client prints on invite rows. */
export function inviteExpiryLabel(expiresAt: Date | string): string {
  return `Expires ${formatDate(new Date(expiresAt))}`
}

function InviteControls({ teamId }: { teamId: string }) {
  const [generating, setGenerating] = useState(false)
  const [inviteUrl, setInviteUrl] = useState<string | null>(null)
  const [upgradeOpen, setUpgradeOpen] = useState(false)
  const [productIds, setProductIds] = useState<{
    team: string | null
    teamYearly: string | null
  }>({ team: null, teamYearly: null })
  const now = Date.now()
  // Pending = unaccepted AND unexpired (an expired placeholder invite is a
  // marker on the member row above, not a pending link). EXP-1076: an
  // `unsent` import seat is minted ALREADY expired, so this same test keeps
  // rows nobody was ever sent out of the list.
  const invites = useTeamInvites(teamId).filter(
    (invite) => !invite.acceptedAt && new Date(invite.expiresAt).getTime() > now
  )

  useEffect(() => {
    void getRuntimeConfig().then((config) => {
      setProductIds({
        team: config.creemTeamProductId,
        teamYearly: config.creemTeamYearlyProductId,
      })
    })
  }, [])

  const handleGenerate = async () => {
    setGenerating(true)

    try {
      const { token } = await trpc.teamInvites.create.mutate(
        { teamId },
        // The plan-limit (PRECONDITION_FAILED) case opens the upgrade dialog;
        // the global mutation-error toast would be redundant noise on top of it.
        SKIP_ERROR_TOAST
      )

      setInviteUrl(`${window.location.origin}/invite/${token}`)
    } catch (err) {
      if (isPlanLimitError(err)) {
        setUpgradeOpen(true)
      } else {
        failedAction(`create`, `the invite link`, err)
      }
    } finally {
      setGenerating(false)
    }
  }

  const handleRevoke = async (id: string) => {
    await trpc.teamInvites.revoke.mutate({ id })
  }

  return (
    <div className="space-y-4">
      <div>
        <GlassSectionHeader label="Invite members" />
        {/* FEED-108: Send invite · Add without inviting (a placeholder member
            with no link: assignable now, no mail, no seat). */}
        <InviteMemberForm teamId={teamId} allowAddWithoutInvite />
      </div>

      {inviteUrl && <InviteLinkRow url={inviteUrl} />}

      <Button
        variant="outline"
        onClick={handleGenerate}
        pending={generating}
      >
        <UiLinkIcon className="mr-2 h-4 w-4" />
        Generate invite link
      </Button>

      {invites.length > 0 && (
        <div className="pt-2">
          <GlassSectionHeader label="Pending invites" />
          <div className={SETTINGS_LIST_CLASS}>
            {invites.map((invite) => (
              <ListRow
                key={invite.id}
                className="justify-between px-3 py-2 text-sm"
              >
                {/* ×4 anatomy: email or "Link invite" · role pill ·
                    "Expires Mon D"; a link invite wears the link glyph. */}
                <div className="flex min-w-0 items-center gap-3">
                  {invite.email ? (
                    <UiMailIcon className="size-4 shrink-0 text-muted-foreground" />
                  ) : (
                    <UiLinkIcon className="size-4 shrink-0 text-muted-foreground" />
                  )}
                  {/* EXP-698: a link invite carries no address, and an empty
                      slot collapsed the row so the chips of a mixed list never
                      lined up. It says what it is instead. */}
                  {invite.email ? (
                    <span className="min-w-0 truncate font-medium">
                      {invite.email}
                    </span>
                  ) : (
                    <span className="min-w-0 truncate text-muted-foreground">
                      Link invite
                    </span>
                  )}
                  <Pill leading={<RoleGlyph role={invite.role} />}>
                    {invite.role}
                  </Pill>
                  <span className="shrink-0 text-muted-foreground">
                    {inviteExpiryLabel(invite.expiresAt)}
                  </span>
                </div>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  onClick={() => handleRevoke(invite.id)}
                  aria-label={`Revoke invite ${invite.id}`}
                >
                  <Trash2 />
                </Button>
              </ListRow>
            ))}
          </div>
        </div>
      )}

      <UpgradeDialog
        open={upgradeOpen}
        onOpenChange={setUpgradeOpen}
        title="Out of seats"
        description="Everyone on your plan's seats is already in this team. Add seats to invite more teammates."
        teamProductId={productIds.team}
        teamYearlyProductId={productIds.teamYearly}
        teamId={teamId}
      />
    </div>
  )
}

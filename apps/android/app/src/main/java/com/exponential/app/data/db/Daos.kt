package com.exponential.app.data.db

import androidx.room.Dao
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.Query
import androidx.room.RoomDatabase
import androidx.room.Transaction
import com.exponential.app.data.sealed.SealedContent
import com.exponential.app.data.sealed.SealedKeys
import com.exponential.app.data.sealed.TreeKeys
import com.exponential.app.domain.SessionTree
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map

@Dao
interface TeamDao {
    @Query("SELECT * FROM teams ORDER BY name")
    fun observeAll(): Flow<List<TeamEntity>>

    @Query("SELECT * FROM teams WHERE id = :id LIMIT 1")
    fun observeById(id: String): Flow<TeamEntity?>

    @Query("SELECT * FROM teams WHERE slug = :slug LIMIT 1")
    fun observeBySlug(slug: String): Flow<TeamEntity?>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: TeamEntity)

    @Query("DELETE FROM teams WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM teams")
    suspend fun clear()
}

/** When the viewer last did something in a team (scope-picker.json `activity`). */
data class TeamActivity(val teamId: String, val at: String)

@Dao
interface BoardDao {
    // deleted_at IS NULL everywhere: trashed boards leave the shape as delete
    // messages, but filter defensively so a stale pre-trash row never resurfaces.
    @Query("SELECT * FROM boards WHERE deleted_at IS NULL ORDER BY sort_order, id")
    fun observeAll(): Flow<List<BoardEntity>>

    @Query("SELECT * FROM boards WHERE team_id = :teamId AND deleted_at IS NULL ORDER BY sort_order, id")
    fun observeByTeam(teamId: String): Flow<List<BoardEntity>>

    @Query("SELECT * FROM boards WHERE team_id = :teamId AND slug = :slug AND deleted_at IS NULL LIMIT 1")
    fun observeBySlug(teamId: String, slug: String): Flow<BoardEntity?>

    @Query("SELECT * FROM boards WHERE id = :id AND deleted_at IS NULL LIMIT 1")
    suspend fun getActiveById(id: String): BoardEntity?

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: BoardEntity)

    @Query("DELETE FROM boards WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM boards")
    suspend fun clear()
}

@Dao
abstract class IssueDao(private val db: RoomDatabase) {
    // #EXP-2249 (scope-picker.json `activity`): the viewer's own issues per team.
    @Query(
        "SELECT boards.team_id AS teamId, MAX(issues.created_at) AS at FROM issues INNER JOIN boards ON boards.id = issues.board_id " +
            "WHERE issues.creator_id = :me GROUP BY boards.team_id",
    )
    abstract suspend fun activityByTeam(me: String): List<TeamActivity>

    // #EXP-2249: a new issue's next identifier (the highest synced number).
    @Query("SELECT MAX(number) FROM issues WHERE board_id = :boardId")
    abstract fun observeMaxNumber(boardId: String): Flow<Int?>

    // EXP-1459: `#IDENT` refs of a sealed text → issue ids (`refIssueIds`), case-insensitive.
    @Query("SELECT * FROM issues WHERE upper(identifier) IN (:identifiers)")
    abstract suspend fun byIdentifiers(identifiers: List<String>): List<IssueEntity>

    @Query("SELECT $ISSUE_BRIEF_COLUMNS FROM issues WHERE board_id = :boardId ORDER BY sort_order, created_at")
    protected abstract fun briefByBoard(boardId: String): Flow<List<IssueEntity>>

    /** One board's issues, brief: the instances [observeAllBrief] hands out (#EXP-2909). */
    fun observeByBoard(boardId: String): Flow<List<IssueEntity>> = briefByBoard(boardId).sharingBriefRows()

    // All issues (used by the inbox to resolve titles + the "needs review" list).
    @Query("SELECT * FROM issues")
    abstract suspend fun all(): List<IssueEntity>

    // #ERR-23: ONE live copy per database, however many readers, re-read at
    // most once a second however fast the sync writes (SharedReads.kt).
    // #ERR-45: an unchanged row keeps its instance across re-reads.
    // #ERR-53: read in pages by id, unchanged rows as the instances already held.
    // rowid = the order `SELECT * FROM issues` (all) has always returned.
    @Query("SELECT id FROM issues ORDER BY rowid")
    abstract suspend fun allIds(): List<String>

    @Query("SELECT * FROM issues WHERE id IN (:ids)")
    abstract suspend fun pageByIds(ids: List<String>): List<IssueEntity>

    private val sharedAll by lazy { db.wholeTableRows<IssueEntity>("issues", { it.id }, { allIds() }) { pageByIds(it) } }
    fun observeAll(): Flow<List<IssueEntity>> = sharedAll

    // #EXP-2793 (ANDROID-45): [pageByIds] with each description cut to its
    // first DESCRIPTION_BRIEF_CHARS characters (SQLite substr counts characters).
    @Query("SELECT $ISSUE_BRIEF_COLUMNS FROM issues WHERE id IN (:ids)")
    abstract suspend fun briefPageByIds(ids: List<String>): List<IssueEntity>

    // #EXP-2909: one cache for every brief read (the whole table, a board, my
    // issues): the same row is one instance whichever read a screen holds.
    private val briefRows = CanonicalRows<IssueEntity> { it.id }
    private val sharedBrief by lazy { db.pagedTableRows("issues", briefRows, { allIds() }) { briefPageByIds(it) }.sharedRead() }

    private fun Flow<List<IssueEntity>>.sharingBriefRows(): Flow<List<IssueEntity>> =
        map { briefRows.canonical(it) }.flowOn(Dispatchers.Default)

    /**
     * #EXP-2793 (ANDROID-45): every issue, each description cut to its first
     * [DESCRIPTION_BRIEF_CHARS] characters, for the app-wide readers that
     * never show a description (titles, badges, the system search index) or
     * only rank on it (the `#` menu, issue-search.json; a hit deeper in a
     * body comes from the server's `issues.search` pass). The whole table
     * with its descriptions (23 MB on the ANDROID-45 rig) stayed reachable
     * from the Chats list and every chat for that ranking alone. Read only:
     * never write one of these rows back.
     * #EXP-2909: also every screen that stays on the back stack under a chat
     * (the issue page, the board list, My Issues, the composers): one still on
     * [observeAll] keeps a second copy of the table, with whole descriptions.
     */
    fun observeAllBrief(): Flow<List<IssueEntity>> = sharedBrief

    // A chat's linked issues (a session card's title), by id.
    @Query("SELECT * FROM issues WHERE id IN (:ids)")
    abstract fun observeByIds(ids: List<String>): Flow<List<IssueEntity>>

    // A team's issue identifiers over its live boards (the `#IDENT` text links).
    // #ERR-53: identifiers only: the text links need nothing else, and the
    // whole rows were a second copy of every description the team has.
    @Query(
        "SELECT issues.identifier FROM issues INNER JOIN boards ON boards.id = issues.board_id " +
            "WHERE boards.team_id = :teamId AND boards.deleted_at IS NULL",
    )
    abstract fun observeIdentifiersByTeam(teamId: String): Flow<List<String>>

    // Cross-board "My Issues" view (masterplan §5a): everything assigned to me.
    @Query("SELECT $ISSUE_BRIEF_COLUMNS FROM issues WHERE assignee_id = :userId ORDER BY sort_order, created_at")
    protected abstract fun briefByAssignee(userId: String): Flow<List<IssueEntity>>

    /** Everything assigned to [userId], brief (as [observeByBoard]). */
    fun observeByAssignee(userId: String): Flow<List<IssueEntity>> = briefByAssignee(userId).sharingBriefRows()

    // #EXP-2973: a team's first issue (Getting started's work row).
    @Query(
        "SELECT i.* FROM issues i JOIN boards b ON b.id = i.board_id " +
            "WHERE b.team_id = :teamId AND b.deleted_at IS NULL ORDER BY i.created_at, i.id LIMIT 1"
    )
    abstract fun observeFirstByTeam(teamId: String): Flow<IssueEntity?>

    // VAPP-119: a team's issues (through their boards), the app host's `exp:issues`.
    @Query("SELECT i.* FROM issues i JOIN boards b ON b.id = i.board_id WHERE b.team_id = :teamId")
    abstract fun observeByTeamForApps(teamId: String): Flow<List<IssueEntity>>

    @Query("SELECT * FROM issues WHERE id IN (:ids)")
    abstract suspend fun byIds(ids: List<String>): List<IssueEntity>

    @Query("SELECT * FROM issues WHERE id = :id LIMIT 1")
    abstract fun observeById(id: String): Flow<IssueEntity?>

    // EXP-1231: the issue created from a draft (`issues.draft_id`), the open
    // draft page's proof it was created elsewhere.
    @Query("SELECT * FROM issues WHERE draft_id = :draftId LIMIT 1")
    abstract fun observeByDraftId(draftId: String): Flow<IssueEntity?>

    // Existence probe for the push-tap fallback's fill-a-hole guard (EXP-264);
    // suspend so it can run inside the same withTransaction as the insert.
    @Query("SELECT EXISTS(SELECT 1 FROM issues WHERE id = :id)")
    abstract suspend fun exists(id: String): Boolean

    // App-link resolution (EXP-92): team (its id, the link's slug resolved
    // by `linkTeamId`, #EXP-2516) + identifier → issue id.
    // Deliberately no board-slug predicate (identifiers are
    // team-unique; the board slug in an old link goes stale when an
    // issue moves — the web route also keys on the identifier alone).
    @Query(
        "SELECT i.id FROM issues i JOIN boards p ON p.id = i.board_id " +
            "WHERE upper(i.identifier) = upper(:identifier) AND p.team_id = :teamId LIMIT 1"
    )
    abstract suspend fun findIdByTeamRef(teamId: String, identifier: String): String?

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    abstract suspend fun upsert(item: IssueEntity)

    @Query("DELETE FROM issues WHERE id = :id")
    abstract suspend fun deleteById(id: String)

    @Query("DELETE FROM issues")
    abstract suspend fun clear()
}

@Dao
interface LabelDao {
    @Query("SELECT * FROM labels WHERE team_id = :teamId ORDER BY sort_order, name")
    fun observeByTeam(teamId: String): Flow<List<LabelEntity>>

    // Cross-team list for the "My Issues" rows (labels span boards there).
    @Query("SELECT * FROM labels ORDER BY sort_order, name")
    fun observeAll(): Flow<List<LabelEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: LabelEntity)

    @Query("DELETE FROM labels WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM labels")
    suspend fun clear()
}

@Dao
interface IssueStatusDao {
    // Canonical ORDERING is IssueStatusResolver.teamStatuses (category display
    // order first); this query only needs a stable, deterministic feed.
    @Query("SELECT * FROM issue_statuses WHERE team_id = :teamId ORDER BY sort_order, created_at, id")
    fun observeByTeam(teamId: String): Flow<List<IssueStatusEntity>>

    // Account-wide (EXP-878): the drafts list spans every team, so it resolves
    // each row's status against ITS team's rows rather than the active team's.
    @Query("SELECT * FROM issue_statuses ORDER BY sort_order, created_at, id")
    fun observeAll(): Flow<List<IssueStatusEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: IssueStatusEntity)

    @Query("DELETE FROM issue_statuses WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM issue_statuses")
    suspend fun clear()
}

@Dao
interface IssueLabelDao {
    @Query("SELECT * FROM issue_labels WHERE issue_id = :issueId")
    fun observeByIssue(issueId: String): Flow<List<IssueLabelEntity>>

    @Query("SELECT * FROM issue_labels WHERE team_id = :teamId")
    fun observeByTeam(teamId: String): Flow<List<IssueLabelEntity>>

    @Query("SELECT * FROM issue_labels")
    fun observeAllJoins(): Flow<List<IssueLabelEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: IssueLabelEntity)

    @Query("DELETE FROM issue_labels WHERE issue_id = :issueId AND label_id = :labelId")
    suspend fun delete(issueId: String, labelId: String)

    @Query("DELETE FROM issue_labels")
    suspend fun clear()
}

@Dao
interface IssueRelationDao {
    // BOTH sides of the edge (EXP-736): the shape syncs rows scoped by their
    // SOURCE issue, so an issue that is only the TARGET of a relation still
    // has to find it. The screen resolves the other issue and drops rows
    // whose counterpart hasn't synced.
    @Query("SELECT * FROM issue_relations WHERE issue_id = :issueId OR related_issue_id = :issueId")
    fun observeForIssue(issueId: String): Flow<List<IssueRelationEntity>>

    // EXP-897: every synced edge — the Work screen's stack/batch badge
    // resolves blockers across issues, not for one at a time.
    @Query("SELECT * FROM issue_relations")
    fun observeAll(): Flow<List<IssueRelationEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: IssueRelationEntity)

    @Query("DELETE FROM issue_relations WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM issue_relations")
    suspend fun clear()
}

@Dao
interface UserDao {
    @Query("SELECT * FROM users ORDER BY name, email")
    fun observeAll(): Flow<List<UserEntity>>

    // EXP-1459: `@email` mentions → user ids (`mentionUserIds`), case-insensitive.
    @Query("SELECT * FROM users WHERE lower(email) IN (:emails)")
    suspend fun byEmails(emails: List<String>): List<UserEntity>

    // EXP-487: the team's member users — assignee pickers + @-mention
    // vocabulary. The users table is account-wide (cross-team author
    // display), so scoping happens here via the team_members join.
    @Query(
        "SELECT u.* FROM users u JOIN team_members m ON m.user_id = u.id " +
            "WHERE m.team_id = :teamId ORDER BY u.name, u.email"
    )
    fun observeByTeam(teamId: String): Flow<List<UserEntity>>

    // #EXP-2079 (agent-settings.json `assistant.chatTeams`): the members of
    // the chat teams, one row per person, [observeByTeam]'s order.
    @Query(
        "SELECT DISTINCT u.* FROM users u JOIN team_members m ON m.user_id = u.id " +
            "WHERE m.team_id IN (:teamIds) ORDER BY u.name, u.email"
    )
    fun observeByTeams(teamIds: List<String>): Flow<List<UserEntity>>

    @Query("SELECT * FROM users WHERE id = :id LIMIT 1")
    fun observeById(id: String): Flow<UserEntity?>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: UserEntity)

    @Query("DELETE FROM users WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM users")
    suspend fun clear()
}

@Dao
interface TeamMemberDao {
    // EXP-1267 ×4: join order (`membersInJoinOrder` re-sorts across the mixed
    // Postgres-text/ISO stamp forms; this keeps the DB emission stable).
    @Query("SELECT * FROM team_members WHERE team_id = :teamId ORDER BY created_at, id")
    fun observeByTeam(teamId: String): Flow<List<TeamMemberEntity>>

    // #EXP-2097: one person's rows across the synced teams (a member card's
    // role reads the chat teams, never the session's).
    @Query("SELECT * FROM team_members WHERE user_id = :userId ORDER BY created_at, id")
    fun observeByUser(userId: String): Flow<List<TeamMemberEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: TeamMemberEntity)

    @Query("DELETE FROM team_members WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM team_members")
    suspend fun clear()
}

@Dao
interface CommentDao {
    @Query("SELECT * FROM comments WHERE issue_id = :issueId ORDER BY created_at ASC")
    fun observeByIssue(issueId: String): Flow<List<CommentEntity>>

    // VAPP-119: a team's comments, the app host's `exp:comments`.
    @Query("SELECT * FROM comments WHERE team_id = :teamId")
    fun observeByTeam(teamId: String): Flow<List<CommentEntity>>

    /** EXP-920: the one row an entity preview names. */
    @Query("SELECT * FROM comments WHERE id = :id")
    fun observeById(id: String): Flow<CommentEntity?>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: CommentEntity)

    @Query("DELETE FROM comments WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM comments")
    suspend fun clear()
}

// #EXP-1832: the caller's sidebar layout (the shape is `user_id = me`), read
// per team + section by the phone's read-only folders.
@Dao
interface SidebarLayoutDao {
    @Query("SELECT * FROM sidebar_layout WHERE team_id = :teamId AND section = :section")
    fun observe(teamId: String, section: String): Flow<List<SidebarLayoutEntity>>

    @Query("SELECT * FROM sidebar_layout WHERE section = :section")
    fun observeSection(section: String): Flow<List<SidebarLayoutEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: SidebarLayoutEntity)

    @Query("DELETE FROM sidebar_layout WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM sidebar_layout")
    suspend fun clear()
}

// EXP-878: the caller's unsent issue drafts. The per-account DB
// only ever holds the signed-in user's rows (the shape is `user_id = me`), so
// there is no user filter — and the list is account-wide (every team), because
// a draft is personal, not board state.
@Dao
interface IssueDraftDao {
    @Query("SELECT * FROM issue_drafts ORDER BY updated_at DESC, created_at DESC")
    fun observeAll(): Flow<List<IssueDraftEntity>>

    @Query("SELECT * FROM issue_drafts WHERE id = :id LIMIT 1")
    fun observeById(id: String): Flow<IssueDraftEntity?>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: IssueDraftEntity)

    @Query("DELETE FROM issue_drafts WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM issue_drafts")
    suspend fun clear()
}

// #FEED-219: the caller's composer drafts (the shape is `user_id = me`), one
// per target key; a composer reads only its own key.
@Dao
interface ComposerDraftDao {
    @Query("SELECT * FROM composer_drafts WHERE `key` = :key ORDER BY updated_at DESC LIMIT 1")
    fun observeByKey(key: String): Flow<ComposerDraftEntity?>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: ComposerDraftEntity)

    @Query("DELETE FROM composer_drafts WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM composer_drafts WHERE `key` = :key")
    suspend fun deleteByKey(key: String)

    /** #EXP-2696: the newest row whose key starts with [prefix] (an old `newChat:` draft). */
    @Query("SELECT * FROM composer_drafts WHERE `key` LIKE :prefix || '%' ORDER BY updated_at DESC LIMIT 1")
    suspend fun latestWithPrefix(prefix: String): ComposerDraftEntity?

    @Query("DELETE FROM composer_drafts")
    suspend fun clear()
}

// EXP-1291: the session tree. Roots (`parent_id IS NULL`) are
// chats (`kind = thread`) and team agents (`kind = agent`); every session
// of one tree shares `root_id`.
/** #EXP-2161: a session's columns [com.exponential.app.data.sealed.sightOfRoot] reads. */
data class RootFacts(
    val id: String,
    @androidx.room.ColumnInfo(name = "parent_id") val parentId: String?,
    @androidx.room.ColumnInfo(name = "user_id") val userId: String?,
    @androidx.room.ColumnInfo(name = "agent_id") val agentId: String?,
)

@Dao
abstract class SessionDao(private val db: RoomDatabase) {
    // #EXP-2249 (scope-picker.json `activity`): the viewer's own sessions per team.
    @Query("SELECT team_id AS teamId, MAX(updated_at) AS at FROM sessions WHERE user_id = :me GROUP BY team_id")
    abstract suspend fun activityByTeam(me: String): List<TeamActivity>

    @Query("SELECT * FROM sessions WHERE id = :id LIMIT 1")
    abstract fun rawObserveById(id: String): Flow<SessionEntity?>
    fun observeById(id: String): Flow<SessionEntity?> =
        rawObserveById(id).openedWith { row, keys -> row?.let { canonicalOpened.canonical(SealedContent.session(it, keys)) } }

    // RAW (sealed as synced): writers and link resolution, never a screen.
    @Query("SELECT * FROM sessions WHERE id = :id LIMIT 1")
    abstract suspend fun getById(id: String): SessionEntity?

    // #EXP-2746: the live sessions a phone runner runs (its pickup's input).
    @Query("SELECT * FROM sessions WHERE device_id = :deviceId AND cli = :cli AND status != 'ended' ORDER BY created_at, id")
    abstract fun observeOnDevice(deviceId: String, cli: String): Flow<List<SessionEntity>>

    // #EDE-114 (chat-store.json `catchUp`): the chats the catch-up walks, every
    // session on a device, without its title or digest.
    @Query("SELECT id, root_id, device_id, updated_at, busy FROM sessions WHERE device_id != ''")
    abstract suspend fun catchUpRows(): List<CatchUpRow>

    // #EDE-114: changes whenever one of those rows does (a pass runs then).
    @Query("SELECT COUNT(*) || '|' || IFNULL(MAX(updated_at), '') || '|' || IFNULL(GROUP_CONCAT(device_id), '') FROM sessions WHERE device_id != ''")
    abstract fun observeCatchUpStamp(): Flow<String?>

    // EXP-1459: the caller's conversation root with an agent / app (raw).
    // #EXP-1990: an agent's chat goes through [agentChat] (its group chat
    // first); this is only the no-group-chat half of that rule.
    @Query("SELECT * FROM sessions WHERE parent_id IS NULL AND agent_id = :agentId AND user_id = :userId ORDER BY created_at DESC LIMIT 1")
    abstract suspend fun agentConversation(agentId: String, userId: String): SessionEntity?

    @Query("SELECT * FROM sessions WHERE parent_id IS NULL AND app_id = :appId AND user_id = :userId ORDER BY created_at DESC LIMIT 1")
    abstract suspend fun appConversation(appId: String, userId: String): SessionEntity?

    // Every visible session (the Chats list derives groups per tree off it).
    // EXP-1635: the newest chats of every team (the sharing shortcuts): roots that are
    // neither an agent's conversation nor an app's editor nor encrypted, unarchived.
    @Query(
        """SELECT * FROM sessions WHERE parent_id IS NULL
        AND agent_id IS NULL AND app_id IS NULL AND seal_public_key IS NULL AND sealed_title IS NULL
        AND id NOT IN (SELECT session_id FROM session_reads WHERE archived_at IS NOT NULL)
        ORDER BY updated_at DESC LIMIT :limit""",
    )
    abstract fun observeRecentChats(limit: Int): Flow<List<SessionEntity>>

    // #EXP-1830 (app-shortcuts.json): the long-press chat entries' candidates:
    // every team's newest roots that are a plain chat or the viewer's OWN agent
    // conversation (never an app's editor, never archived). Encrypted plain
    // chats are filtered by the model (an agent conversation's entry reads the agent's name).
    @Query(
        """SELECT * FROM sessions WHERE parent_id IS NULL AND app_id IS NULL
        AND (agent_id IS NULL OR user_id = :me)
        AND id NOT IN (SELECT session_id FROM session_reads WHERE archived_at IS NOT NULL)
        ORDER BY updated_at DESC LIMIT :limit""",
    )
    abstract fun observeShortcutChats(me: String, limit: Int): Flow<List<SessionEntity>>

    // #EXP-1642 (system-search.json): every team's newest plain chats, the same
    // filter (never an agent's conversation, an app's editor or an encrypted chat).
    @Query(
        """SELECT * FROM sessions WHERE parent_id IS NULL
        AND agent_id IS NULL AND app_id IS NULL AND seal_public_key IS NULL AND sealed_title IS NULL
        AND id NOT IN (SELECT session_id FROM session_reads WHERE archived_at IS NOT NULL)
        ORDER BY updated_at DESC LIMIT :limit""",
    )
    abstract fun observeSearchableChats(limit: Int): Flow<List<SessionEntity>>

    @Query("SELECT * FROM sessions ORDER BY created_at, id")
    abstract suspend fun all(): List<SessionEntity>

    // #ERR-23: ONE live, opened copy per database, however many readers, re-read
    // at most once a second however fast the sync writes (SharedReads.kt): the
    // Chats list, the widgets, an agent's chat, the apps host each held their
    // own whole table and re-read it on every synced write.
    // #ERR-53: in pages by id, every unchanged row as the instance already
    // held: a re-read used to be a fresh copy of every digest, about once a
    // second while agents run, and the Chats caches pinned older ones.
    @Query("SELECT id FROM sessions ORDER BY created_at, id")
    abstract suspend fun allIds(): List<String>

    @Query("SELECT * FROM sessions WHERE id IN (:ids)")
    abstract suspend fun pageByIds(ids: List<String>): List<SessionEntity>

    // #ERR-53 (ANDROID-45): opened PAGE BY PAGE and canonicalized as opened
    // rows. Opening the whole read afterwards ([openedSessions]) kept the
    // synced copy of every sealed digest beside the opened one (the combine
    // with the keys holds its latest input), and the raw rows' reuse died
    // with them (nothing else held them): a sealed account re-read and kept
    // its whole table twice, the chat-open OOM of 0.14.180.
    // #EXP-2901: ONE cache of opened rows for every read of this database
    // (the whole table, a tree, rows by id, one row): a chat's tree, its
    // linked sessions and the Chats list point at the same opened row and
    // digest. Digest-less reads ([observeTreeNoDigest]) have their own (a
    // row without its digest is never equal to the row with it).
    private val canonicalOpened = CanonicalRows<SessionEntity> { it.id }
    private val canonicalNoDigest = CanonicalRows<SessionEntity> { it.id }
    private val sharedAll by lazy {
        SealedKeys.keys.flatMapLatest { keys ->
            db.pagedTableRows("sessions", canonicalOpened, { allIds() }) { ids -> pageByIds(ids).map { SealedContent.session(it, keys) } }
        }.flowOn(Dispatchers.Default).sharedRead()
    }
    fun observeAll(): Flow<List<SessionEntity>> = sharedAll

    @Query("SELECT * FROM sessions WHERE team_id = :teamId ORDER BY created_at, id")
    abstract fun rawObserveByTeam(teamId: String): Flow<List<SessionEntity>>
    fun observeByTeam(teamId: String): Flow<List<SessionEntity>> = rawObserveByTeam(teamId).openedSessions()

    // One tree: the root and every descendant, creation order.
    @Query("SELECT id FROM sessions WHERE root_id = :rootId OR id = :rootId ORDER BY created_at, id")
    abstract suspend fun treeIds(rootId: String): List<String>

    @Query("SELECT $SESSION_COLUMNS_NO_DIGEST FROM sessions WHERE id IN (:ids)")
    abstract suspend fun pageByIdsNoDigest(ids: List<String>): List<SessionEntity>

    // #EXP-2901: ONE shared, opened read per tree, however many screens read
    // it (the chat, its agent sessions, the cards): paged by id like
    // [observeAll], every unchanged row the instance already held. Each
    // reader used to re-read and re-open the whole tree on every sessions
    // write and keep its own opened copy (a 2,000-child tree: ~6 copies,
    // 41 MB of digests on a 256 MB heap). The flows outlive no reader
    // ([sharedRead] drops the rows 5 s after the last one leaves).
    private val sharedTrees = java.util.concurrent.ConcurrentHashMap<String, Flow<List<SessionEntity>>>()
    private val sharedTreesNoDigest = java.util.concurrent.ConcurrentHashMap<String, Flow<List<SessionEntity>>>()

    fun observeTree(rootId: String): Flow<List<SessionEntity>> = sharedTrees.getOrPut(rootId) {
        SealedKeys.keys.flatMapLatest { keys ->
            db.pagedTableRows("sessions", canonicalOpened, { treeIds(rootId) }, SharedReads.TREE_INTERVAL_MS) { ids ->
                pageByIds(ids).map { SealedContent.session(it, keys) }
            }
        }.flowOn(Dispatchers.Default).sharedRead()
    }

    // #EXP-1380: the sessions a chat's cards name (another tree's root).
    @Query("SELECT * FROM sessions WHERE id IN (:ids) ORDER BY created_at, id")
    abstract fun rawObserveByIds(ids: List<String>): Flow<List<SessionEntity>>
    fun observeByIds(ids: List<String>): Flow<List<SessionEntity>> = rawObserveByIds(ids).openedSessions()

    // NEW-2: the agents' CONVERSATION sessions (roots with `agent_id`; the
    // definitions live in `agents`), creation order.
    // #ERR-19: [observeTree] / [observeAgents] / [observeLive] WITHOUT the
    // digest, for readers that never read it (SESSION_COLUMNS_NO_DIGEST).
    fun observeTreeNoDigest(rootId: String): Flow<List<SessionEntity>> = sharedTreesNoDigest.getOrPut(rootId) {
        SealedKeys.keys.flatMapLatest { keys ->
            db.pagedTableRows("sessions", canonicalNoDigest, { treeIds(rootId) }, SharedReads.TREE_INTERVAL_MS) { ids ->
                pageByIdsNoDigest(ids).map { SealedContent.session(it, keys) }
            }
        }.flowOn(Dispatchers.Default).sharedRead()
    }

    // #EXP-2901: every other opened read hands back the opened rows already
    // held ([canonicalOpened]): one retained copy per digest, whoever reads it.
    private fun Flow<List<SessionEntity>>.openedSessions(
        rows: CanonicalRows<SessionEntity> = canonicalOpened,
    ): Flow<List<SessionEntity>> = openedWith { synced, keys -> rows.canonical(synced.map { SealedContent.session(it, keys) }) }

    /** #EXP-2161 (`rootMark`): what every synced session is, for the key rules. */
    @Query("SELECT id, parent_id, user_id, agent_id FROM sessions")
    abstract fun observeRootFacts(): Flow<List<RootFacts>>

    @Query("SELECT $SESSION_COLUMNS_NO_DIGEST FROM sessions WHERE parent_id IS NULL AND agent_id IS NOT NULL ORDER BY created_at, id")
    abstract fun rawObserveAgentsNoDigest(): Flow<List<SessionEntity>>
    fun observeAgentsNoDigest(): Flow<List<SessionEntity>> = rawObserveAgentsNoDigest().openedSessions(canonicalNoDigest)

    @Query("SELECT * FROM sessions WHERE parent_id IS NULL AND agent_id IS NOT NULL ORDER BY created_at, id")
    abstract fun rawObserveAgents(): Flow<List<SessionEntity>>
    fun observeAgents(): Flow<List<SessionEntity>> = rawObserveAgents().openedSessions()

    // Every session not ended (the bar's live dot, the switcher's per-team dots).
    @Query("SELECT * FROM sessions WHERE status != 'ended' ORDER BY created_at, id")
    abstract fun rawObserveLive(): Flow<List<SessionEntity>>
    fun observeLive(): Flow<List<SessionEntity>> = rawObserveLive().openedSessions()

    // The roots (chats) an issue sits in, newest activity first.
    @Query(
        "SELECT s.* FROM sessions s INNER JOIN session_issues si ON si.session_id = s.id " +
            "WHERE si.issue_id = :issueId ORDER BY s.updated_at DESC, s.created_at DESC, s.id",
    )
    abstract fun rawObserveRootsOfIssue(issueId: String): Flow<List<SessionEntity>>
    fun observeRootsOfIssue(issueId: String): Flow<List<SessionEntity>> = rawObserveRootsOfIssue(issueId).openedSessions()

    // App-link resolution (EXP-1288): team SLUG + root id → the id, only when
    // the synced root sits in that team.
    @Query(
        "SELECT s.id FROM sessions s WHERE s.id = :sessionId AND s.team_id = :teamId LIMIT 1",
    )
    abstract suspend fun findIdByTeamRef(teamId: String, sessionId: String): String?

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    abstract suspend fun upsert(item: SessionEntity)

    @Query("DELETE FROM sessions WHERE id = :id")
    abstract suspend fun deleteById(id: String)

    @Query("DELETE FROM sessions")
    abstract suspend fun clear()
}

// EXP-1291: a chat's issues (always on the ROOT), display order.
@Dao
interface SessionIssueDao {
    @Query("SELECT * FROM session_issues ORDER BY session_id, sort_order, created_at, id")
    fun observeAll(): Flow<List<SessionIssueEntity>>

    @Query("SELECT * FROM session_issues WHERE session_id = :rootId ORDER BY sort_order, created_at, id")
    fun observeByRoot(rootId: String): Flow<List<SessionIssueEntity>>

    @Query("SELECT * FROM session_issues WHERE issue_id = :issueId ORDER BY created_at, id")
    fun observeByIssue(issueId: String): Flow<List<SessionIssueEntity>>

    // #EXP-2443: the watched sessions' links (the waits rows' identifiers).
    @Query("SELECT * FROM session_issues WHERE session_id IN (:sessionIds) ORDER BY session_id, sort_order, created_at, id")
    fun observeBySessions(sessionIds: List<String>): Flow<List<SessionIssueEntity>>

    // FEED-243: a team's links (the app host's `exp:issues?touched=`).
    @Query("SELECT * FROM session_issues WHERE team_id = :teamId ORDER BY session_id, issue_id, id")
    fun observeByTeam(teamId: String): Flow<List<SessionIssueEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: SessionIssueEntity)

    @Query("DELETE FROM session_issues WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM session_issues")
    suspend fun clear()
}

// EXP-1291: the Conversation, oldest first.
@Dao
abstract class MessageDao {
    @Query("SELECT * FROM messages ORDER BY created_at, id")
    abstract fun rawObserveAll(): Flow<List<MessageEntity>>
    fun observeAll(): Flow<List<MessageEntity>> = rawObserveAll().openedMessages()

    // #EXP-2746: a phone runner's read of its sessions' lines (raw: it opens them itself).
    @Query("SELECT * FROM messages WHERE session_id IN (:sessionIds) ORDER BY created_at, id")
    abstract suspend fun bySessions(sessionIds: List<String>): List<MessageEntity>

    // #EXP-1730: a session's chat = the messages keyed to it
    // (`messages.session_id`).
    @Query("SELECT * FROM messages WHERE session_id = :sessionId ORDER BY created_at, id")
    abstract fun rawObserveBySession(sessionId: String): Flow<List<MessageEntity>>
    fun observeBySession(sessionId: String): Flow<List<MessageEntity>> = rawObserveBySession(sessionId).openedMessages()

    // #ERR-23: a session's CARD rows only (its plans and questions), for the
    // push/inbox landing lookups; the whole session was 12k rows on a long
    // Assistant chat, read on every tap.
    @Query("SELECT * FROM messages WHERE session_id = :sessionId AND card IS NOT NULL AND card != 'null' ORDER BY created_at, id")
    abstract fun rawObserveCardsBySession(sessionId: String): Flow<List<MessageEntity>>
    fun observeCardsBySession(sessionId: String): Flow<List<MessageEntity>> = rawObserveCardsBySession(sessionId).openedMessages()

    // Every message of one tree (the root's conversation + its children's).
    @Query("SELECT * FROM messages WHERE root_id = :rootId ORDER BY created_at, id")
    abstract fun rawObserveByRoot(rootId: String): Flow<List<MessageEntity>>
    fun observeByRoot(rootId: String): Flow<List<MessageEntity>> = rawObserveByRoot(rootId).openedMessages()

    // #EXP-1380 (TS `useNewestMessages`): a chat's NEWEST [limit] messages of
    // the tree, oldest first; Load earlier widens [limit].
    @Query(
        "SELECT * FROM (SELECT * FROM messages WHERE root_id = :rootId ORDER BY created_at DESC, id DESC LIMIT :limit) " +
            "ORDER BY created_at, id",
    )
    abstract fun rawObserveNewestByRoot(rootId: String, limit: Int): Flow<List<MessageEntity>>
    fun observeNewestByRoot(rootId: String, limit: Int): Flow<List<MessageEntity>> =
        rawObserveNewestByRoot(rootId, limit).openedMessages()

    // results-tab.json: a chat's result CANDIDATES = the tree's sessions' OWN
    // card rows (author_session_id = session_id), never the loaded window
    // (the Results tab + its count). #ERR-19: read as STAMPS (no body, no
    // card), the rows themselves only when new or changed ([observeResultCards]).
    @Query(
        "SELECT id, (updated_at || '|' || IFNULL(answered_at, '') || '|' || IFNULL(consumed_at, '') || '|' || " +
            "length(card) || '|' || length(body)) AS stamp FROM messages WHERE root_id = :rootId " +
            "AND author_session_id IS NOT NULL AND author_session_id = session_id " +
            "AND card IS NOT NULL AND card != 'null' ORDER BY created_at, id",
    )
    abstract fun observeResultCardStamps(rootId: String): Flow<List<RowStamp>>

    @Query("SELECT * FROM messages WHERE id IN (:ids) AND card IS NOT NULL AND card != 'null'")
    abstract suspend fun cardRowsByIds(ids: List<String>): List<MessageEntity>

    // Large chats: the newest createdAt of a session's rows by one author kind
    // (the session view's "news arrived" stamp) — the max the whole session
    // read used to fold, without reading (or opening) a single row.
    @Query(
        "SELECT created_at FROM messages WHERE session_id = :sessionId AND author_kind = :authorKind " +
            "ORDER BY created_at DESC LIMIT 1",
    )
    abstract fun observeNewestCreatedAt(sessionId: String, authorKind: String): Flow<String?>

    // Large chats: a session's CARD rows (replies, plans, questions, surfaces):
    // everything the composer's quick replies and the session's own cards
    // read; a card-less row can never carry a card once opened. #ERR-19: as
    // STAMPS, the rows loaded only when new or changed
    // ([observeCardRowsBySession] with the kinds a reader keeps).
    @Query(
        "SELECT id, (updated_at || '|' || IFNULL(answered_at, '') || '|' || IFNULL(consumed_at, '') || '|' || " +
            "length(card) || '|' || length(body)) AS stamp FROM messages WHERE session_id = :sessionId " +
            "AND card IS NOT NULL AND card != 'null' ORDER BY created_at, id",
    )
    abstract fun observeCardRowStampsBySession(sessionId: String): Flow<List<RowStamp>>

    // Large chats (session-title.json `firstPrompt`): the rows a session TITLE
    // can read — card-less, a person's or ANOTHER session's input. #ERR-19:
    // summarized per session (count + newest stamp, no bodies), and only each
    // session's OLDEST rows up to its first usable prompt are ever loaded
    // ([observeFirstTitleRows] / [observeFirstTitleRowsByRoot]), never whole
    // transcripts.
    @Query(
        "SELECT session_id, (COUNT(*) || '|' || MAX(updated_at) || '|' || MIN(created_at)) AS stamp FROM messages " +
            "WHERE session_id IN (:sessionIds) AND $TITLE_ROW GROUP BY session_id ORDER BY session_id",
    )
    abstract fun observeTitleStamps(sessionIds: List<String>): Flow<List<TitleStamp>>

    @Query(
        "SELECT session_id, (COUNT(*) || '|' || MAX(updated_at) || '|' || MIN(created_at)) AS stamp FROM messages " +
            "WHERE root_id = :rootId AND session_id IS NOT NULL AND session_id != '' AND $TITLE_ROW " +
            "GROUP BY session_id ORDER BY session_id",
    )
    abstract fun observeTitleStampsByRoot(rootId: String): Flow<List<TitleStamp>>

    @Query("SELECT * FROM messages WHERE session_id = :sessionId AND $TITLE_ROW ORDER BY created_at, id LIMIT :limit OFFSET :offset")
    abstract suspend fun titleRowsPage(sessionId: String, limit: Int, offset: Int): List<MessageEntity>

    // #EXP-1399: the given messages by id (an `ask` mirror's ORIGIN card,
    // which lives in another tree than the conversation drawing it).
    @Query("SELECT * FROM messages WHERE id IN (:ids) ORDER BY created_at, id")
    abstract fun rawObserveByIds(ids: List<String>): Flow<List<MessageEntity>>
    fun observeByIds(ids: List<String>): Flow<List<MessageEntity>> = rawObserveByIds(ids).openedMessages()

    // #EXP-2741 (transcript-grouping.json ASK INPUTS): a session's `ask`
    // mirrors posted by the given children (the relays' sessions), what
    // `askOrigin` reads (a sealed card keeps its `kind` in clear; the
    // reference decides on the OPENED card).
    @Query(
        "SELECT * FROM messages WHERE session_id = :sessionId AND author_session_id IN (:authorSessionIds) " +
            "AND card LIKE '%\"kind\"%\"ask\"%' ORDER BY created_at, id",
    )
    abstract fun rawObserveAskMirrors(sessionId: String, authorSessionIds: List<String>): Flow<List<MessageEntity>>
    fun observeAskMirrors(sessionId: String, authorSessionIds: List<String>): Flow<List<MessageEntity>> =
        rawObserveAskMirrors(sessionId, authorSessionIds).openedMessages()

    // A session's person messages the device has not consumed (the queue bar).
    @Query(
        "SELECT * FROM messages WHERE session_id = :sessionId AND author_kind = 'user' " +
            "AND consumed_at IS NULL ORDER BY created_at, id",
    )
    abstract fun rawObserveQueued(sessionId: String): Flow<List<MessageEntity>>
    fun observeQueued(sessionId: String): Flow<List<MessageEntity>> = rawObserveQueued(sessionId).openedMessages()

    // #FEED-237 (message-delivery.json `outboxCases`): the viewer's newest own
    // rows of a session (an outbox entry's synced row, matched by id or text).
    @Query(
        "SELECT * FROM messages WHERE session_id = :sessionId AND author_kind = 'user' " +
            "AND author_id = :authorId ORDER BY created_at DESC, id DESC LIMIT :limit",
    )
    abstract fun rawObserveNewestOwn(sessionId: String, authorId: String, limit: Int): Flow<List<MessageEntity>>
    fun observeNewestOwn(sessionId: String, authorId: String, limit: Int): Flow<List<MessageEntity>> =
        rawObserveNewestOwn(sessionId, authorId, limit).openedMessages()

    // Android 0.14.134 (steer-enet.json SENT INPUTS): a session's NEWEST
    // [limit] card-less person inputs the device consumed, oldest first:
    // what a no-feed placeholder shows as the viewer's own bubbles.
    @Query(
        "SELECT * FROM (SELECT * FROM messages WHERE session_id = :sessionId AND author_kind = 'user' " +
            "AND consumed_at IS NOT NULL AND (card IS NULL OR card = 'null') " +
            "ORDER BY created_at DESC, id DESC LIMIT :limit) ORDER BY created_at, id",
    )
    abstract fun rawObserveConsumedInputs(sessionId: String, limit: Int): Flow<List<MessageEntity>>
    fun observeConsumedInputs(sessionId: String, limit: Int): Flow<List<MessageEntity>> =
        rawObserveConsumedInputs(sessionId, limit).openedMessages()

    // #FEED-260 (steer-enet.json SYNCED TAIL): a session's NEWEST [limit]
    // card-less agent lines and person inputs, oldest first: what a
    // not-live transcript appends after its feed. #EXP-2075: a person's
    // `action` card rows too (a sealed card keeps its `kind` in clear; the
    // reference decides on the OPENED card).
    @Query(
        "SELECT * FROM (SELECT * FROM messages WHERE session_id = :sessionId AND author_kind IN ('user', 'agent') " +
            "AND (card IS NULL OR card = 'null' OR (author_kind = 'user' AND card LIKE '%\"kind\"%\"action\"%')) " +
            "ORDER BY created_at DESC, id DESC LIMIT :limit) ORDER BY created_at, id",
    )
    abstract fun rawObserveTailMessages(sessionId: String, limit: Int): Flow<List<MessageEntity>>
    fun observeTailMessages(sessionId: String, limit: Int): Flow<List<MessageEntity>> =
        rawObserveTailMessages(sessionId, limit).openedMessages()

    // #EXP-1998 (find-in-chat.json): the ids of a session's messages created
    // at or after [mark] ("" = every one): what find in chat calls loaded.
    @Query("SELECT id FROM messages WHERE session_id = :sessionId AND created_at >= :mark")
    abstract fun observeIdsSince(sessionId: String, mark: String): Flow<List<String>>

    // #EDE-114 + #EXP-2032 (chat-store.json MESSAGES BY ARRIVAL): the chat
    // store's message feed is taken in the order rows REACHED this device,
    // never by `created_at`: the position is the table's own `rowid`. Every
    // Electric insert is [upsert] = `INSERT OR REPLACE`, which deletes a
    // conflicting row and inserts a new one, so an insert AND a replace move
    // the row to the end (a partial update, `UPDATE ... WHERE id = ?`, keeps
    // its place: nothing the store keeps changes that way). The positions of
    // a session's rows from [from] on (inclusive), in arrival order, one
    // page; the next page starts after the last position (no OFFSET drift).
    @Query(
        "SELECT rowid AS arrival, id FROM messages WHERE rowid >= :from " +
            "AND session_id IS NOT NULL AND session_id != '' ORDER BY rowid LIMIT :limit",
    )
    abstract suspend fun arrivalsFrom(from: Long, limit: Int): List<MessageArrival>

    // #EXP-2032: the highest arrival position (null = an empty table): a
    // stored mark above it (a refetch emptied and refilled the table) starts
    // over from the beginning.
    @Query("SELECT MAX(rowid) FROM messages")
    abstract suspend fun highestArrival(): Long?

    // #EXP-2032: one page of [arrivalsFrom] with its rows RAW (the store
    // opens them itself), in arrival order; read in one transaction so the
    // positions and the rows agree.
    @Transaction
    open suspend fun rawFrom(from: Long, limit: Int): List<ArrivedMessage> {
        val arrivals = arrivalsFrom(from, limit)
        if (arrivals.isEmpty()) return emptyList()
        val rows = rawByIds(arrivals.map { it.id }).associateBy { it.id }
        return arrivals.mapNotNull { a -> rows[a.id]?.let { ArrivedMessage(a.arrival, it) } }
    }

    // #EDE-114: the given rows RAW (a still-sealed one opened again).
    @Query("SELECT * FROM messages WHERE id IN (:ids)")
    abstract suspend fun rawByIds(ids: List<String>): List<MessageEntity>

    // #EDE-114: changes with every write to `messages` (the store's debounce).
    @Query("SELECT COUNT(*) || '|' || IFNULL(MAX(updated_at), '') FROM messages")
    abstract fun observeStamp(): Flow<String?>

    // EXP-1459: one message RAW (sealed as synced): the answer re-seals its card.
    @Query("SELECT * FROM messages WHERE id = :id LIMIT 1")
    abstract suspend fun getById(id: String): MessageEntity?

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    abstract suspend fun upsert(item: MessageEntity)

    @Query("DELETE FROM messages WHERE id = :id")
    abstract suspend fun deleteById(id: String)

    @Query("DELETE FROM messages")
    abstract suspend fun clear()
}

/**
 * #EXP-1730: [rows] as tree messages keyed by their own `session_id`
 * ([SessionTree.messages]); a row without one (dm/channel) is left out.
 */
@Suppress("UnusedReceiverParameter")
fun ExponentialDatabase.keyedMessages(rows: Flow<List<MessageEntity>>): Flow<List<SessionTree.Message>> =
    rows.map { SessionTree.messages(it) }

// EXP-1323: the viewer's read marks (the per-account DB only holds the
// signed-in user's rows).
@Dao
interface SessionReadDao {
    @Query("SELECT * FROM session_reads")
    fun observeAll(): Flow<List<SessionReadEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: SessionReadEntity)

    @Query("DELETE FROM session_reads WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM session_reads")
    suspend fun clear()
}

// #ERR-19: every `sessions` column but the list digest (NULL): the readers
// that never show a preview. A sealed digest keeps its bodies whole (~24 KB
// a child of a busy tree), and Room re-runs every sessions query on any row's
// write (a message's digest update): a digest-less reader no longer re-reads
// them all per write.
private const val SESSION_COLUMNS_NO_DIGEST =
    "id, team_id, parent_id, root_id, user_id, device_id, cli, account, model, effort, computer_use, repository_id, branch, status, busy, background, needs_input, blocked, started_at, last_turn_at, ended_at, shared, title, guide, created_at, updated_at, agent_id, app_id, agent_instructions_at, started_by_agent_id, seal_public_key, seal_epoch, sealed_title, via_app_id, scope_team_ids, watching, clear_tree, voice_call, sandboxed, NULL AS digest"

// session-title.json `firstPrompt`: a row a session title can read.
private const val TITLE_ROW = "(card IS NULL OR card = 'null') AND (author_kind = 'user' OR " +
    "(author_session_id IS NOT NULL AND author_session_id != '' AND author_session_id != session_id))"

// EXP-1459 (sealed-content.json): the screens read OPENED rows; Room keeps
// them as synced. Re-emits when this install gains a tree key; off the main
// thread (the first open loads the eNet library).
// #ERR-53 (ANDROID-45): per key set, the query re-runs (a key change is
// rare) instead of a `combine` with the keys, which kept the latest SYNCED
// rows of every such reader beside the opened ones: a second copy of every
// sealed digest and message body in the window, for as long as it was read.
private fun Flow<List<MessageEntity>>.openedMessages(): Flow<List<MessageEntity>> =
    openedWith { rows, keys -> rows.map { SealedContent.message(it, keys) } }


/** The synced value [open]ed with each key set of [keys]; the synced value
 *  is dropped once opened (never kept beside it: #ERR-53). */
internal fun <T> Flow<T>.openedWith(
    keys: Flow<TreeKeys> = SealedKeys.keys,
    open: (T, TreeKeys) -> T,
): Flow<T> = keys.flatMapLatest { held -> this@openedWith.map { open(it, held) } }.flowOn(Dispatchers.Default)

// NEW-2: the team agents (definitions), rail order.
@Dao
interface AgentDefinitionDao {
    @Query("SELECT * FROM agents ORDER BY sort_order, name, id")
    fun observeAll(): Flow<List<AgentDefinitionEntity>>

    @Query("SELECT * FROM agents WHERE team_id = :teamId ORDER BY sort_order, name, id")
    fun observeByTeam(teamId: String): Flow<List<AgentDefinitionEntity>>

    @Query("SELECT * FROM agents WHERE id = :id LIMIT 1")
    fun observeById(id: String): Flow<AgentDefinitionEntity?>

    @Query("SELECT * FROM agents WHERE id = :id LIMIT 1")
    suspend fun getById(id: String): AgentDefinitionEntity?

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: AgentDefinitionEntity)

    @Query("DELETE FROM agents WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM agents")
    suspend fun clear()
}

// VAPP-110: the team's apps (trashed rows hidden) and their versions.
@Dao
interface AppDao {
    @Query("SELECT * FROM apps WHERE team_id = :teamId AND deleted_at IS NULL ORDER BY name COLLATE NOCASE, id")
    fun observeByTeam(teamId: String): Flow<List<AppEntity>>

    @Query("SELECT * FROM apps WHERE id = :id AND deleted_at IS NULL LIMIT 1")
    fun observeById(id: String): Flow<AppEntity?>

    /** #VAPP-186: every live app, the names a comment's "via <app>" reads. */
    @Query("SELECT * FROM apps WHERE deleted_at IS NULL")
    fun observeAll(): Flow<List<AppEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: AppEntity)

    @Query("DELETE FROM apps WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM apps")
    suspend fun clear()
}

@Dao
interface AppVersionDao {
    @Query("SELECT * FROM app_versions WHERE app_id = :appId ORDER BY number DESC")
    fun observeByApp(appId: String): Flow<List<AppVersionEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: AppVersionEntity)

    @Query("DELETE FROM app_versions WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM app_versions")
    suspend fun clear()
}

// VAPP-122: an app's records (the `records:<kind>` bindings derive over them).
@Dao
interface AppRecordDao {
    /** One line per app that changes with any of its records (#VAPP-358, the App widget). */
    @Query("SELECT app_id || ':' || COUNT(*) || ':' || MAX(updated_at) FROM app_records GROUP BY app_id ORDER BY app_id")
    fun observeStamps(): Flow<List<String>>

    @Query("SELECT * FROM app_records WHERE app_id = :appId ORDER BY created_at DESC, id")
    fun observeByApp(appId: String): Flow<List<AppRecordEntity>>

    @Query("SELECT * FROM app_records WHERE team_id = :teamId ORDER BY created_at DESC, id")
    fun observeByTeam(teamId: String): Flow<List<AppRecordEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: AppRecordEntity)

    @Query("DELETE FROM app_records WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM app_records")
    suspend fun clear()
}

// VAPP-235: the offline outbox (oldest first).
@Dao
interface AppRecordOutboxDao {
    @Query("SELECT * FROM app_record_outbox ORDER BY seq")
    fun observeAll(): Flow<List<AppRecordOutboxEntity>>

    @Query("SELECT * FROM app_record_outbox WHERE app_id = :appId ORDER BY seq")
    fun observeByApp(appId: String): Flow<List<AppRecordOutboxEntity>>

    @Query("SELECT * FROM app_record_outbox ORDER BY seq")
    suspend fun all(): List<AppRecordOutboxEntity>

    @Query("SELECT COALESCE(MAX(seq), 0) FROM app_record_outbox")
    suspend fun maxSeq(): Long

    @Insert(onConflict = OnConflictStrategy.ABORT)
    suspend fun insert(item: AppRecordOutboxEntity)

    @Query("UPDATE app_record_outbox SET state = 'acked', acked_at = :ackedAt WHERE write_id = :writeId")
    suspend fun ack(writeId: String, ackedAt: String)

    @Query("DELETE FROM app_record_outbox WHERE write_id IN (:writeIds)")
    suspend fun delete(writeIds: List<String>)
}

// #FEED-237: the session outbox (message-delivery.json), oldest first.
@Dao
interface OutboxDao {
    @Query("SELECT * FROM outbox WHERE session_id = :sessionId ORDER BY created_at, client_id")
    fun observeBySession(sessionId: String): Flow<List<OutboxEntity>>

    @Query("SELECT * FROM outbox WHERE client_id = :clientId LIMIT 1")
    suspend fun get(clientId: String): OutboxEntity?

    // On start: a `sending` entry the server never answered is sent again.
    @Query("SELECT * FROM outbox WHERE state = 'sending' AND message_id IS NULL ORDER BY created_at, client_id")
    suspend fun unanswered(): List<OutboxEntity>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: OutboxEntity)

    @Query("UPDATE outbox SET state = :state WHERE client_id = :clientId")
    suspend fun setState(clientId: String, state: String)

    @Query("UPDATE outbox SET message_id = :messageId WHERE client_id = :clientId")
    suspend fun setMessageId(clientId: String, messageId: String)

    // One file landed: its id joins the landed ones, it leaves the pending list.
    @Query("UPDATE outbox SET attachment_ids = :attachmentIds, pending_files = :pendingFiles WHERE client_id = :clientId")
    suspend fun setUploads(clientId: String, attachmentIds: String?, pendingFiles: String?)

    @Query("DELETE FROM outbox WHERE client_id IN (:clientIds)")
    suspend fun delete(clientIds: List<String>)
}

// NEW-2: the member teams' events, newest first.
@Dao
interface EventDao {
    @Query("SELECT * FROM events ORDER BY created_at DESC, id")
    fun observeAll(): Flow<List<EventEntity>>

    @Query("SELECT * FROM events WHERE team_id = :teamId ORDER BY created_at DESC, id")
    fun observeByTeam(teamId: String): Flow<List<EventEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: EventEntity)

    @Query("DELETE FROM events WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM events")
    suspend fun clear()
}

// NEW-2: the saved prompts (the composer's `/` menu, Settings → Prompts).
@Dao
interface PromptDao {
    @Query("SELECT * FROM prompts ORDER BY sort_order, name")
    fun observeAll(): Flow<List<PromptEntity>>

    @Query("SELECT * FROM prompts WHERE team_id = :teamId ORDER BY sort_order, name")
    fun observeByTeam(teamId: String): Flow<List<PromptEntity>>

    @Query("SELECT * FROM prompts WHERE id = :id LIMIT 1")
    fun observeById(id: String): Flow<PromptEntity?>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: PromptEntity)

    @Query("DELETE FROM prompts WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM prompts")
    suspend fun clear()
}

// #EXP-1661: the team skills (Settings › Skills, the + menu pick, the agent
// page), sorted by name (skills.json `sortSkills`; names are [a-z0-9-]).
@Dao
interface SkillDao {
    @Query("SELECT * FROM skills WHERE team_id = :teamId ORDER BY name")
    fun observeByTeam(teamId: String): Flow<List<SkillEntity>>

    @Query("SELECT * FROM skills WHERE id = :id LIMIT 1")
    fun observeById(id: String): Flow<SkillEntity?>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: SkillEntity)

    @Query("DELETE FROM skills WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM skills")
    suspend fun clear()
}

// EXP-1291: pull requests (all PR + branch state).
@Dao
abstract class PullRequestDao(private val db: RoomDatabase) {
    @Query("SELECT * FROM pull_requests ORDER BY created_at, id")
    abstract suspend fun all(): List<PullRequestEntity>

    // #ERR-23: ONE live copy per database, however many readers, re-read at
    // most once a second however fast the sync writes (SharedReads.kt).
    // #ERR-45: an unchanged row keeps its instance across re-reads.
    // #ERR-53: read in pages by id, unchanged rows as the instances already held.
    @Query("SELECT id FROM pull_requests ORDER BY created_at, id")
    abstract suspend fun allIds(): List<String>

    @Query("SELECT * FROM pull_requests WHERE id IN (:ids)")
    abstract suspend fun pageByIds(ids: List<String>): List<PullRequestEntity>

    private val sharedAll by lazy {
        db.wholeTableRows<PullRequestEntity>("pull_requests", { it.id }, { allIds() }) { pageByIds(it) }
    }
    fun observeAll(): Flow<List<PullRequestEntity>> = sharedAll

    @Query("SELECT * FROM pull_requests WHERE id = :id LIMIT 1")
    abstract fun observeById(id: String): Flow<PullRequestEntity?>

    // #EXP-2443: the watched pull requests (the waits rows).
    @Query("SELECT * FROM pull_requests WHERE id IN (:ids) ORDER BY created_at, id")
    abstract fun observeByIds(ids: List<String>): Flow<List<PullRequestEntity>>

    @Query("SELECT * FROM pull_requests WHERE team_id = :teamId ORDER BY created_at, id")
    abstract fun observeByTeam(teamId: String): Flow<List<PullRequestEntity>>

    // A chat's PRs (`root_session_id`), opening order.
    @Query("SELECT * FROM pull_requests WHERE root_session_id = :rootId ORDER BY created_at, id")
    abstract fun observeByRoot(rootId: String): Flow<List<PullRequestEntity>>

    // An ISSUE's PRs (pull_requests ⋈ pull_request_issues), newest first —
    // what replaced the dropped issues.pr_* / branch columns.
    @Query(
        "SELECT pr.* FROM pull_requests pr INNER JOIN pull_request_issues pri " +
            "ON pri.pull_request_id = pr.id WHERE pri.issue_id = :issueId " +
            "ORDER BY pr.created_at DESC, pr.id",
    )
    abstract fun observeByIssue(issueId: String): Flow<List<PullRequestEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    abstract suspend fun upsert(item: PullRequestEntity)

    @Query("DELETE FROM pull_requests WHERE id = :id")
    abstract suspend fun deleteById(id: String)

    @Query("DELETE FROM pull_requests")
    abstract suspend fun clear()
}

// #EXP-1611: the CI checks of every PR (one row per check name at its head).
@Dao
interface PullRequestCheckDao {
    @Query("SELECT * FROM pull_request_checks WHERE pull_request_id = :pullRequestId ORDER BY name, id")
    fun observeByPullRequest(pullRequestId: String): Flow<List<PullRequestCheckEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: PullRequestCheckEntity)

    @Query("DELETE FROM pull_request_checks WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM pull_request_checks")
    suspend fun clear()
}

// #EXP-1617 / #EXP-1804: our own CI's runs (the run page).
@Dao
interface CiRunDao {
    @Query("SELECT * FROM ci_runs WHERE id = :id LIMIT 1")
    fun observeById(id: String): Flow<CiRunEntity?>

    @Query("SELECT * FROM ci_runs WHERE id = :id LIMIT 1")
    suspend fun getById(id: String): CiRunEntity?

    /** #EXP-2172 (ci-page.json) + #EXP-2722: the CI page's runs of every
     *  member team: the pending ones plus those started (else queued) on or
     *  after [sinceDay] (`yyyy-MM-dd`, a day before `limits.recentDays`; a
     *  date prefix compares right against both `T` and space timestamps).
     *  The rule orders, windows exactly and caps. */
    @Query(
        "SELECT * FROM ci_runs WHERE state = 'pending' " +
            "OR COALESCE(NULLIF(started_at, ''), created_at) >= :sinceDay",
    )
    fun observeForPage(sinceDay: String): Flow<List<CiRunEntity>>

    /** #EXP-1617 (repo-ci.json): a repository's runs (the Runs tab, the CI section). */
    /** #EXP-2175: the getting-started `ci` step: a team run went green. */
    @Query("SELECT EXISTS(SELECT 1 FROM ci_runs WHERE team_id = :teamId AND state = 'success')")
    fun observeHasSuccess(teamId: String): Flow<Boolean>

    @Query("SELECT * FROM ci_runs WHERE repository_id = :repositoryId ORDER BY number DESC")
    fun observeByRepository(repositoryId: String): Flow<List<CiRunEntity>>

    /** #EXP-2512 (pr-checks.json `prHeld`): a PR's own runs and its train's, newest first. */
    @Query("SELECT * FROM ci_runs WHERE pull_request_id = :pullRequestId OR (:trainId IS NOT NULL AND merge_train_id = :trainId) ORDER BY created_at DESC")
    fun observeForPullRequest(pullRequestId: String, trainId: String?): Flow<List<CiRunEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: CiRunEntity)

    @Query("DELETE FROM ci_runs WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM ci_runs")
    suspend fun clear()
}

// #EXP-2214 (ci-page.json MERGE QUEUE TAB): the merge queue's runs.
@Dao
interface MergeTrainDao {
    @Query("SELECT * FROM merge_trains")
    fun observeAll(): Flow<List<MergeTrainEntity>>

    @Query("SELECT * FROM merge_trains WHERE id = :id")
    fun observeById(id: String): Flow<List<MergeTrainEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: MergeTrainEntity)

    @Query("DELETE FROM merge_trains WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM merge_trains")
    suspend fun clear()
}

// #EXP-2214: the merge queue's history (Landed, Sent back, What happened).
@Dao
interface MergeTrainEventDao {
    @Query("SELECT * FROM merge_train_events")
    fun observeAll(): Flow<List<MergeTrainEventEntity>>

    @Query("SELECT * FROM merge_train_events WHERE merge_train_id = :trainId")
    fun observeByTrain(trainId: String): Flow<List<MergeTrainEventEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: MergeTrainEventEntity)

    @Query("DELETE FROM merge_train_events WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM merge_train_events")
    suspend fun clear()
}

/** #EXP-2722: a `ci_jobs` row as the CI page reads it (no `steps`, `needs`, `matrix`). */
data class CiJobPageRow(
    val id: String,
    val runId: String,
    val check: String,
    val status: String,
    val conclusion: String?,
    val runsOn: String?,
    val runnerDeviceId: String?,
    val provider: String,
)

/** #ERR-52: a `ci_jobs` row as the run page reads it; `steps` over
 *  [CI_JOB_STEPS_READ_MAX] chars reads as `[]` (no step statuses) so one
 *  oversized row never overflows a 2 MB CursorWindow. */
data class CiJobRunRow(
    val id: String,
    val runId: String,
    val key: String,
    val check: String,
    val position: Int?,
    val status: String,
    val conclusion: String?,
    val reason: String?,
    val runnerDeviceId: String?,
    val runsOn: String?,
    val needs: String?,
    val steps: String?,
    val startedAt: String?,
    val completedAt: String?,
    val provider: String,
)

/** #ERR-52: a held queued job as `prHeld` reads it. */
data class CiJobHeldRow(val runId: String, val status: String, val position: Int?, val heldBy: String?, val heldReason: String?)

/** #ERR-52: the longest `steps` / `needs` / `runs_on` text the run page reads
 *  (chars); the server caps the synced `steps` at 64 KiB, so this only trips
 *  on a row synced before that cap. */
const val CI_JOB_STEPS_READ_MAX = 262_144

// #EXP-1617 / #EXP-1804: the jobs of every run (the run page, the CI page).
@Dao
interface CiJobDao {
    /** #ERR-52: one run's jobs, only the run page's columns, the JSON ones
     *  bounded ([CI_JOB_STEPS_READ_MAX]): never `SELECT *` (a 2 MB+ row threw
     *  SQLiteBlobTooBigException and crashed the page). */
    @Query(
        "SELECT id, run_id AS runId, `key`, `check`, position, status, conclusion, reason, " +
            "runner_device_id AS runnerDeviceId, " +
            "CASE WHEN length(runs_on) <= $CI_JOB_STEPS_READ_MAX THEN runs_on ELSE '[]' END AS runsOn, " +
            "CASE WHEN length(needs) <= $CI_JOB_STEPS_READ_MAX THEN needs ELSE '[]' END AS needs, " +
            "CASE WHEN length(steps) <= $CI_JOB_STEPS_READ_MAX THEN steps ELSE '[]' END AS steps, " +
            "started_at AS startedAt, completed_at AS completedAt, provider " +
            "FROM ci_jobs WHERE run_id = :runId ORDER BY position, id",
    )
    fun observeByRun(runId: String): Flow<List<CiJobRunRow>>

    // #EXP-2724: the repository's CI section reads no jobs (its required-check
    // suggestions = `ci.repoSettings` → `checks`).

    /** #EXP-2172 (ci-page.json) + #EXP-2722: the jobs the CI page's runs
     *  ([CiRunDao.observeForPage], same window) decide on, only the columns
     *  the page reads. A `success` run is Passed by its state alone
     *  (`ciRunStatus`), so only the pending runs' jobs (running vs queued)
     *  and the other finished runs' (failed vs cancelled, What happened's
     *  job) are read. Never `SELECT * FROM ci_jobs`: 98k rows ran a Pixel 7
     *  out of heap on every start (0.14.174). */
    @Query(
        "SELECT id, run_id AS runId, `check`, status, conclusion, runs_on AS runsOn, " +
            "runner_device_id AS runnerDeviceId, provider FROM ci_jobs WHERE run_id IN (" +
            "SELECT id FROM ci_runs WHERE state = 'pending' OR (state <> 'success' " +
            "AND COALESCE(NULLIF(started_at, ''), created_at) >= :sinceDay))",
    )
    fun observeForPage(sinceDay: String): Flow<List<CiJobPageRow>>

    /** nav-badges.json `ci` (#EXP-2665 `ciRunningJobs`) + #EXP-2722: the
     *  in-progress jobs of the pending runs, counted in SQL. */
    @Query(
        "SELECT COUNT(*) FROM ci_jobs WHERE status = 'in_progress' " +
            "AND run_id IN (SELECT id FROM ci_runs WHERE state = 'pending')",
    )
    fun observeRunningCount(): Flow<Int>

    /** #EXP-2512: the queued jobs of these runs a runner declined (held). */
    @Query(
        "SELECT run_id AS runId, status, position, held_by AS heldBy, held_reason AS heldReason " +
            "FROM ci_jobs WHERE run_id IN (:runIds) AND status = 'queued' AND held_reason IS NOT NULL",
    )
    fun observeHeld(runIds: List<String>): Flow<List<CiJobHeldRow>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: CiJobEntity)

    @Query("DELETE FROM ci_jobs WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM ci_jobs")
    suspend fun clear()
}

// EXP-1291: which issues a PR closes.
@Dao
interface PullRequestIssueDao {
    @Query("SELECT * FROM pull_request_issues ORDER BY created_at, id")
    fun observeAll(): Flow<List<PullRequestIssueEntity>>

    @Query("SELECT * FROM pull_request_issues WHERE pull_request_id = :pullRequestId ORDER BY created_at, id")
    fun observeByPullRequest(pullRequestId: String): Flow<List<PullRequestIssueEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: PullRequestIssueEntity)

    @Query("DELETE FROM pull_request_issues WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM pull_request_issues")
    suspend fun clear()
}

@Dao
interface AttachmentDao {
    @Query("SELECT * FROM attachments WHERE issue_id = :issueId ORDER BY created_at ASC")
    fun observeByIssue(issueId: String): Flow<List<AttachmentEntity>>

    // VAPP-119: a team's attachments, the app host's `exp:attachments`.
    @Query("SELECT * FROM attachments WHERE team_id = :teamId")
    fun observeByTeam(teamId: String): Flow<List<AttachmentEntity>>

    /** EXP-920: the one row an entity preview names. */
    @Query("SELECT * FROM attachments WHERE id = :id")
    fun observeById(id: String): Flow<AttachmentEntity?>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: AttachmentEntity)

    @Query("DELETE FROM attachments WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM attachments")
    suspend fun clear()
}

@Dao
interface TeamInviteDao {
    /**
     * The team's UNACCEPTED invites — NOT its pending ones. EXP-630 (#810):
     * a revoked placeholder invite stays a row with `expires_at = now` (the
     * member row wears "Invite expired" off it), so this set holds revoked and
     * lapsed links too. Readers wanting the open links take
     * `pendingInvites()` (domain) over it; no SQL expiry filter because
     * `expires_at` mixes Postgres text and ISO forms.
     */
    @Query("SELECT * FROM team_invites WHERE team_id = :teamId AND accepted_at IS NULL")
    fun observeByTeam(teamId: String): Flow<List<TeamInviteEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: TeamInviteEntity)

    @Query("DELETE FROM team_invites WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM team_invites")
    suspend fun clear()
}

@Dao
interface NotificationDao {
    @Query("SELECT * FROM notifications WHERE user_id = :userId ORDER BY created_at DESC")
    fun observeByUser(userId: String): Flow<List<NotificationEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: NotificationEntity)

    @Query("DELETE FROM notifications WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM notifications")
    suspend fun clear()
}

@Dao
interface IssueSubscriberDao {
    @Query("SELECT * FROM issue_subscribers WHERE issue_id = :issueId")
    fun observeByIssue(issueId: String): Flow<List<IssueSubscriberEntity>>

    @Query("SELECT * FROM issue_subscribers WHERE team_id = :teamId")
    fun observeByTeam(teamId: String): Flow<List<IssueSubscriberEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: IssueSubscriberEntity)

    @Query("DELETE FROM issue_subscribers WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM issue_subscribers")
    suspend fun clear()
}

@Dao
interface IssueEventDao {
    @Query("SELECT * FROM issue_events WHERE issue_id = :issueId ORDER BY created_at ASC")
    fun observeByIssue(issueId: String): Flow<List<IssueEventEntity>>

    // #EXP-2270 (issue-move.json OLD LINKS): the moves of every issue that
    // syncs here (its board too), for a link under a retired identifier.
    @Query(
        "SELECT e.* FROM issue_events e JOIN issues i ON i.id = e.issue_id " +
            "JOIN boards b ON b.id = i.board_id WHERE e.type = 'board_moved'",
    )
    suspend fun boardMoves(): List<IssueEventEntity>

    // FEED-243: a team's timeline (the app host's `exp:issues?touched=`).
    @Query("SELECT * FROM issue_events WHERE team_id = :teamId ORDER BY created_at ASC, id")
    fun observeByTeam(teamId: String): Flow<List<IssueEventEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: IssueEventEntity)

    @Query("DELETE FROM issue_events WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM issue_events")
    suspend fun clear()
}

@Dao
interface DeviceDao {
    @Query("SELECT * FROM devices ORDER BY last_seen_at DESC")
    fun observeAll(): Flow<List<DeviceEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: DeviceEntity)

    @Query("DELETE FROM devices WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM devices")
    suspend fun clear()
}

@Dao
interface DeviceWorktreeDao {
    /** The repositories of a device's worktrees ([deviceId] = the steer id). */
    @Query("SELECT DISTINCT w.repo_full_name FROM device_worktrees w JOIN devices d ON d.id = w.device_row_id WHERE d.device_id = :deviceId")
    fun observeRepositories(deviceId: String): Flow<List<String>>

    @Query("SELECT * FROM device_worktrees ORDER BY repo_full_name, branch")
    fun observeAll(): Flow<List<DeviceWorktreeEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: DeviceWorktreeEntity)

    @Query("DELETE FROM device_worktrees WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM device_worktrees")
    suspend fun clear()
}

@Dao
interface ElectricOffsetDao {
    @Query("SELECT * FROM electric_offsets WHERE shape = :shape LIMIT 1")
    suspend fun get(shape: String): ElectricOffsetEntity?

    // Reactive "has this shape reached up-to-date at least once" — is_live flips
    // true when the initial snapshot completes (even for a zero-row shape). Null
    // until the first offset row is written. Lets the UI tell "still doing the
    // initial sync" apart from "genuinely empty account".
    @Query("SELECT is_live FROM electric_offsets WHERE shape = :shape LIMIT 1")
    fun observeIsLive(shape: String): Flow<Boolean?>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: ElectricOffsetEntity)

    // No per-shape delete: dropping the cursor is how a refetch used to start,
    // and it blanked the table until the snapshot landed. A refetch is now
    // requested by upserting the row with needs_refetch = true (EXP-264).

    @Query("DELETE FROM electric_offsets")
    suspend fun clear()
}

/**
 * #EXP-1990 (agent-settings.json `groupChat`, [com.exponential.app.domain.AgentSettings.agentChatOf]):
 * the viewer's chat with an agent (raw rows): the agent's group chat root
 * (`agents.group_chat_id`) when it is synced, none when it names a root this
 * install does not sync (never the viewer's old conversation); with no group
 * chat the root with that agent [userId] started. Every lookup of "my chat
 * with this agent" outside a list fold goes through here.
 */
suspend fun ExponentialDatabase.agentChat(agentId: String, userId: String?): SessionEntity? =
    agentChatLookup(
        agentId = agentId,
        userId = userId,
        groupChatId = { agentDefinitionDao().getById(it)?.groupChatId },
        byId = { sessionDao().getById(it) },
        own = { agent, user -> sessionDao().agentConversation(agent, user) },
    )

/** [agentChat]'s rule over its three reads (unit-tested without Room). */
internal suspend fun agentChatLookup(
    agentId: String,
    userId: String?,
    groupChatId: suspend (String) -> String?,
    byId: suspend (String) -> SessionEntity?,
    own: suspend (String, String) -> SessionEntity?,
): SessionEntity? {
    val group = groupChatId(agentId)
    if (!group.isNullOrEmpty()) return byId(group)?.takeIf { it.parentId == null }
    if (userId.isNullOrEmpty()) return null
    return own(agentId, userId)
}

/** #EXP-2171: the synced `repositories` shape (a team's repositories). */
@Dao
interface RepositoryDao {
    @Query("SELECT * FROM repositories ORDER BY sort_order, full_name COLLATE NOCASE, id")
    fun observeAll(): Flow<List<RepositoryEntity>>

    @Query("SELECT * FROM repositories WHERE team_id = :teamId ORDER BY sort_order, full_name COLLATE NOCASE, id")
    fun observeByTeam(teamId: String): Flow<List<RepositoryEntity>>

    @Query("SELECT * FROM repositories WHERE id = :id LIMIT 1")
    fun observeById(id: String): Flow<RepositoryEntity?>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: RepositoryEntity)

    @Query("DELETE FROM repositories WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM repositories")
    suspend fun clear()
}

// #EXP-2329: the team design systems (Settings › Design systems), their
// published versions (document-less) and the team / repository defaults.
@Dao
interface DesignSystemDao {
    @Query("SELECT * FROM design_systems WHERE team_id = :teamId")
    fun observeByTeam(teamId: String): Flow<List<DesignSystemEntity>>

    /** #EXP-2773: every team's systems (the Teams tab's items). */
    @Query("SELECT * FROM design_systems")
    fun observeAll(): Flow<List<DesignSystemEntity>>

    @Query("SELECT * FROM design_systems WHERE id = :id LIMIT 1")
    fun observeById(id: String): Flow<DesignSystemEntity?>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: DesignSystemEntity)

    @Query("DELETE FROM design_systems WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM design_systems")
    suspend fun clear()
}

@Dao
interface DesignSystemVersionDao {
    /** #EXP-2772: a repository's pinned version number (the + menu's Design default). */
    @Query("SELECT * FROM design_system_versions WHERE team_id = :teamId")
    fun observeByTeam(teamId: String): Flow<List<DesignSystemVersionEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: DesignSystemVersionEntity)

    @Query("DELETE FROM design_system_versions WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM design_system_versions")
    suspend fun clear()
}

@Dao
interface DesignSystemDefaultDao {
    @Query("SELECT * FROM design_system_defaults WHERE team_id = :teamId")
    fun observeByTeam(teamId: String): Flow<List<DesignSystemDefaultEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: DesignSystemDefaultEntity)

    @Query("DELETE FROM design_system_defaults WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM design_system_defaults")
    suspend fun clear()
}

/** #EXP-2369: one cloud device's busy-session count ([CloudDeviceDao.observeBusySessions]). */
data class CloudBusyCount(val deviceRowId: String, val busy: Int)

/**
 * #EXP-2372 (cloud-device.json `firstPromptCases`): a cloud device's starter
 * repository ([CloudDeviceDao.observeStarters]): its team's slug (the remote
 * `exp://<team>/hello`), the device's machine id and how many sessions (ended
 * ones count) ran on it.
 */
data class CloudStarterRow(
    val cloudId: String,
    val repositoryId: String,
    val teamId: String,
    val teamSlug: String?,
    val machineId: String?,
    val sessions: Int,
)

/** #EXP-2363: the synced `cloud_devices` shape (the member's cloud device). */
@Dao
interface CloudDeviceDao {
    @Query("SELECT * FROM cloud_devices ORDER BY created_at, id")
    fun observeAll(): Flow<List<CloudDeviceEntity>>

    /**
     * #EXP-2369 (`usageRows` Sessions): the busy sessions per cloud device,
     * the server scheduler's count: sessions on its devices row's steer id,
     * not ended, with a running turn or background tasks.
     */
    @Query(
        "SELECT cd.device_row_id AS deviceRowId, COUNT(s.id) AS busy FROM cloud_devices cd " +
            "JOIN devices d ON d.id = cd.device_row_id " +
            "JOIN sessions s ON s.device_id = d.device_id " +
            "WHERE s.status != 'ended' AND (s.busy = 1 OR s.background = 1) " +
            "GROUP BY cd.device_row_id",
    )
    fun observeBusySessions(): Flow<List<CloudBusyCount>>

    /** #EXP-2372: every cloud device whose starter repository is synced ([CloudStarterRow]). */
    @Query(
        "SELECT cd.id AS cloudId, r.id AS repositoryId, r.team_id AS teamId, t.slug AS teamSlug, " +
            "d.device_id AS machineId, " +
            "(SELECT COUNT(*) FROM sessions s WHERE s.device_id = d.device_id) AS sessions " +
            "FROM cloud_devices cd " +
            "JOIN repositories r ON r.id = cd.starter_repository_id " +
            "LEFT JOIN teams t ON t.id = r.team_id " +
            "LEFT JOIN devices d ON d.id = cd.device_row_id",
    )
    fun observeStarters(): Flow<List<CloudStarterRow>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(item: CloudDeviceEntity)

    @Query("DELETE FROM cloud_devices WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM cloud_devices")
    suspend fun clear()
}

/** #EXP-2793: the most of a description [IssueDao.observeAllBrief] keeps. */
const val DESCRIPTION_BRIEF_CHARS = 256

/** Every column of an [IssueEntity], the description cut to [DESCRIPTION_BRIEF_CHARS] (SQLite substr counts characters). */
private const val ISSUE_BRIEF_COLUMNS =
    "id, board_id, number, identifier, title, substr(description, 1, $DESCRIPTION_BRIEF_CHARS) AS description, " +
        "status, status_id, priority, assignee_id, creator_id, source, due_date, sort_order, completed_at, duplicate_of_id, " +
        "estimate, draft_id, assignee_agent_id, creator_agent_id, via_app_id, created_at, updated_at"

-- Custom triggers for Exponential
-- Applied automatically at every app boot (bootstrap-cloud applyCustomSql —
-- bundled via Vite ?raw, every statement idempotent). Manual application is
-- only needed where the app never boots, e.g. CI:
--   docker exec -i exponential-postgres-1 psql -U postgres -d exponential < src/db/out/custom/0001_triggers.sql
-- 19 functions (EXP-1291: the session tree's mirrors replaced the run/thread
-- ones).

-- 1. Auto-update updated_at timestamp on all tables that carry it. Tables
--    with the board_deleted_at / board_archived_at mirror columns (REV2-5,
--    EXP-500) guard the bump with a WHEN clause: the board fan-outs
--    (propagate_board_deleted_at, propagate_board_archived_at) only flip those
--    mirrors, and bumping updated_at there would stamp a whole board's history
--    as freshly edited on restore or unarchive. The ISSUE-CHILD
--    tables among them additionally guard on board_id (REV-49): issues.move's
--    re-point UPDATEs only change board_id, which is bookkeeping too — a move
--    must not stamp every comment/attachment/... as freshly edited. issues
--    itself keeps only the board_deleted_at guard: the move's own UPDATE
--    (board_id + number + identifier) SHOULD bump the issue. App writes never
--    touch board_deleted_at or board_id outside the move re-point, so the
--    guards are no-ops for them.
--    EXP-630: a tracker import must land rows with their SOURCE timestamps.
--    The importer's transaction sets the transaction-local GUC
--    exponential.preserve_timestamps = 'on' (set_config(..., true)); while it
--    is on, this function and bump_issue_updated_at_from_comment (#3) leave
--    updated_at alone. Nothing else in the app sets it; current_setting's
--    missing_ok=true reads NULL (falsy) everywhere else.
CREATE OR REPLACE FUNCTION update_updated_at()
RETURNS TRIGGER AS $$
BEGIN
  IF current_setting('exponential.preserve_timestamps', true) = 'on' THEN
    RETURN NEW;
  END IF;
  NEW.updated_at = now();
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON teams FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON boards FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- #EXP-1797: an issue's own trash/restore (deleted_at) is bookkeeping too: a
-- restored issue must not read as freshly edited.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON issues FOR EACH ROW
  WHEN (NEW.board_deleted_at IS NOT DISTINCT FROM OLD.board_deleted_at
    AND NEW.board_archived_at IS NOT DISTINCT FROM OLD.board_archived_at
    AND NEW.deleted_at IS NOT DISTINCT FROM OLD.deleted_at)
  EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON labels FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON issue_statuses FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON comments FOR EACH ROW
  WHEN (NEW.board_deleted_at IS NOT DISTINCT FROM OLD.board_deleted_at
    AND NEW.board_archived_at IS NOT DISTINCT FROM OLD.board_archived_at
    AND NEW.board_id IS NOT DISTINCT FROM OLD.board_id)
  EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON attachments FOR EACH ROW
  WHEN (NEW.board_deleted_at IS NOT DISTINCT FROM OLD.board_deleted_at
    AND NEW.board_archived_at IS NOT DISTINCT FROM OLD.board_archived_at
    AND NEW.board_id IS NOT DISTINCT FROM OLD.board_id)
  EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON notifications FOR EACH ROW
  WHEN (NEW.board_deleted_at IS NOT DISTINCT FROM OLD.board_deleted_at
    AND NEW.board_archived_at IS NOT DISTINCT FROM OLD.board_archived_at
    AND NEW.board_id IS NOT DISTINCT FROM OLD.board_id)
  EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON fcm_tokens FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON live_activity_follows FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON team_members FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON team_invites FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON issue_subscribers FOR EACH ROW
  WHEN (NEW.board_deleted_at IS NOT DISTINCT FROM OLD.board_deleted_at
    AND NEW.board_archived_at IS NOT DISTINCT FROM OLD.board_archived_at
    AND NEW.board_id IS NOT DISTINCT FROM OLD.board_id)
  EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON issue_events FOR EACH ROW
  WHEN (NEW.board_deleted_at IS NOT DISTINCT FROM OLD.board_deleted_at
    AND NEW.board_archived_at IS NOT DISTINCT FROM OLD.board_archived_at
    AND NEW.board_id IS NOT DISTINCT FROM OLD.board_id)
  EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON issue_relations FOR EACH ROW
  WHEN (NEW.board_deleted_at IS NOT DISTINCT FROM OLD.board_deleted_at
    AND NEW.board_archived_at IS NOT DISTINCT FROM OLD.board_archived_at
    AND NEW.board_id IS NOT DISTINCT FROM OLD.board_id)
  EXECUTE FUNCTION update_updated_at();
-- EXP-1291: the session tree. session_issues + pull_request_issues carry
-- their issue's board context, guarded like every issue-child table (the
-- trash/archive fan-outs and an issue's move only flip bookkeeping).
-- `sessions.shared` re-stamps (an agent moved to another device) fan out to
-- messages without a bump: messages carry no updated_at semantics beyond the
-- answer/consume writes, which go through this trigger.
-- #EXP-1406: a write of last_activity_at alone (the heartbeat's activity, an
-- MCP call, a push) is no sync traffic: last_activity_at sits outside the shape
-- and Electric drops such a change, but a bumped updated_at would reach every
-- member once per session per beat. A writer that means a bump sets it itself.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON sessions FOR EACH ROW
  WHEN (
    OLD.last_activity_at IS NOT DISTINCT FROM NEW.last_activity_at
    OR (to_jsonb(OLD) - 'last_activity_at' - 'updated_at') IS DISTINCT FROM (to_jsonb(NEW) - 'last_activity_at' - 'updated_at')
  )
  EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON messages FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON pull_requests FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- EXP-1610: CI check rows.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON pull_request_checks FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- EXP-1709: the merge train's runs and per-commit checks.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON merge_trains FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON commit_checks FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- #EXP-2580: the flake registry; guarded, the migration suites replay
-- older releases (before 0333) with today's file.
DO $$
BEGIN
  IF to_regclass('ci_flakes') IS NOT NULL THEN
    CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON ci_flakes FOR EACH ROW EXECUTE FUNCTION update_updated_at();
  END IF;
END $$;
-- #EXP-1617: eCode's CI.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON ci_runs FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON ci_jobs FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON ci_secrets FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON session_issues FOR EACH ROW
  WHEN (NEW.board_deleted_at IS NOT DISTINCT FROM OLD.board_deleted_at
    AND NEW.board_archived_at IS NOT DISTINCT FROM OLD.board_archived_at
    AND NEW.board_id IS NOT DISTINCT FROM OLD.board_id
    AND NEW.shared IS NOT DISTINCT FROM OLD.shared)
  EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON pull_request_issues FOR EACH ROW
  WHEN (NEW.board_deleted_at IS NOT DISTINCT FROM OLD.board_deleted_at
    AND NEW.board_archived_at IS NOT DISTINCT FROM OLD.board_archived_at
    AND NEW.board_id IS NOT DISTINCT FROM OLD.board_id)
  EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON repositories FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- NEW-2: agent definitions and prompts.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON agents FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON prompts FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- #EXP-1656: team skills.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON skills FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- #EXP-2328: design systems (a draft edit, a publish, a rename) and the
-- defaults. Guarded: a schema from before migration 0321 (the migration
-- suites replay older releases with today's file) has no such tables.
DO $$
BEGIN
  IF to_regclass('design_systems') IS NOT NULL THEN
    CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON design_systems FOR EACH ROW EXECUTE FUNCTION update_updated_at();
    CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON design_system_defaults FOR EACH ROW EXECUTE FUNCTION update_updated_at();
  END IF;
END $$;
-- VAPP-110: apps (rename, a new head version, trash).
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON apps FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- VAPP-122: an app's records; the app's trash mirror is bookkeeping.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON app_records FOR EACH ROW
  WHEN (NEW.app_deleted_at IS NOT DISTINCT FROM OLD.app_deleted_at)
  EXECUTE FUNCTION update_updated_at();
-- #VAPP-237: an app's webhook secrets (a rotation).
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON app_hooks FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON app_upstream_bindings FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON app_share_links FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- NEW-3: conversations.
-- #EXP-1380: a digest-only write (the trigger below) is no edit of the row.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON conversations FOR EACH ROW WHEN (OLD.digest IS NOT DISTINCT FROM NEW.digest) EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON user_notification_prefs FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON user_voice_settings FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- AOS-4: guarded, a schema before 0364 has no such table.
DO $$ BEGIN
  IF to_regclass('user_model_jobs') IS NOT NULL THEN
    CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON user_model_jobs FOR EACH ROW EXECUTE FUNCTION update_updated_at();
  END IF;
END $$;
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON email_deliveries FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON widget_configs FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON widget_submissions FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON mcp_grants FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON mcp_sign_ins FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON mcp_servers FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- #VAPP-183: the member × app access policy.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON app_access FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON session_reads FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON issue_drafts FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- #FEED-219: every composer's synced draft.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON composer_drafts FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- #EXP-1832: the member's sidebar folders + order.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON sidebar_layout FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON mcp_credentials FOR EACH ROW EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON issue_number_counters FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- device_worktrees guards like the board_deleted_at mirrors: the share
-- fan-out (propagate_device_shared_team, #13) only flips shared_team_ids, and
-- bumping updated_at there would stamp every worktree as freshly reported on
-- share/unshare. `devices` itself deliberately has NO trigger — the devices
-- router stamps updatedAt explicitly (heartbeat writes both timestamps).
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON device_worktrees FOR EACH ROW
  WHEN (NEW.shared_team_ids IS NOT DISTINCT FROM OLD.shared_team_ids)
  EXECUTE FUNCTION update_updated_at();
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON device_commands FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- #EXP-2363: cloud devices. `cloud_devices` guards like device_worktrees: the
-- share mirror (#13b) must not stamp the row as changed. Guarded: a schema
-- from before migration 0323 (the migration suites replay older releases
-- with today's file) has no such tables.
DO $$
BEGIN
  IF to_regclass('cloud_devices') IS NOT NULL THEN
    CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON cloud_devices FOR EACH ROW
      WHEN (NEW.shared_team_ids IS NOT DISTINCT FROM OLD.shared_team_ids)
      EXECUTE FUNCTION update_updated_at();
    CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON cloud_hosts FOR EACH ROW EXECUTE FUNCTION update_updated_at();
    CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON cloud_images FOR EACH ROW EXECUTE FUNCTION update_updated_at();
    CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON cloud_entitlements FOR EACH ROW EXECUTE FUNCTION update_updated_at();
  END IF;
END $$;
-- creem_subscriptions is written from BOTH sides (REV2-70): the app's own seat/
-- plan/team-binding updates and the Better Auth Creem plugin's webhook
-- persistence. The plugin's model declares no updatedAt field, so better-auth's
-- adapter never applies an onUpdate hook to it — app-side stamping alone can
-- never cover the webhook path, which is exactly the path a billing dispute is
-- reconstructed from. The trigger covers both writers.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON creem_subscriptions FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- EXP-630: import jobs are written by the wizard's router and by the worker
-- (heartbeats, progress, terminal states) — one trigger covers both.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON import_jobs FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- #EXP-1713: team imports are written by `imports.create/chunk/commit` and
-- by the sweep (failed, purged) — one trigger covers both.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON imports FOR EACH ROW EXECUTE FUNCTION update_updated_at();
-- FEED-154: device_keys is written by the devices router (pin rotation) and
-- admin.clearDeviceKey — one trigger covers both.
CREATE OR REPLACE TRIGGER update_updated_at BEFORE UPDATE ON device_keys FOR EACH ROW EXECUTE FUNCTION update_updated_at();

-- 2. Auto-generate issue number and identifier per board, allocated from the
--    per-board monotonic counter table issue_number_counters (migration
--    0013). The ON CONFLICT row lock serializes concurrent same-board
--    inserts — the old unlocked SELECT MAX(number)+1 raced under READ
--    COMMITTED and let two inserts commit the same identifier. The counter
--    only ever grows, so deleting the top-numbered issue can never recycle its
--    identifier (old #PREFIX-n mentions and exp/PREFIX-n branches stay
--    unambiguous). The GREATEST clamp self-heals a missing/stale counter row
--    (fresh board, or rows inserted by the pre-counter trigger between
--    `migrate` running and this file being re-applied at boot). The unique
--    index uniq_issues_board_number (migration 0013, renamed in 0032) is the
--    loud backstop: any residual race fails the insert instead of committing
--    a duplicate. Aborted inserts roll the counter back transactionally — a
--    never-committed number being reused is fine.
CREATE OR REPLACE FUNCTION generate_issue_number()
RETURNS TRIGGER AS $$
DECLARE
  next_number integer;
  current_max integer;
  board_prefix text;
BEGIN
  SELECT COALESCE(MAX(number), 0) INTO current_max
  FROM issues
  WHERE board_id = NEW.board_id;

  IF NEW.number IS NOT NULL AND NEW.number > 0 THEN
    -- Import path (EXP-630): the caller supplied a source-system number so
    -- identifiers survive migration (MET-1092 stays MET-1092). Still goes
    -- through the counter upsert so it takes the same row lock as ordinary
    -- inserts, and clamps the counter past the number so nothing allocated
    -- later can collide; uniq_issues_board_number is the loud backstop when
    -- the number is already taken. Ordinary inserts never hit this branch:
    -- drizzle defaults number to 0 and issues.move renumbers via UPDATE.
    INSERT INTO issue_number_counters AS c (board_id, counter)
    VALUES (NEW.board_id, GREATEST(current_max, NEW.number))
    ON CONFLICT (board_id) DO UPDATE
      SET counter = GREATEST(c.counter, current_max, NEW.number);
    next_number := NEW.number;
  ELSE
    INSERT INTO issue_number_counters AS c (board_id, counter)
    VALUES (NEW.board_id, current_max + 1)
    ON CONFLICT (board_id) DO UPDATE
      SET counter = GREATEST(c.counter, current_max) + 1
    RETURNING counter INTO next_number;
  END IF;

  SELECT prefix INTO board_prefix
  FROM boards
  WHERE id = NEW.board_id;

  NEW.number := next_number;
  NEW.identifier := board_prefix || '-' || next_number;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER generate_issue_number BEFORE INSERT ON issues FOR EACH ROW EXECUTE FUNCTION generate_issue_number();

-- 3. Bump issue.updated_at when a comment is created/edited/deleted so the
--    issues Electric shape fires an `updated` event on new discussion (keeps
--    "recently active" ordering honest on every client). The board
--    trash/restore and archive/unarchive fan-outs also UPDATE comment rows,
--    and issues.move re-points their board_id — all bookkeeping,
--    not discussion, so none must bump (each would otherwise amplify a
--    trash/archive/move into one issues-UPDATE per comment, REV-49; the move's
--    own issues UPDATE already bumps the issue exactly once).
CREATE OR REPLACE FUNCTION bump_issue_updated_at_from_comment()
RETURNS TRIGGER AS $$
DECLARE
  target_issue uuid;
BEGIN
  IF (TG_OP = 'UPDATE')
    AND (NEW.board_deleted_at IS DISTINCT FROM OLD.board_deleted_at
      OR NEW.board_archived_at IS DISTINCT FROM OLD.board_archived_at
      OR NEW.board_id IS DISTINCT FROM OLD.board_id) THEN
    RETURN NEW;
  END IF;
  -- EXP-630: an import lands historical comments under their own timestamps;
  -- bumping the issue to now() would stamp a migrated issue as just edited.
  IF current_setting('exponential.preserve_timestamps', true) = 'on' THEN
    IF (TG_OP = 'DELETE') THEN
      RETURN OLD;
    END IF;
    RETURN NEW;
  END IF;
  IF (TG_OP = 'DELETE') THEN
    target_issue := OLD.issue_id;
  ELSE
    target_issue := NEW.issue_id;
  END IF;
  UPDATE issues SET updated_at = now() WHERE id = target_issue;
  IF (TG_OP = 'DELETE') THEN
    RETURN OLD;
  ELSE
    RETURN NEW;
  END IF;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER bump_issue_updated_at_from_comment
  AFTER INSERT OR UPDATE OR DELETE ON comments
  FOR EACH ROW EXECUTE FUNCTION bump_issue_updated_at_from_comment();

-- 4. Auto-populate team_id on issue_labels from the referenced label,
--    so the Electric shape filter on issue_labels can be team-scoped
--    (stable) instead of label-scoped (rewritten on every label add → 409
--    churn → cascading 502s upstream).
CREATE OR REPLACE FUNCTION populate_issue_label_team_id()
RETURNS TRIGGER AS $$
BEGIN
  SELECT team_id INTO NEW.team_id FROM labels WHERE id = NEW.label_id;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER populate_issue_label_team_id
  BEFORE INSERT ON issue_labels
  FOR EACH ROW EXECUTE FUNCTION populate_issue_label_team_id();

-- 5. Auto-populate team_id on issue-child tables from the referenced
--    issue's board, so their Electric shape filters can be team-scoped
--    (stable). issues have no direct team_id, so resolve it via
--    issues → boards (NOT the issue_labels template which reads
--    labels.team_id). A wrong source leaves team_id NULL → NOT NULL
--    violation. INSERT-ONLY on purpose (#EXP-2255, issue-move.json): a
--    cross-team issues.move writes the target's team_id on every child row
--    EXPLICITLY in its transaction, so no UPDATE trigger re-derives it. Guarded on issue_id for the nullable-issue consumers
--    (notifications): an unguarded SELECT-with-no-row would overwrite an
--    explicitly-written team_id with NULL.
CREATE OR REPLACE FUNCTION populate_issue_child_team_id()
RETURNS TRIGGER AS $$
BEGIN
  IF NEW.issue_id IS NOT NULL THEN
    SELECT b.team_id INTO NEW.team_id
    FROM issues i JOIN boards b ON b.id = i.board_id
    WHERE i.id = NEW.issue_id;
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER populate_issue_subscriber_team_id
  BEFORE INSERT ON issue_subscribers
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_team_id();

CREATE OR REPLACE TRIGGER populate_issue_event_team_id
  BEFORE INSERT ON issue_events
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_team_id();

-- issue_relations (EXP-736, the 20th shape): scoped by the SOURCE issue
-- (`issue_id`), so the shared function applies unchanged.
CREATE OR REPLACE TRIGGER populate_issue_relation_team_id
  BEFORE INSERT ON issue_relations
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_team_id();

-- EXP-1291: a thread's issues and a PR's issues are scoped by the issue
-- (the writers refuse an issue of another team; this keeps the column true).
CREATE OR REPLACE TRIGGER populate_session_issue_team_id
  BEFORE INSERT ON session_issues
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_team_id();

CREATE OR REPLACE TRIGGER populate_pull_request_issue_team_id
  BEFORE INSERT ON pull_request_issues
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_team_id();

-- 7. Auto-populate board_id + board_deleted_at + board_archived_at on every
--    issue-child synced table from the referenced issue. The two mirrors track
--    the parent board's deleted_at/archived_at (REV2-5, EXP-500) so the member
--    shapes stay trash- and archive-aware via the STATIC predicates
--    `board_deleted_at IS NULL` + `board_archived_at IS NULL` — the old
--    per-user board-id
--    where clauses rotated every board-scoped shape identity on any board
--    create/trash (Electric where clauses are single-table AND part of the
--    shape identity). Covers every writer (tRPC, widget service, attachment
--    storage, MCP) without touching each insert site; overwrites any
--    explicitly-passed value with issue-derived truth, mirroring the team_id
--    pattern. Issues CAN move between boards (EXP-57, issues.move): the
--    triggers also fire on UPDATE OF board_id (the move's re-point UPDATEs),
--    re-deriving both columns from the already-moved issue row, and the
--    FOR KEY SHARE read below closes the race with a concurrent child insert
--    — it blocks against the move's FOR UPDATE row lock, so the trigger
--    always reads the committed post-move board_id (or commits first, where
--    the move's re-point UPDATEs then heal it). The boards row is
--    deliberately NOT locked: a child insert racing the board-trash fan-out
--    can commit with a stale NULL board_deleted_at, but such a row is
--    invisible on every client (its board/issue are out of sync scope) and
--    purge cascade-deletes it — a benign orphan, not worth the
--    trash-vs-insert lock contention. That reasoning is CHILD-ONLY: the
--    issues table's own mirror populate (#8) DOES lock the boards row,
--    because a stale-NULL issues row is squarely in sync scope (the issues
--    shape filters on board_deleted_at alone) — it would sync everywhere
--    while its board doesn't, then vanish in the 48h purge.
--    issue_labels intentionally has BOTH
--    triggers (team_id from the label, board_id from the issue). Guarded on
--    issue_id like the team_id populate. notifications also carries this trigger
--    (REV-109): issue-less rows — agent_message, session_blocked — keep both
--    NULL and always sync.
--    #EXP-1797: board_deleted_at on a CHILD row means "its container is in
--    the trash": the board's deleted_at OR the issue's own (issues.deleted_at,
--    the issue trash), so every child shape hides a trashed issue's rows with
--    the same static predicate. An issue relation is hidden while EITHER side
--    is trashed. (issues.board_deleted_at itself stays the board's pure
--    mirror; the issues shape filters deleted_at on its own.)
CREATE OR REPLACE FUNCTION populate_issue_child_board_id()
RETURNS TRIGGER AS $$
BEGIN
  IF NEW.issue_id IS NOT NULL THEN
    SELECT i.board_id, coalesce(i.deleted_at, b.deleted_at), b.archived_at
      INTO NEW.board_id, NEW.board_deleted_at, NEW.board_archived_at
    FROM issues i JOIN boards b ON b.id = i.board_id
    WHERE i.id = NEW.issue_id
    FOR KEY SHARE OF i;
    IF TG_TABLE_NAME = 'issue_relations' AND NEW.board_deleted_at IS NULL THEN
      SELECT r.deleted_at INTO NEW.board_deleted_at
      FROM issues r WHERE r.id = NEW.related_issue_id;
    END IF;
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER populate_comment_board_id
  BEFORE INSERT OR UPDATE OF board_id ON comments
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_board_id();

CREATE OR REPLACE TRIGGER populate_attachment_board_id
  BEFORE INSERT OR UPDATE OF board_id ON attachments
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_board_id();

CREATE OR REPLACE TRIGGER populate_issue_event_board_id
  BEFORE INSERT OR UPDATE OF board_id ON issue_events
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_board_id();

CREATE OR REPLACE TRIGGER populate_issue_subscriber_board_id
  BEFORE INSERT OR UPDATE OF board_id ON issue_subscribers
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_board_id();

CREATE OR REPLACE TRIGGER populate_issue_label_board_id
  BEFORE INSERT OR UPDATE OF board_id ON issue_labels
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_board_id();

CREATE OR REPLACE TRIGGER populate_issue_relation_board_id
  BEFORE INSERT OR UPDATE OF board_id ON issue_relations
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_board_id();

CREATE OR REPLACE TRIGGER populate_notification_board_id
  BEFORE INSERT OR UPDATE OF board_id ON notifications
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_board_id();

-- EXP-1291: session_issues + pull_request_issues are issue children too
-- (the shapes' static trash/archive predicates).
CREATE OR REPLACE TRIGGER populate_session_issue_board_id
  BEFORE INSERT OR UPDATE OF board_id ON session_issues
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_board_id();

CREATE OR REPLACE TRIGGER populate_pull_request_issue_board_id
  BEFORE INSERT OR UPDATE OF board_id ON pull_request_issues
  FOR EACH ROW EXECUTE FUNCTION populate_issue_child_board_id();

-- 7b. EXP-1291: an issue's MOVE (issues.move re-points board_id) re-points
--     the session-tree children here, so no writer has to know them: the
--     UPDATE OF board_id fires their populate triggers above, which re-derive
--     both mirrors from the already-moved issue.
CREATE OR REPLACE FUNCTION propagate_issue_board_to_session_children()
RETURNS TRIGGER AS $$
BEGIN
  UPDATE session_issues SET board_id = NEW.board_id
    WHERE issue_id = NEW.id AND board_id IS DISTINCT FROM NEW.board_id;
  UPDATE pull_request_issues SET board_id = NEW.board_id
    WHERE issue_id = NEW.id AND board_id IS DISTINCT FROM NEW.board_id;
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER propagate_issue_board_to_session_children
  AFTER UPDATE OF board_id ON issues
  FOR EACH ROW
  WHEN (OLD.board_id IS DISTINCT FROM NEW.board_id)
  EXECUTE FUNCTION propagate_issue_board_to_session_children();

-- 7c. EXP-1291: the session tree's visibility mirrors (ONE rule ×4: shared
--     OR the starter). Every child table carries them so its shape stays
--     single-table; the session row is the truth, read at insert (a thread's
--     visibility is stamped at creation and only an agent's device move
--     re-stamps it, which the app fans out itself). A thread's issues take
--     their ROOT's; a message takes its session's root/team/shared/starter.
CREATE OR REPLACE FUNCTION populate_session_issue_visibility()
RETURNS TRIGGER AS $$
BEGIN
  SELECT s.shared, s.user_id INTO NEW.shared, NEW.owner_id
  FROM sessions s
  WHERE s.id = NEW.session_id;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER populate_session_issue_visibility
  BEFORE INSERT ON session_issues
  FOR EACH ROW EXECUTE FUNCTION populate_session_issue_visibility();

-- NEW-8: a row names only its conversation; the visibility mirrors come
-- from the conversation's session (kind `session`, one each). A conversation
-- without a session (dm/channel) keeps the values the app wrote.
CREATE OR REPLACE FUNCTION populate_message_session_mirrors()
RETURNS TRIGGER AS $$
DECLARE
  src record;
BEGIN
  SELECT s.root_id, s.team_id, s.shared, s.user_id INTO src
  FROM conversations c
  JOIN sessions s ON s.id = c.session_id
  WHERE c.id = NEW.conversation_id;
  IF FOUND THEN
    NEW.root_id := src.root_id;
    NEW.team_id := src.team_id;
    NEW.shared := src.shared;
    NEW.owner_id := src.user_id;
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER populate_message_session_mirrors
  BEFORE INSERT ON messages
  FOR EACH ROW EXECUTE FUNCTION populate_message_session_mirrors();

-- session-brief.json FORWARDED ISSUES: `issue_brief` is kept only until the
-- message is consumed, on whatever path that happens: the same row version
-- that carries `consumed_at` no longer carries the text. Only where
-- `forwarded_issue_ids` names the issues (it is composed from them again); a
-- message older than that column keeps its text.
CREATE OR REPLACE FUNCTION clear_issue_brief()
RETURNS TRIGGER AS $$
BEGIN
  NEW.issue_brief := NULL;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER clear_issue_brief
  BEFORE INSERT OR UPDATE ON messages
  FOR EACH ROW
  WHEN (NEW.consumed_at IS NOT NULL AND NEW.forwarded_issue_ids IS NOT NULL AND NEW.issue_brief IS NOT NULL)
  EXECUTE FUNCTION clear_issue_brief();

-- NEW-3: every session owns ONE conversation of kind `session`
-- (`conversations.session_id`), created with the row; its visibility
-- mirrors (`shared`, `owner_id`, `team_id`) are the session's, stamped at
-- insert and kept in step below (an agent's device move re-stamps `shared`,
-- an account deletion hands `user_id` over). Idempotent: a conversation
-- inserted by the app first is kept.
CREATE OR REPLACE FUNCTION create_session_conversation()
RETURNS TRIGGER AS $$
BEGIN
  INSERT INTO conversations (id, team_id, kind, session_id, shared, owner_id)
  VALUES (gen_random_uuid(), NEW.team_id, 'session', NEW.id, NEW.shared, NEW.user_id)
  ON CONFLICT (session_id) DO NOTHING;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER create_session_conversation
  AFTER INSERT ON sessions
  FOR EACH ROW EXECUTE FUNCTION create_session_conversation();

CREATE OR REPLACE FUNCTION sync_session_conversation_mirrors()
RETURNS TRIGGER AS $$
BEGIN
  UPDATE conversations SET shared = NEW.shared, owner_id = NEW.user_id
    WHERE session_id = NEW.id
      AND (shared IS DISTINCT FROM NEW.shared OR owner_id IS DISTINCT FROM NEW.user_id);
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER sync_session_conversation_mirrors
  AFTER UPDATE OF shared, user_id ON sessions
  FOR EACH ROW
  WHEN (OLD.shared IS DISTINCT FROM NEW.shared OR OLD.user_id IS DISTINCT FROM NEW.user_id)
  EXECUTE FUNCTION sync_session_conversation_mirrors();

-- #EXP-1380: THE list digest of a conversation (`conversations.digest`):
-- exactly the messages the list's rules read (the title's first prompt, the
-- preview, the waiting question/plan, the newest agent time and the newest
-- 100 non-event agent times), so the web list never syncs a transcript.
-- Mirrors domain-contract `conversationDigest` (chats.ts; chats.test.ts
-- locks that the rules answer the same over it). Times are millisecond ISO
-- strings (two messages inside one millisecond order by the microsecond
-- here, by id there); text is cut to 500 characters (code points). The
-- first prompt's body starts at its first usable line (`digestFirstBody`:
-- the blank / image lines the title rule skips are dropped BEFORE the cut),
-- so the title reads the same line as over the whole message; every other
-- text drops its leading blank / image-only lines (`digestText`) likewise.
-- EXP-1458: a SEALED body (`exp-sealed:` envelope) is kept whole, never cut
-- (clients open it, then apply the line / length rules); a sealed card is
-- copied whole (its clear fields + `sealed`).
CREATE OR REPLACE FUNCTION conversation_digest_ms(at timestamptz)
RETURNS text AS $$
  SELECT to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"')
$$ LANGUAGE sql IMMUTABLE;

-- JS `String.prototype.trim`'s whitespace (a line never holds a \n).
-- #FEED-256 (transcript-grouping.json `blank.codePoints`): the characters a
-- BLANK body is made of (whitespace + the invisible format characters); a
-- body that btrims to '' with them is no message (never a preview).
CREATE OR REPLACE FUNCTION conversation_digest_blank()
RETURNS text AS $$
  SELECT E'\t\n\x0B\f\r ' || U&'\0085\00A0\00AD\1680\180E\2000\2001\2002\2003\2004\2005\2006\2007\2008\2009\200A\200B\200C\200D\200E\200F\2028\2029\202F\205F\2060\3000\FEFF'
$$ LANGUAGE sql IMMUTABLE;

CREATE OR REPLACE FUNCTION conversation_digest_ws()
RETURNS text AS $$
  SELECT E' \t\r\f\x0B' || U&'\00A0\FEFF\1680\2000\2001\2002\2003\2004\2005\2006\2007\2008\2009\200A\2028\2029\202F\205F\3000'
$$ LANGUAGE sql IMMUTABLE;

-- The 1-based index of a body's first usable line (non-blank once its
-- composer `[Image #N]` markers are gone, not an image embed: session-title
-- `firstLine` / `titleLine`), NULL = none.
CREATE OR REPLACE FUNCTION conversation_digest_first_line_at(body text)
RETURNS integer AS $$
  SELECT min(t.n)::integer
  FROM regexp_split_to_table(body, E'\n') WITH ORDINALITY AS t(line, n),
    LATERAL (SELECT btrim(regexp_replace(btrim(t.line, conversation_digest_ws()),
      E'[ \t]*(\\[Image #[0-9]+\\][ \t]*)+', ' ', 'g'), conversation_digest_ws()) AS l) x
  WHERE x.l <> ''
    AND x.l NOT LIKE '![%'
$$ LANGUAGE sql IMMUTABLE;

-- `digestFirstBody`: the body from its first usable line on.
CREATE OR REPLACE FUNCTION conversation_digest_first_body(body text)
RETURNS text AS $$
  SELECT CASE WHEN k IS NULL OR k <= 1 THEN body
    ELSE array_to_string((string_to_array(body, E'\n'))[k:], E'\n') END
  FROM (SELECT conversation_digest_first_line_at(body) AS k) x
$$ LANGUAGE sql IMMUTABLE;

-- `digestText`: a text from its first line `plainLine` keeps anything of
-- (blank and image-only lines dropped before the cut); none = its first
-- non-blank line.
CREATE OR REPLACE FUNCTION conversation_digest_text(body text)
RETURNS text AS $$
  SELECT CASE
    WHEN x.k IS NOT NULL THEN CASE WHEN x.k <= 1 THEN body ELSE array_to_string(x.lines[x.k:], E'\n') END
    WHEN x.b IS NOT NULL THEN x.lines[x.b]
    ELSE body END
  FROM (SELECT a.lines,
      (SELECT min(i) FROM generate_subscripts(a.lines, 1) i
        WHERE btrim(regexp_replace(a.lines[i], '!\[[^]]*\]\([^)]*\)', '', 'g'), conversation_digest_ws()) <> '') AS k,
      (SELECT min(i) FROM generate_subscripts(a.lines, 1) i
        WHERE btrim(a.lines[i], conversation_digest_ws()) <> '') AS b
    FROM (SELECT string_to_array(body, E'\n') AS lines) a) x
$$ LANGUAGE sql IMMUTABLE;

-- #EXP-2296 (chats.ts `digestPlan`): a plaintext plan card's digest text,
-- read from its PAGES alone (cards hold pages only since the backfill): each
-- page's `## {title}` and text (JS-trimmed, empty = none; pictures left out),
-- blocks and pages joined by a blank line; none = the trimmed title, else ''.
CREATE OR REPLACE FUNCTION conversation_digest_plan(card jsonb)
RETURNS text AS $$
  SELECT COALESCE(
    (SELECT string_agg(b.block, E'\n\n' ORDER BY b.n) FROM (
      SELECT p.n, array_to_string(ARRAY[
          CASE WHEN v.t <> '' THEN '## ' || v.t END,
          CASE WHEN v.x <> '' THEN v.x END], E'\n\n') AS block
      FROM jsonb_array_elements(CASE WHEN jsonb_typeof(card->'pages') = 'array' THEN card->'pages' ELSE '[]'::jsonb END)
        WITH ORDINALITY AS p(page, n),
        LATERAL (SELECT
          btrim(CASE WHEN jsonb_typeof(p.page->'title') = 'string' THEN p.page->>'title' ELSE '' END, conversation_digest_ws() || E'\n') AS t,
          btrim(CASE WHEN jsonb_typeof(p.page->'text') = 'string' THEN p.page->>'text' ELSE '' END, conversation_digest_ws() || E'\n') AS x) v
      WHERE jsonb_typeof(p.page) = 'object') b
     WHERE b.block <> ''),
    btrim(CASE WHEN jsonb_typeof(card->'title') = 'string' THEN card->>'title' ELSE '' END, conversation_digest_ws() || E'\n'))
$$ LANGUAGE sql IMMUTABLE;

-- #EXP-2296: the questions over a plaintext plan's pages (planQuestions).
CREATE OR REPLACE FUNCTION conversation_digest_plan_questions(card jsonb)
RETURNS integer AS $$
  SELECT count(*)::integer
  FROM jsonb_array_elements(CASE WHEN jsonb_typeof(card->'pages') = 'array' THEN card->'pages' ELSE '[]'::jsonb END) AS p(page)
  WHERE jsonb_typeof(p.page) = 'object' AND jsonb_typeof(p.page->'question') = 'object'
    AND jsonb_typeof(p.page->'question'->'id') = 'string' AND jsonb_typeof(p.page->'question'->'prompt') = 'string'
$$ LANGUAGE sql IMMUTABLE;

CREATE OR REPLACE FUNCTION conversation_digest_message(m messages, body text)
RETURNS jsonb AS $$
  SELECT jsonb_build_object(
    'id', m.id,
    'authorKind', m.author_kind::text,
    'authorSessionId', m.author_session_id,
    'body', CASE WHEN starts_with(m.body, 'exp-sealed:') THEN m.body ELSE left(body, 500) END,
    'card', CASE WHEN m.card IS NULL OR jsonb_typeof(m.card) <> 'object' THEN NULL
      WHEN m.card ? 'sealed' THEN m.card
      ELSE jsonb_strip_nulls(jsonb_build_object(
      'kind', m.card->>'kind',
      'question', CASE WHEN jsonb_typeof(m.card->'question') = 'string' THEN left(conversation_digest_text(m.card->>'question'), 500) END,
      'plan', CASE WHEN m.card->>'kind' = 'plan' THEN left(conversation_digest_text(conversation_digest_plan(m.card)), 500) END,
      'title', CASE WHEN jsonb_typeof(m.card->'title') = 'string' THEN left(m.card->>'title', 500) END,
      -- #EXP-2293 (decision-card.json): a paged plan's page and question counts (Needs you's meta).
      'pageCount', CASE WHEN jsonb_typeof(m.card->'pages') = 'array' AND jsonb_array_length(m.card->'pages') > 0 THEN jsonb_array_length(m.card->'pages') END,
      'questionCount', CASE WHEN m.card->>'kind' = 'plan' AND conversation_digest_plan_questions(m.card) > 0 THEN conversation_digest_plan_questions(m.card) END,
      'sessionId', CASE WHEN m.card->>'kind' = 'ask' AND jsonb_typeof(m.card->'sessionId') = 'string' THEN m.card->>'sessionId' END,
      'messageId', CASE WHEN m.card->>'kind' = 'ask' AND jsonb_typeof(m.card->'messageId') = 'string' THEN m.card->>'messageId' END)) END,
    'answeredAt', CASE WHEN m.answered_at IS NULL THEN NULL ELSE conversation_digest_ms(m.answered_at) END,
    'createdAt', conversation_digest_ms(m.created_at))
    -- #EXP-1990 (chats.json `chatPreview`): a person's message names its
    -- author (a clear id, never a name), so a teammate's line never reads `You:`.
    || CASE WHEN m.author_kind = 'user' AND m.author_id IS NOT NULL
      THEN jsonb_build_object('authorId', m.author_id) ELSE '{}'::jsonb END
$$ LANGUAGE sql STABLE;

CREATE OR REPLACE FUNCTION conversation_digest_message(m messages)
RETURNS jsonb AS $$
  SELECT conversation_digest_message(m, conversation_digest_text(m.body))
$$ LANGUAGE sql STABLE;

CREATE OR REPLACE FUNCTION conversation_digest(conv uuid)
RETURNS jsonb AS $$
  -- Each part walks idx_messages_conversation_created and stops early.
  SELECT jsonb_build_object(
    'first', (
      SELECT conversation_digest_message(m, conversation_digest_first_body(m.body)) FROM messages m
      WHERE m.conversation_id = conv
        AND (m.card IS NULL OR jsonb_typeof(m.card) <> 'object')
        AND (m.author_kind = 'user'
          OR (m.author_session_id IS NOT NULL AND m.author_session_id IS DISTINCT FROM
            (SELECT c.session_id FROM conversations c WHERE c.id = conv)))
        AND conversation_digest_first_line_at(m.body) IS NOT NULL
      ORDER BY m.created_at, m.id LIMIT 1),
    'preview', (
      SELECT conversation_digest_message(m) FROM messages m
      WHERE m.conversation_id = conv AND m.author_kind IN ('user', 'agent')
        AND CASE WHEN m.card IS NULL OR jsonb_typeof(m.card) <> 'object' THEN btrim(m.body, conversation_digest_blank()) <> ''
          ELSE m.card->>'kind' IN ('question', 'plan', 'ask', 'picture', 'surface') END
      ORDER BY m.created_at DESC, m.id DESC LIMIT 1),
    'waiting', (
      SELECT conversation_digest_message(m) FROM messages m
      WHERE m.conversation_id = conv AND m.author_kind IN ('user', 'agent')
        AND m.answered_at IS NULL AND jsonb_typeof(m.card) = 'object'
        AND m.card->>'kind' IN ('question', 'plan', 'ask')
      ORDER BY m.created_at DESC, m.id DESC LIMIT 1),
    -- #FEED-191: EVERY waiting card (Needs you lists each), newest first, 20 at most.
    'waits', COALESCE((
      SELECT jsonb_agg(conversation_digest_message(w) ORDER BY w.created_at DESC, w.id DESC) FROM (
        SELECT m.* FROM messages m
        WHERE m.conversation_id = conv AND m.author_kind IN ('user', 'agent')
          AND m.answered_at IS NULL AND jsonb_typeof(m.card) = 'object'
          AND m.card->>'kind' IN ('question', 'plan', 'ask')
        ORDER BY m.created_at DESC, m.id DESC LIMIT 20) w), '[]'::jsonb),
    'agentAt', (
      SELECT conversation_digest_ms(m.created_at) FROM messages m
      WHERE m.conversation_id = conv AND m.author_kind = 'agent'
      ORDER BY m.created_at DESC LIMIT 1),
    'agentTimes', COALESCE((
      SELECT jsonb_agg(conversation_digest_ms(t.created_at) ORDER BY t.created_at, t.id) FROM (
        SELECT m.created_at, m.id FROM messages m
        WHERE m.conversation_id = conv AND m.author_kind = 'agent'
          AND (m.card->>'kind') IS DISTINCT FROM 'event'
        ORDER BY m.created_at DESC, m.id DESC LIMIT 100) t), '[]'::jsonb))
$$ LANGUAGE sql STABLE;

-- Statement-level, so a bulk insert refreshes each conversation once; an
-- unchanged digest writes nothing (no shape churn).
-- #ERR-5: the digest write locks the conversation row and then (the
-- `mirror_conversation_digest` trigger) its session's. App code locks a
-- session row before writing its messages (`lockSessionRows`, an UPDATE of
-- the session), so the conversations' sessions are locked FIRST here, in
-- the same order (depth, then id): a session always before its
-- conversation, never the other way round.
CREATE OR REPLACE FUNCTION refresh_conversation_digests()
RETURNS TRIGGER AS $$
DECLARE
  ids uuid[];
BEGIN
  IF TG_OP = 'INSERT' THEN
    SELECT array_agg(DISTINCT conversation_id) INTO ids FROM new_rows;
  ELSIF TG_OP = 'UPDATE' THEN
    SELECT array_agg(DISTINCT x.id) INTO ids
      FROM (SELECT conversation_id AS id FROM new_rows UNION SELECT conversation_id FROM old_rows) x;
  ELSE
    SELECT array_agg(DISTINCT conversation_id) INTO ids FROM old_rows;
  END IF;
  IF ids IS NULL THEN
    RETURN NULL;
  END IF;
  PERFORM 1 FROM sessions s
    WHERE s.id IN (SELECT c.session_id FROM conversations c WHERE c.id = ANY(ids))
    ORDER BY s.depth, s.id
    FOR NO KEY UPDATE OF s;
  UPDATE conversations c SET digest = d.digest
    FROM (SELECT x.id, conversation_digest(x.id) AS digest FROM unnest(ids) AS x(id)) d
    WHERE c.id = d.id AND c.digest IS DISTINCT FROM d.digest;
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER refresh_conversation_digests_insert
  AFTER INSERT ON messages REFERENCING NEW TABLE AS new_rows
  FOR EACH STATEMENT EXECUTE FUNCTION refresh_conversation_digests();
CREATE OR REPLACE TRIGGER refresh_conversation_digests_update
  AFTER UPDATE ON messages REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
  FOR EACH STATEMENT EXECUTE FUNCTION refresh_conversation_digests();
CREATE OR REPLACE TRIGGER refresh_conversation_digests_delete
  AFTER DELETE ON messages REFERENCING OLD TABLE AS old_rows
  FOR EACH STATEMENT EXECUTE FUNCTION refresh_conversation_digests();

-- Backfill (idempotent, every boot): conversations from before the column
-- (a digest is never NULL once computed, an empty one included).
UPDATE conversations SET digest = conversation_digest(id) WHERE digest IS NULL;
-- #FEED-191: digests from before `waits` gain it (idempotent: every digest
-- written since carries the key).
UPDATE conversations SET digest = conversation_digest(id) WHERE digest IS NOT NULL AND NOT digest ? 'waits';
-- #FEED-256: a digest whose preview is a blank body (a lone U+200B turn
-- stored before the fix) re-reads its preview (idempotent).
UPDATE conversations SET digest = conversation_digest(id)
WHERE digest->'preview' IS NOT NULL AND jsonb_typeof(digest->'preview') = 'object'
  AND (digest->'preview'->'card') IS NOT DISTINCT FROM 'null'::jsonb
  AND btrim(digest->'preview'->>'body', conversation_digest_blank()) = '';

-- Review of #1218: the first prompt's body moved to its first usable line
-- (and cuts count code points): recompute every digest ONCE (the marker
-- function records it; a later boot skips this).
DO $$
BEGIN
  IF to_regprocedure('conversation_digest_rev_2()') IS NULL THEN
    UPDATE conversations c SET digest = d.digest
      FROM (SELECT id, conversation_digest(id) AS digest FROM conversations) d
      WHERE c.id = d.id AND c.digest IS DISTINCT FROM d.digest;
    CREATE FUNCTION conversation_digest_rev_2() RETURNS integer AS 'SELECT 2' LANGUAGE sql IMMUTABLE;
  END IF;
END $$;

-- #EXP-1730 phase A (one-tree model; migration 0266 creates the same): the new columns stay in step with the
-- legacy ones whichever side a writer names, so shipped clients and old
-- server paths keep working while new code reads the new model. Phase B
-- drops these with the legacy columns. Distinct names from the older
-- functions, so an older build's boot SQL never replaces them.

-- messages.session_id <-> messages.conversation_id (fires before
-- populate_message_session_mirrors: trigger names run in order).
CREATE OR REPLACE FUNCTION populate_message_session_id()
RETURNS TRIGGER AS $$
BEGIN
  IF NEW.conversation_id IS NULL AND NEW.session_id IS NOT NULL THEN
    SELECT c.id INTO NEW.conversation_id FROM conversations c WHERE c.session_id = NEW.session_id;
  ELSIF NEW.conversation_id IS NOT NULL THEN
    SELECT c.session_id INTO NEW.session_id FROM conversations c WHERE c.id = NEW.conversation_id;
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER populate_message_session_id
  BEFORE INSERT ON messages
  FOR EACH ROW EXECUTE FUNCTION populate_message_session_id();

-- sessions.digest = its conversation's digest. A digest-only write is no
-- edit of the session (updated_at stays: the watchdog and the lists read it).
CREATE OR REPLACE FUNCTION mirror_conversation_digest()
RETURNS TRIGGER AS $$
DECLARE
  prev text := current_setting('exponential.preserve_timestamps', true);
BEGIN
  PERFORM set_config('exponential.preserve_timestamps', 'on', true);
  UPDATE sessions SET digest = NEW.digest
    WHERE id = NEW.session_id AND digest IS DISTINCT FROM NEW.digest;
  PERFORM set_config('exponential.preserve_timestamps', coalesce(prev, ''), true);
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER mirror_conversation_digest
  AFTER INSERT OR UPDATE OF digest ON conversations
  FOR EACH ROW
  WHEN (NEW.session_id IS NOT NULL AND NEW.digest IS NOT NULL)
  EXECUTE FUNCTION mirror_conversation_digest();

-- agents.defaults <-> agents.device_id/cli/account/model: a write that
-- changes only `defaults` (or an insert without a device) leads with the
-- object; otherwise the columns lead. Either way both end up equal.
-- #EXP-2715: the server writes `defaults` only; the trigger lives until the
-- contract step `0346_drop_agents_legacy_defaults` drops it with the
-- columns (created only while they exist, so a later boot never revives it).
CREATE OR REPLACE FUNCTION sync_agent_defaults()
RETURNS TRIGGER AS $$
BEGIN
  IF (TG_OP = 'INSERT' AND (NEW.device_id IS NULL OR NEW.defaults <> '{}'::jsonb))
    OR (TG_OP = 'UPDATE' AND NEW.defaults IS DISTINCT FROM OLD.defaults
      AND NEW.device_id IS NOT DISTINCT FROM OLD.device_id
      AND NEW.cli IS NOT DISTINCT FROM OLD.cli
      AND NEW.account IS NOT DISTINCT FROM OLD.account
      AND NEW.model IS NOT DISTINCT FROM OLD.model) THEN
    IF NEW.defaults ? 'deviceId' THEN NEW.device_id := coalesce(NEW.defaults->>'deviceId', ''); END IF;
    IF NEW.defaults ? 'cli' THEN NEW.cli := NEW.defaults->>'cli'; END IF;
    IF NEW.defaults ? 'account' THEN NEW.account := NEW.defaults->>'account'; END IF;
    IF NEW.defaults ? 'model' THEN NEW.model := NEW.defaults->>'model'; END IF;
    NEW.device_id := coalesce(NEW.device_id, '');
  END IF;
  NEW.defaults := jsonb_build_object(
    'deviceId', nullif(NEW.device_id, ''),
    'cli', NEW.cli,
    'account', NEW.account,
    'model', NEW.model);
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

DO $$
BEGIN
  IF EXISTS (
    SELECT 1 FROM information_schema.columns
    WHERE table_name = 'agents' AND column_name = 'device_id'
  ) THEN
    CREATE OR REPLACE TRIGGER sync_agent_defaults
      BEFORE INSERT OR UPDATE ON agents
      FOR EACH ROW EXECUTE FUNCTION sync_agent_defaults();
  ELSE
    DROP TRIGGER IF EXISTS sync_agent_defaults ON agents;
    DROP FUNCTION IF EXISTS sync_agent_defaults();
  END IF;
END $$;

-- The pre-EXP-1291 run/thread functions (their tables are gone, so are
-- their triggers): dropped so no stale body lingers.
DROP FUNCTION IF EXISTS populate_thread_item_board_id();
DROP FUNCTION IF EXISTS propagate_session_board_to_thread_items();
DROP FUNCTION IF EXISTS refresh_thread_visibility();
DROP FUNCTION IF EXISTS refresh_thread_visibility_of(uuid);

-- 8. Auto-populate team_id + board_deleted_at + board_archived_at on issues
--    from the parent board (REV2-5, EXP-500). team_id makes the issues shape
--    TEAM-scoped (stable across board create/trash/archive); the two mirrors
--    are the shape's static trash and archive predicates. Writers pass the
--    team_id they already resolved for
--    auth (the column is NOT NULL), but this trigger overwrites with
--    board-derived truth, and re-derives both columns when issues.move
--    re-points board_id (#EXP-2255: a cross-team move changes team_id here
--    too; the move rewrites its child rows' team_id itself). The boards read takes FOR SHARE (REV-49) — unlike #7's
--    child-only unlocked read — so an issue insert/move serializes against a
--    concurrent board trash (a plain UPDATE's FOR NO KEY UPDATE lock; KEY
--    SHARE would NOT conflict with it): without the lock, a create racing a
--    trash could commit a stale-NULL board_deleted_at issue that syncs on
--    every client while its board doesn't, until the purge silently deletes
--    it. Accepted cost: ANY boards UPDATE (rename included) briefly blocks
--    concurrent inserts/moves on that board; concurrent inserts stay
--    share-compatible with each other.
CREATE OR REPLACE FUNCTION populate_issue_board_context()
RETURNS TRIGGER AS $$
BEGIN
  SELECT b.team_id, b.deleted_at, b.archived_at
    INTO NEW.team_id, NEW.board_deleted_at, NEW.board_archived_at
  FROM boards b
  WHERE b.id = NEW.board_id
  FOR SHARE OF b;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER populate_issue_board_context
  BEFORE INSERT OR UPDATE OF board_id ON issues
  FOR EACH ROW EXECUTE FUNCTION populate_issue_board_context();

-- 9. Fan the board's deleted_at out to every child row's board_deleted_at
--    mirror on trash/restore (REV2-5). This turns board trash/restore into
--    INCREMENTAL shape deltas (Electric emits move-out/move-in ops for just
--    the affected board's rows) instead of a where-clause change that rotated
--    all 8 board-scoped shape identities for every member and forced full
--    cross-team resyncs. The cost is one indexed UPDATE per child table,
--    proportional to the trashed board's own history. updated_at is
--    deliberately preserved (the WHEN guards on the update_updated_at
--    triggers above); purge needs no fan-out — it only hard-deletes boards
--    already stamped deleted_at, whose children are already out of scope.
CREATE OR REPLACE FUNCTION propagate_board_deleted_at()
RETURNS TRIGGER AS $$
BEGIN
  UPDATE issues SET board_deleted_at = NEW.deleted_at
    WHERE board_id = NEW.id AND board_deleted_at IS DISTINCT FROM NEW.deleted_at;
  -- #EXP-1797: a child of a trashed ISSUE keeps its issue's deleted_at when
  -- the board is restored (the mirror = the board's OR the issue's trash).
  UPDATE comments c SET board_deleted_at = coalesce(i.deleted_at, NEW.deleted_at)
    FROM issues i
    WHERE c.board_id = NEW.id AND i.id = c.issue_id
      AND c.board_deleted_at IS DISTINCT FROM coalesce(i.deleted_at, NEW.deleted_at);
  UPDATE attachments c SET board_deleted_at = coalesce(i.deleted_at, NEW.deleted_at)
    FROM issues i
    WHERE c.board_id = NEW.id AND i.id = c.issue_id
      AND c.board_deleted_at IS DISTINCT FROM coalesce(i.deleted_at, NEW.deleted_at);
  UPDATE issue_labels c SET board_deleted_at = coalesce(i.deleted_at, NEW.deleted_at)
    FROM issues i
    WHERE c.board_id = NEW.id AND i.id = c.issue_id
      AND c.board_deleted_at IS DISTINCT FROM coalesce(i.deleted_at, NEW.deleted_at);
  UPDATE issue_subscribers c SET board_deleted_at = coalesce(i.deleted_at, NEW.deleted_at)
    FROM issues i
    WHERE c.board_id = NEW.id AND i.id = c.issue_id
      AND c.board_deleted_at IS DISTINCT FROM coalesce(i.deleted_at, NEW.deleted_at);
  UPDATE issue_events c SET board_deleted_at = coalesce(i.deleted_at, NEW.deleted_at)
    FROM issues i
    WHERE c.board_id = NEW.id AND i.id = c.issue_id
      AND c.board_deleted_at IS DISTINCT FROM coalesce(i.deleted_at, NEW.deleted_at);
  UPDATE notifications c SET board_deleted_at = coalesce(i.deleted_at, NEW.deleted_at)
    FROM issues i
    WHERE c.board_id = NEW.id AND i.id = c.issue_id
      AND c.board_deleted_at IS DISTINCT FROM coalesce(i.deleted_at, NEW.deleted_at);
  UPDATE session_issues c SET board_deleted_at = coalesce(i.deleted_at, NEW.deleted_at)
    FROM issues i
    WHERE c.board_id = NEW.id AND i.id = c.issue_id
      AND c.board_deleted_at IS DISTINCT FROM coalesce(i.deleted_at, NEW.deleted_at);
  UPDATE pull_request_issues c SET board_deleted_at = coalesce(i.deleted_at, NEW.deleted_at)
    FROM issues i
    WHERE c.board_id = NEW.id AND i.id = c.issue_id
      AND c.board_deleted_at IS DISTINCT FROM coalesce(i.deleted_at, NEW.deleted_at);
  UPDATE issue_relations c SET board_deleted_at = coalesce(i.deleted_at, r.deleted_at, NEW.deleted_at)
    FROM issues i, issues r
    WHERE c.board_id = NEW.id AND i.id = c.issue_id AND r.id = c.related_issue_id
      AND c.board_deleted_at IS DISTINCT FROM coalesce(i.deleted_at, r.deleted_at, NEW.deleted_at);
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER propagate_board_deleted_at
  AFTER UPDATE ON boards
  FOR EACH ROW
  WHEN (OLD.deleted_at IS DISTINCT FROM NEW.deleted_at)
  EXECUTE FUNCTION propagate_board_deleted_at();

-- 9b. #EXP-1797 (issue-lifecycle.json `trash`): an issue's own trash/restore
--     fans out to its child rows' board_deleted_at mirror (the container's
--     trash: the issue's deleted_at, else its board's), so every child shape
--     hides a trashed issue's comments, files, labels, relations (either
--     side), subscribers, activity, notifications, session and PR links and
--     brings them back on restore, as incremental move-out/move-in deltas.
--     updated_at is preserved (the update_updated_at guards above).
CREATE OR REPLACE FUNCTION propagate_issue_deleted_at()
RETURNS TRIGGER AS $$
DECLARE
  hidden timestamptz;
BEGIN
  SELECT coalesce(NEW.deleted_at, b.deleted_at) INTO hidden
    FROM boards b WHERE b.id = NEW.board_id;
  UPDATE comments SET board_deleted_at = hidden
    WHERE issue_id = NEW.id AND board_deleted_at IS DISTINCT FROM hidden;
  UPDATE attachments SET board_deleted_at = hidden
    WHERE issue_id = NEW.id AND board_deleted_at IS DISTINCT FROM hidden;
  UPDATE issue_labels SET board_deleted_at = hidden
    WHERE issue_id = NEW.id AND board_deleted_at IS DISTINCT FROM hidden;
  UPDATE issue_subscribers SET board_deleted_at = hidden
    WHERE issue_id = NEW.id AND board_deleted_at IS DISTINCT FROM hidden;
  UPDATE issue_events SET board_deleted_at = hidden
    WHERE issue_id = NEW.id AND board_deleted_at IS DISTINCT FROM hidden;
  UPDATE notifications SET board_deleted_at = hidden
    WHERE issue_id = NEW.id AND board_deleted_at IS DISTINCT FROM hidden;
  UPDATE session_issues SET board_deleted_at = hidden
    WHERE issue_id = NEW.id AND board_deleted_at IS DISTINCT FROM hidden;
  UPDATE pull_request_issues SET board_deleted_at = hidden
    WHERE issue_id = NEW.id AND board_deleted_at IS DISTINCT FROM hidden;
  UPDATE issue_relations c SET board_deleted_at = coalesce(i.deleted_at, r.deleted_at, b.deleted_at)
    FROM issues i, issues r, boards b
    WHERE (c.issue_id = NEW.id OR c.related_issue_id = NEW.id)
      AND i.id = c.issue_id AND r.id = c.related_issue_id AND b.id = i.board_id
      AND c.board_deleted_at IS DISTINCT FROM coalesce(i.deleted_at, r.deleted_at, b.deleted_at);
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER propagate_issue_deleted_at
  AFTER UPDATE OF deleted_at ON issues
  FOR EACH ROW
  WHEN (OLD.deleted_at IS DISTINCT FROM NEW.deleted_at)
  EXECUTE FUNCTION propagate_issue_deleted_at();

-- VAPP-122: app records mirror their app's trash (`app_deleted_at`), the
-- app-records shape's static predicate: a trashed app's records leave every
-- client; a restore brings them back. A new record copies the mirror on
-- insert (a write into a trashed app stays invisible). VAPP-187: a new
-- record's author (and last writer) default to its creator.
CREATE OR REPLACE FUNCTION propagate_app_deleted_at()
RETURNS TRIGGER AS $$
BEGIN
  UPDATE app_records SET app_deleted_at = NEW.deleted_at
    WHERE app_id = NEW.id AND app_deleted_at IS DISTINCT FROM NEW.deleted_at;
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER propagate_app_deleted_at
  AFTER UPDATE ON apps
  FOR EACH ROW
  WHEN (OLD.deleted_at IS DISTINCT FROM NEW.deleted_at)
  EXECUTE FUNCTION propagate_app_deleted_at();

-- #VAPP-193: SECURITY DEFINER (search_path pinned): the records service
-- inserts as role `eapps`, which has no grant on `apps`; the mirror read
-- runs as this function's owner (the app's main role).
CREATE OR REPLACE FUNCTION populate_app_record_mirror()
RETURNS TRIGGER AS $$
BEGIN
  SELECT deleted_at INTO NEW.app_deleted_at FROM apps WHERE id = NEW.app_id;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp;

CREATE OR REPLACE TRIGGER populate_app_record_mirror
  BEFORE INSERT ON app_records
  FOR EACH ROW
  EXECUTE FUNCTION populate_app_record_mirror();

-- #VAPP-193: the RLS backstop of the records service (lib/apps/records-service.ts,
-- docs/spec/apps.md §12.2). A NOLOGIN role `eapps` with grants on
-- `app_records` ONLY (no DELETE: deletes are soft); the service switches each
-- records transaction to it (SET LOCAL ROLE) with `eapps.team` + `eapps.apps`
-- set, so a wrong query sees and writes only that team's listed apps. The
-- main role keeps owning the table (owners bypass RLS: the purge, the quota
-- count, cascades, triggers and Electric, a superuser, are unchanged). An
-- unset scope = NULL = no row.
-- Creating the role needs CREATEROLE (or a superuser): without it this
-- block only WARNS, so the rest of this file still applies, and the records
-- service fails closed (SET ROLE eapps errors) until the role exists.
DO $$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'eapps') THEN
    CREATE ROLE eapps NOLOGIN NOINHERIT NOBYPASSRLS;
  END IF;
  IF NOT pg_has_role(current_user, 'eapps', 'SET') THEN
    EXECUTE format('GRANT eapps TO %I', current_user);
  END IF;
  REVOKE ALL ON app_records FROM eapps;
  GRANT SELECT, INSERT, UPDATE ON app_records TO eapps;
  ALTER TABLE app_records ENABLE ROW LEVEL SECURITY;
  DROP POLICY IF EXISTS eapps_scope ON app_records;
  CREATE POLICY eapps_scope ON app_records TO eapps
    USING (
      team_id = NULLIF(current_setting('eapps.team', true), '')::uuid
      AND app_id = ANY (string_to_array(NULLIF(current_setting('eapps.apps', true), ''), ',')::uuid[])
    )
    WITH CHECK (
      team_id = NULLIF(current_setting('eapps.team', true), '')::uuid
      AND app_id = ANY (string_to_array(NULLIF(current_setting('eapps.apps', true), ''), ',')::uuid[])
    );
  -- eApps R3: a write needs `eapps.write = on`, which the service sets only
  -- for a member with write access to the app (app_access; a read-only or a
  -- hidden app's member never writes, whatever the query). RESTRICTIVE: it
  -- narrows eapps_scope; reads are unaffected (SELECT … FOR UPDATE is a
  -- write path and needs it too).
  DROP POLICY IF EXISTS eapps_write_insert ON app_records;
  CREATE POLICY eapps_write_insert ON app_records AS RESTRICTIVE FOR INSERT TO eapps
    WITH CHECK (current_setting('eapps.write', true) = 'on');
  DROP POLICY IF EXISTS eapps_write_update ON app_records;
  CREATE POLICY eapps_write_update ON app_records AS RESTRICTIVE FOR UPDATE TO eapps
    USING (current_setting('eapps.write', true) = 'on')
    WITH CHECK (current_setting('eapps.write', true) = 'on');
  -- #VAPP-215 (R4): a record's history, written in the write's own
  -- transaction under the same role and scope (read + append only: the
  -- 90-day purge runs as the main role).
  REVOKE ALL ON app_record_events FROM eapps;
  GRANT SELECT, INSERT ON app_record_events TO eapps;
  ALTER TABLE app_record_events ENABLE ROW LEVEL SECURITY;
  DROP POLICY IF EXISTS eapps_scope ON app_record_events;
  CREATE POLICY eapps_scope ON app_record_events TO eapps
    USING (
      team_id = NULLIF(current_setting('eapps.team', true), '')::uuid
      AND app_id = ANY (string_to_array(NULLIF(current_setting('eapps.apps', true), ''), ',')::uuid[])
    )
    WITH CHECK (
      team_id = NULLIF(current_setting('eapps.team', true), '')::uuid
      AND app_id = ANY (string_to_array(NULLIF(current_setting('eapps.apps', true), ''), ',')::uuid[])
    );
  DROP POLICY IF EXISTS eapps_write_insert ON app_record_events;
  CREATE POLICY eapps_write_insert ON app_record_events AS RESTRICTIVE FOR INSERT TO eapps
    WITH CHECK (current_setting('eapps.write', true) = 'on');
EXCEPTION WHEN insufficient_privilege THEN
  RAISE WARNING 'eapps: cannot create or grant role eapps (needs CREATEROLE); app records stay unavailable until it exists';
END $$;

-- 9b. The same fan-out for archive/unarchive (EXP-500). Archiving is trash
--     WITHOUT the purge: an archived board and all of its history leave every
--     client's sync scope and every server read surface, and stay that way
--     until an owner unarchives it. Kept as its own function + WHEN clause
--     rather than widened into #9 so each fan-out only rewrites child rows
--     when its OWN column changed — the two markers are independent (a board
--     can be archived and then trashed). Same cost model and the same
--     updated_at preservation (the WHEN guards in #1 cover both mirrors).
CREATE OR REPLACE FUNCTION propagate_board_archived_at()
RETURNS TRIGGER AS $$
BEGIN
  UPDATE issues SET board_archived_at = NEW.archived_at
    WHERE board_id = NEW.id AND board_archived_at IS DISTINCT FROM NEW.archived_at;
  UPDATE comments SET board_archived_at = NEW.archived_at
    WHERE board_id = NEW.id AND board_archived_at IS DISTINCT FROM NEW.archived_at;
  UPDATE attachments SET board_archived_at = NEW.archived_at
    WHERE board_id = NEW.id AND board_archived_at IS DISTINCT FROM NEW.archived_at;
  UPDATE issue_labels SET board_archived_at = NEW.archived_at
    WHERE board_id = NEW.id AND board_archived_at IS DISTINCT FROM NEW.archived_at;
  UPDATE issue_relations SET board_archived_at = NEW.archived_at
    WHERE board_id = NEW.id AND board_archived_at IS DISTINCT FROM NEW.archived_at;
  UPDATE issue_subscribers SET board_archived_at = NEW.archived_at
    WHERE board_id = NEW.id AND board_archived_at IS DISTINCT FROM NEW.archived_at;
  UPDATE issue_events SET board_archived_at = NEW.archived_at
    WHERE board_id = NEW.id AND board_archived_at IS DISTINCT FROM NEW.archived_at;
  UPDATE notifications SET board_archived_at = NEW.archived_at
    WHERE board_id = NEW.id AND board_archived_at IS DISTINCT FROM NEW.archived_at;
  UPDATE session_issues SET board_archived_at = NEW.archived_at
    WHERE board_id = NEW.id AND board_archived_at IS DISTINCT FROM NEW.archived_at;
  UPDATE pull_request_issues SET board_archived_at = NEW.archived_at
    WHERE board_id = NEW.id AND board_archived_at IS DISTINCT FROM NEW.archived_at;
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER propagate_board_archived_at
  AFTER UPDATE ON boards
  FOR EACH ROW
  WHEN (OLD.archived_at IS DISTINCT FROM NEW.archived_at)
  EXECUTE FUNCTION propagate_board_archived_at();

-- 10. Seed the 6 locked builtin issue statuses for every NEW team (EXP-314;
--     the Todo row left with EXP-685, migration 0091 — `unstarted` starts empty).
--     A trigger rather than teams.create code because teams are inserted from
--     TWO places (trpc/teams.ts and bootstrap-cloud's feedback team) and any
--     future path must never produce a team without builtins — the
--     populate_issue_status_id derivation below depends on them. The VALUES
--     rows mirror contract.json's issueStatusDefaults byte-for-byte
--     (parity-locked by apps/web's domain-contract test); the migration 0052
--     backfill covers pre-existing teams with the same rows. ON CONFLICT via
--     uniq_issue_statuses_team_builtin makes re-application harmless.
CREATE OR REPLACE FUNCTION seed_builtin_issue_statuses()
RETURNS TRIGGER AS $$
BEGIN
  INSERT INTO issue_statuses (team_id, category, name, color, sort_order, builtin_key)
  VALUES
    (NEW.id, 'backlog', 'Backlog', '#A1A1AA', 1, 'backlog'),
    (NEW.id, 'started', 'In Progress', '#EAB308', 1, 'in_progress'),
    (NEW.id, 'started', 'In Review', '#22C55E', 2, 'in_review'),
    (NEW.id, 'completed', 'Done', '#3B82F6', 1, 'done'),
    (NEW.id, 'cancelled', 'Cancelled', '#A1A1AA', 1, 'cancelled'),
    (NEW.id, 'duplicate', 'Duplicate', '#A1A1AA', 1, 'duplicate')
  ON CONFLICT DO NOTHING;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER seed_builtin_issue_statuses
  AFTER INSERT ON teams
  FOR EACH ROW EXECUTE FUNCTION seed_builtin_issue_statuses();

-- Heal pass: teams inserted in the window between `migrate` (0052) and this
-- file's (re-)application never fired the trigger above — backfill them on
-- every boot (applyCustomSql re-runs this file), so a gap team can never
-- permanently lack its builtins. Idempotent via the partial unique index.
INSERT INTO issue_statuses (team_id, category, name, color, sort_order, builtin_key)
SELECT t.id, d.category::issue_status_category, d.name, d.color, d.sort_order, d.key::issue_status
FROM teams t
CROSS JOIN (VALUES
  ('backlog', 'backlog', 'Backlog', '#A1A1AA', 1),
  ('in_progress', 'started', 'In Progress', '#EAB308', 1),
  ('in_review', 'started', 'In Review', '#22C55E', 2),
  ('done', 'completed', 'Done', '#3B82F6', 1),
  ('cancelled', 'cancelled', 'Cancelled', '#A1A1AA', 1),
  ('duplicate', 'duplicate', 'Duplicate', '#A1A1AA', 1)
) AS d(key, category, name, color, sort_order)
WHERE NOT EXISTS (
  SELECT 1 FROM issue_statuses s
  WHERE s.team_id = t.id AND s.builtin_key = d.key::issue_status
)
ON CONFLICT DO NOTHING;

-- 11. Derive issues.status_id from the anchor enum for enum-only writers
--     (EXP-314). New clients dual-write {status_id, status}; old clients,
--     pr-sync, MCP tools, the widget service and the desktop launcher's
--     parking write only the `status` enum — this trigger re-anchors
--     status_id to the team's builtin row for them, so the pair can never
--     disagree. On UPDATE it only acts when the enum changed AND status_id
--     was NOT explicitly changed in the same write: an enum-only re-send of
--     the current anchor (old client "picking" the status it already sees)
--     deliberately leaves a custom status in place. Fires AFTER
--     populate_issue_board_context (BEFORE triggers run alphabetically:
--     'populate_issue_b…' < 'populate_issue_s…'), so NEW.team_id is settled.
--     #EXP-2255: a cross-team move that leaves status_id untouched gets the
--     new team's builtin row for its anchor (issues.move writes it anyway). A missing builtin row (pre-seed race) leaves
--     status_id NULL — clients render the anchor fallback; never an error.
CREATE OR REPLACE FUNCTION populate_issue_status_id()
RETURNS TRIGGER AS $$
BEGIN
  IF TG_OP = 'INSERT' THEN
    IF NEW.status_id IS NULL THEN
      SELECT id INTO NEW.status_id FROM issue_statuses
        WHERE team_id = NEW.team_id AND builtin_key = NEW.status;
    END IF;
  ELSE
    IF (NEW.status IS DISTINCT FROM OLD.status
        OR NEW.team_id IS DISTINCT FROM OLD.team_id)
       AND NEW.status_id IS NOT DISTINCT FROM OLD.status_id THEN
      SELECT id INTO NEW.status_id FROM issue_statuses
        WHERE team_id = NEW.team_id AND builtin_key = NEW.status;
    END IF;
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER populate_issue_status_id
  BEFORE INSERT OR UPDATE ON issues
  FOR EACH ROW EXECUTE FUNCTION populate_issue_status_id();

-- 12. (EXP-481) Mirror owner + share onto device_worktrees so the shape's
--     where clause stays single-table and its identity only rotates on
--     team-membership changes (REV2-5 stance — no device-id lists in where
--     clauses). FEED-33: the share is a uuid[] (several teams). #EXP-2305:
--     a desktop shares like a server, so the mirror is the share as is.
CREATE OR REPLACE FUNCTION populate_device_worktree_owner()
RETURNS TRIGGER AS $$
BEGIN
  SELECT d.user_id, d.shared_team_ids
    INTO NEW.user_id, NEW.shared_team_ids
  FROM devices d WHERE d.id = NEW.device_row_id;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER populate_device_worktree_owner
  BEFORE INSERT ON device_worktrees
  FOR EACH ROW EXECUTE FUNCTION populate_device_worktree_owner();

-- 13. (EXP-481) Fan a devices.shared_team_ids change out to the worktree
--     mirrors (the board-trash fan-out pattern): share/unshare becomes
--     incremental move-in/move-out shape deltas, never a where-clause
--     rewrite. Also fires when the kind flips (a device re-registering as
--     desktop must not keep team-scoped mirrors).
CREATE OR REPLACE FUNCTION propagate_device_shared_team()
RETURNS TRIGGER AS $$
BEGIN
  UPDATE device_worktrees
    SET shared_team_ids = NEW.shared_team_ids
    WHERE device_row_id = NEW.id
      AND shared_team_ids IS DISTINCT FROM NEW.shared_team_ids;
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER propagate_device_shared_team
  AFTER UPDATE ON devices
  FOR EACH ROW
  WHEN (OLD.shared_team_ids IS DISTINCT FROM NEW.shared_team_ids
     OR OLD.kind IS DISTINCT FROM NEW.kind)
  EXECUTE FUNCTION propagate_device_shared_team();

-- Heal pass (idempotent, every boot): worktree mirrors for rows written in
-- the migrate→boot gap or under a pre-trigger binary.
UPDATE device_worktrees w
  SET user_id = d.user_id,
      shared_team_ids = d.shared_team_ids
  FROM devices d
  WHERE d.id = w.device_row_id
    AND (w.user_id IS DISTINCT FROM d.user_id
      OR w.shared_team_ids IS DISTINCT FROM d.shared_team_ids);

-- 13b. (#EXP-2363) The cloud_devices shape's share arm, mirrored like the
--      worktrees (#12/#13): a cloud device's row follows its devices row's
--      `shared_team_ids` (set when the guest registers: `device_row_id`),
--      so share/unshare moves it in/out of teammates' shapes incrementally.
CREATE OR REPLACE FUNCTION populate_cloud_device_share()
RETURNS TRIGGER AS $$
BEGIN
  IF NEW.device_row_id IS NULL THEN
    NEW.shared_team_ids := '{}'::uuid[];
  ELSE
    SELECT d.shared_team_ids INTO NEW.shared_team_ids
    FROM devices d WHERE d.id = NEW.device_row_id;
    NEW.shared_team_ids := COALESCE(NEW.shared_team_ids, '{}'::uuid[]);
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- Guarded like #EXP-2363's updated_at triggers (a pre-0323 schema).
DO $$
BEGIN
  IF to_regclass('cloud_devices') IS NOT NULL THEN
    CREATE OR REPLACE TRIGGER populate_cloud_device_share
      BEFORE INSERT OR UPDATE OF device_row_id ON cloud_devices
      FOR EACH ROW EXECUTE FUNCTION populate_cloud_device_share();
  END IF;
END $$;

CREATE OR REPLACE FUNCTION propagate_cloud_device_share()
RETURNS TRIGGER AS $$
BEGIN
  -- A pre-0323 schema has no cloud_devices (the trigger is on devices).
  IF to_regclass('cloud_devices') IS NULL THEN RETURN NULL; END IF;
  UPDATE cloud_devices
    SET shared_team_ids = NEW.shared_team_ids
    WHERE device_row_id = NEW.id
      AND shared_team_ids IS DISTINCT FROM NEW.shared_team_ids;
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER propagate_cloud_device_share
  AFTER UPDATE ON devices
  FOR EACH ROW
  WHEN (OLD.shared_team_ids IS DISTINCT FROM NEW.shared_team_ids)
  EXECUTE FUNCTION propagate_cloud_device_share();

DO $$
BEGIN
  IF to_regclass('cloud_devices') IS NOT NULL THEN
    UPDATE cloud_devices c
      SET shared_team_ids = COALESCE(d.shared_team_ids, '{}'::uuid[])
      FROM devices d
      WHERE d.id = c.device_row_id
        AND c.shared_team_ids IS DISTINCT FROM d.shared_team_ids;
  END IF;
END $$;

-- 14. (REV-37) Mirror each user's sorted team-id set onto users.team_ids so
--     the users shape's where clause is `id = me OR team_ids && {my teams}` —
--     bounded by the CALLER's team count. The old clause enumerated every
--     readable co-member id, so its URL grew with instance size until it
--     tripped Electric's ~10KB request-line limit (414 → the users shape
--     died on every client at once). Sorted array => deterministic value;
--     the column is filter-only (excluded from the shape allowlist, the
--     device_worktrees mirror precedent), and a co-member joining/leaving a
--     team becomes an incremental move-in/move-out delta instead of a
--     where-clause rewrite. The FOR UPDATE pre-lock (its own statement, so
--     the recompute starts on a post-wait snapshot) serializes concurrent
--     recomputes for the same user: without it, the loser of two concurrent
--     membership writes would recompute from a stale team_members snapshot
--     and drop the winner's team until the next change (the boot heal pass
--     below is the backstop either way). users.updated_at is app-stamped
--     (better-auth; no update_updated_at trigger on users), so mirror writes
--     never restamp it. UPDATE OF user_id/team_id is belt-and-braces — no
--     writer re-points membership rows today. A deleted user's cascade fires
--     this per removed membership row; the users row is already gone, so the
--     lock+recompute match nothing (harmless no-op).
CREATE OR REPLACE FUNCTION sync_user_team_ids()
RETURNS TRIGGER AS $$
BEGIN
  IF TG_OP IN ('INSERT', 'UPDATE') THEN
    PERFORM 1 FROM users WHERE id = NEW.user_id FOR UPDATE;
    UPDATE users u SET team_ids = (
      SELECT COALESCE(array_agg(tm.team_id ORDER BY tm.team_id), '{}')
      FROM team_members tm WHERE tm.user_id = NEW.user_id
    ) WHERE u.id = NEW.user_id;
  END IF;
  IF TG_OP = 'DELETE'
     OR (TG_OP = 'UPDATE' AND NEW.user_id IS DISTINCT FROM OLD.user_id) THEN
    PERFORM 1 FROM users WHERE id = OLD.user_id FOR UPDATE;
    UPDATE users u SET team_ids = (
      SELECT COALESCE(array_agg(tm.team_id ORDER BY tm.team_id), '{}')
      FROM team_members tm WHERE tm.user_id = OLD.user_id
    ) WHERE u.id = OLD.user_id;
  END IF;
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER sync_user_team_ids
  AFTER INSERT OR DELETE OR UPDATE OF user_id, team_id ON team_members
  FOR EACH ROW EXECUTE FUNCTION sync_user_team_ids();

-- Heal pass (idempotent, every boot): membership mirrors for rows written in
-- the migrate→boot gap or under a pre-trigger binary. The IS DISTINCT FROM
-- guard keeps a routine boot from rewriting (and Electric-churning) every
-- users row.
UPDATE users u
  SET team_ids = COALESCE(sub.ids, '{}')
  FROM (
    SELECT u2.id, (SELECT array_agg(tm.team_id ORDER BY tm.team_id)
                     FROM team_members tm WHERE tm.user_id = u2.id) AS ids
    FROM users u2
  ) sub
  WHERE u.id = sub.id AND u.team_ids IS DISTINCT FROM COALESCE(sub.ids, '{}');

-- 15. (REV-12) creem_subscriptions.creem_subscription_id is IMMUTABLE once
--     set. The Creem plugin's webhook persistence (updateSubscriptionFromEvent
--     in @creem_io/better-auth) falls back to matching by creem_customer_id
--     when its id lookup misses — exactly the out-of-order window where a
--     subscription.* event for a NEW subscription lands before its
--     checkout.completed — and then writes the new id onto whatever row it
--     found. That RE-KEYS the customer's existing subscription row: the old
--     subscription (still charging at Creem) loses its local row, so
--     getTeamPlan drops its team to Free, the REV2-30 duplicate guard sees one
--     merged row instead of two live ones, and the team-delete gate and admin
--     console go blind to the charge. Raising aborts only that misdirected
--     UPDATE (the plugin catches and logs it); the new subscription still gets
--     its own row immediately from the bind-path upsert keyed strictly by
--     creem_subscription_id (lib/billing/creem-binding.ts), and its
--     checkout.completed heals the full row data when it lands. Setting the
--     key on a row that never had one (NULL) stays allowed — that is creation,
--     not theft; uniq_creem_subscriptions_creem_subscription_id (migration
--     0071) backstops one-row-per-subscription.
CREATE OR REPLACE FUNCTION reject_creem_subscription_rekey()
RETURNS TRIGGER AS $$
BEGIN
  RAISE EXCEPTION 'creem_subscriptions.creem_subscription_id is immutable once set (row %: % -> %)',
    OLD.id, OLD.creem_subscription_id, NEW.creem_subscription_id;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER reject_creem_subscription_rekey
  BEFORE UPDATE OF creem_subscription_id ON creem_subscriptions
  FOR EACH ROW
  WHEN (OLD.creem_subscription_id IS NOT NULL
    AND NEW.creem_subscription_id IS DISTINCT FROM OLD.creem_subscription_id)
  EXECUTE FUNCTION reject_creem_subscription_rekey();

-- 16. (FEED-33) devices.shared_team_ids is a uuid[] (a device shared with
--     several teams), and an array column carries no foreign key: this is
--     the `ON DELETE SET NULL` the old single shared_team_id column had.
--     Deleting a team strips its id from every device's share set; #13 fans
--     the change out to the worktree mirrors. Membership removal is handled
--     in the router (teamMembers.remove), where the kill fan-out lives.
CREATE OR REPLACE FUNCTION unshare_deleted_team()
RETURNS TRIGGER AS $$
BEGIN
  UPDATE devices
    SET shared_team_ids = array_remove(shared_team_ids, OLD.id)
    WHERE shared_team_ids @> ARRAY[OLD.id];
  -- #EXP-2305 (device-sharing.json): and from every runner's CI teams
  -- (`runner.enabled` follows the set).
  UPDATE devices
    SET runner_team_ids = array_remove(runner_team_ids, OLD.id),
        runner = CASE WHEN runner IS NULL THEN NULL
          ELSE jsonb_set(runner, '{enabled}', to_jsonb(cardinality(array_remove(runner_team_ids, OLD.id)) > 0)) END
    WHERE runner_team_ids @> ARRAY[OLD.id];
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER unshare_deleted_team
  AFTER DELETE ON teams
  FOR EACH ROW EXECUTE FUNCTION unshare_deleted_team();

-- 16b. (#EXP-2161) devices.assistant_team_ids is always a subset of
--     shared_team_ids (an unshare, a deleted team, a kind flip drop the
--     opt-in with the share, whichever path wrote it), and a member SPACE
--     (space_host_id set) is never shared, never opted in, never the default
--     and always a server.
CREATE OR REPLACE FUNCTION clamp_device_assistant_teams()
RETURNS TRIGGER AS $$
BEGIN
  IF NEW.space_host_id IS NOT NULL THEN
    NEW.kind := 'server';
    NEW.shared_team_ids := '{}'::uuid[];
    NEW.assistant_team_ids := '{}'::uuid[];
    NEW.runner_team_ids := '{}'::uuid[];
    NEW.is_default := false;
  ELSIF cardinality(NEW.assistant_team_ids) > 0 THEN
    NEW.assistant_team_ids := (
      SELECT COALESCE(array_agg(DISTINCT s.id ORDER BY s.id), '{}')
      FROM unnest(NEW.assistant_team_ids) AS s(id)
      WHERE NEW.kind = 'server' AND s.id = ANY(NEW.shared_team_ids));
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER clamp_device_assistant_teams
  BEFORE INSERT OR UPDATE ON devices
  FOR EACH ROW EXECUTE FUNCTION clamp_device_assistant_teams();

-- Heal pass (idempotent, every boot): opt-ins a pre-trigger binary left.
UPDATE devices SET updated_at = updated_at
  WHERE cardinality(assistant_team_ids) > 0 AND NOT (assistant_team_ids <@ shared_team_ids AND kind = 'server');

-- Heal pass (idempotent, every boot): shares left pointing at teams deleted
-- in the migrate→boot gap or under a pre-trigger binary.
UPDATE devices d
  SET shared_team_ids = (
    SELECT COALESCE(array_agg(t.id ORDER BY t.id), '{}')
    FROM unnest(d.shared_team_ids) AS s(id)
    JOIN teams t ON t.id = s.id)
  WHERE EXISTS (
    SELECT 1 FROM unnest(d.shared_team_ids) AS s(id)
    LEFT JOIN teams t ON t.id = s.id
    WHERE t.id IS NULL);

-- #EXP-2171 (repo-page.json `slug`): a repository's route key, unique per
-- team. An insert that names no slug ('' or NULL) takes the name's last
-- segment, slugged ([a-z0-9._-], runs of anything else = one '-'); a clash
-- inside the team takes the whole owner/name slugged, a clash left after
-- that the id's first 8. The migration backfill (0309) is the same rule.
CREATE OR REPLACE FUNCTION repository_slug_part(input text)
RETURNS text AS $$
  SELECT coalesce(nullif(left(trim(both '-' from regexp_replace(lower(input), '[^a-z0-9._-]+', '-', 'g')), 100), ''), 'repo');
$$ LANGUAGE sql IMMUTABLE;

CREATE OR REPLACE FUNCTION populate_repository_slug()
RETURNS TRIGGER AS $$
DECLARE
  candidate text;
BEGIN
  IF NEW.slug IS NOT NULL AND NEW.slug <> '' THEN
    RETURN NEW;
  END IF;
  candidate := repository_slug_part(regexp_replace(NEW.full_name, '^.*/', ''));
  IF EXISTS (SELECT 1 FROM repositories WHERE team_id = NEW.team_id AND slug = candidate AND id <> NEW.id) THEN
    candidate := repository_slug_part(NEW.full_name);
  END IF;
  IF EXISTS (SELECT 1 FROM repositories WHERE team_id = NEW.team_id AND slug = candidate AND id <> NEW.id) THEN
    candidate := left(candidate, 91) || '-' || left(NEW.id::text, 8);
  END IF;
  NEW.slug := candidate;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE TRIGGER populate_repository_slug
  BEFORE INSERT ON repositories
  FOR EACH ROW EXECUTE FUNCTION populate_repository_slug();

-- #EXP-2328 (fixtures/design-systems.json): a PUBLISHED design system version
-- is immutable; no code path updates one, and this refuses it anyway. Only
-- its publisher's foreign key may clear `published_by_id`, once they are gone.
CREATE OR REPLACE FUNCTION design_system_versions_immutable() RETURNS trigger AS $$
DECLARE
  kept record;
BEGIN
  IF OLD.published_by_id IS NOT NULL AND NEW.published_by_id IS NULL
     AND NOT EXISTS (SELECT 1 FROM users WHERE id = OLD.published_by_id) THEN
    kept := NEW;
    kept.published_by_id := OLD.published_by_id;
    IF kept IS NOT DISTINCT FROM OLD THEN
      RETURN NEW;
    END IF;
  END IF;
  RAISE EXCEPTION 'design_system_versions are immutable once published (row %)', OLD.id;
END;
$$ LANGUAGE plpgsql;
DO $$
BEGIN
  IF to_regclass('design_system_versions') IS NOT NULL THEN
    CREATE OR REPLACE TRIGGER design_system_versions_immutable BEFORE UPDATE ON design_system_versions
      FOR EACH ROW EXECUTE FUNCTION design_system_versions_immutable();
  END IF;
END $$;

-- #EXP-2516: a team rename keeps the old slug in `previous_slugs` (so
-- `/t/<old>/…` still redirects and the apps' deep links resolve it), from
-- any writer, a hand SQL edit included. Renaming back to a previous slug
-- drops it from the list (it is current again).
CREATE OR REPLACE FUNCTION teams_previous_slugs() RETURNS trigger AS $$
BEGIN
  IF NEW.slug IS DISTINCT FROM OLD.slug THEN
    NEW.previous_slugs := array_remove(COALESCE(NEW.previous_slugs, '{}'::text[]), NEW.slug);
    IF NOT (OLD.slug = ANY(NEW.previous_slugs)) THEN
      NEW.previous_slugs := array_append(NEW.previous_slugs, OLD.slug);
    END IF;
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;
DO $$
BEGIN
  IF EXISTS (
    SELECT 1 FROM information_schema.columns
    WHERE table_name = 'teams' AND column_name = 'previous_slugs'
  ) THEN
    CREATE OR REPLACE TRIGGER teams_previous_slugs BEFORE UPDATE OF slug ON teams
      FOR EACH ROW EXECUTE FUNCTION teams_previous_slugs();
  END IF;
END $$;

-- #EXP-2767 (renames.json): a board's slug or prefix change keeps the old
-- one in `previous_slugs` / `previous_prefixes` (old `/boards/<slug>` links
-- and `<PREFIX>-<n>` identifiers keep resolving), from any writer, a hand
-- SQL edit included; renaming back drops it from the list. A prefix change
-- rewrites every issue of the board to `<NEW>-<number>` (AFTER, so the new
-- prefix is visible to the generate_issue_number trigger's later inserts).
CREATE OR REPLACE FUNCTION boards_previous_names() RETURNS trigger AS $$
BEGIN
  IF NEW.slug IS DISTINCT FROM OLD.slug THEN
    NEW.previous_slugs := array_remove(COALESCE(NEW.previous_slugs, '{}'::text[]), NEW.slug);
    IF NOT (OLD.slug = ANY(NEW.previous_slugs)) THEN
      NEW.previous_slugs := array_append(NEW.previous_slugs, OLD.slug);
    END IF;
  END IF;
  IF NEW.prefix IS DISTINCT FROM OLD.prefix THEN
    NEW.previous_prefixes := array_remove(COALESCE(NEW.previous_prefixes, '{}'::text[]), NEW.prefix);
    IF NOT (OLD.prefix = ANY(NEW.previous_prefixes)) THEN
      NEW.previous_prefixes := array_append(NEW.previous_prefixes, OLD.prefix);
    END IF;
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;
CREATE OR REPLACE FUNCTION boards_reidentify_issues() RETURNS trigger AS $$
BEGIN
  IF NEW.prefix IS DISTINCT FROM OLD.prefix THEN
    UPDATE issues SET identifier = NEW.prefix || '-' || number
    WHERE board_id = NEW.id AND identifier IS DISTINCT FROM NEW.prefix || '-' || number;
  END IF;
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;
DO $$
BEGIN
  IF EXISTS (
    SELECT 1 FROM information_schema.columns
    WHERE table_name = 'boards' AND column_name = 'previous_prefixes'
  ) THEN
    CREATE OR REPLACE TRIGGER boards_previous_names BEFORE UPDATE OF slug, prefix ON boards
      FOR EACH ROW EXECUTE FUNCTION boards_previous_names();
    CREATE OR REPLACE TRIGGER boards_reidentify_issues AFTER UPDATE OF prefix ON boards
      FOR EACH ROW EXECUTE FUNCTION boards_reidentify_issues();
  END IF;
END $$;

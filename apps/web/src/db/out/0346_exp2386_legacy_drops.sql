-- #EXP-2386 legacy cleanup (floors iOS 0.14.153, Android 0.14.173,
-- desktop/CLI 0.14.195). The column drops (#EXP-2713 session_reads.story_seen_at,
-- #EXP-2715 agents.device_id/cli/account/model) are CONTRACT steps
-- (contract-steps.ts `0346_*`), not statements here.
-- #EXP-2713: only section `team` is left; the server writes nothing else
-- (trpc/sidebar-layout.ts), so the rows go before the CHECK narrows.
DELETE FROM "sidebar_layout" WHERE "section" <> 'team';--> statement-breakpoint
ALTER TABLE "sidebar_layout" DROP CONSTRAINT IF EXISTS "sidebar_layout_section_check";--> statement-breakpoint
ALTER TABLE "sidebar_layout" ADD CONSTRAINT "sidebar_layout_section_check" CHECK (section IN ('team'));--> statement-breakpoint
-- #EXP-2715: the device lookups read `defaults->>'deviceId'`.
DROP INDEX IF EXISTS "idx_agents_device";--> statement-breakpoint
CREATE INDEX IF NOT EXISTS "idx_agents_defaults_device" ON "agents" USING btree ((defaults->>'deviceId'));

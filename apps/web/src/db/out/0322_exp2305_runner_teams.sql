ALTER TABLE "devices" ADD COLUMN "runner_team_ids" uuid[] DEFAULT '{}'::uuid[] NOT NULL;--> statement-breakpoint
CREATE INDEX "idx_devices_runner_teams" ON "devices" USING gin ("runner_team_ids");--> statement-breakpoint
-- #EXP-2305 (device-sharing.json MIGRATION): a runner that was on serves
-- every team its owner is a member of; any other serves none. Spaces never.
UPDATE "devices" d SET "runner_team_ids" = COALESCE((
  SELECT array_agg(m."team_id" ORDER BY m."team_id") FROM "team_members" m WHERE m."user_id" = d."user_id"
), '{}'::uuid[])
WHERE d."space_host_id" IS NULL AND (d."runner"->>'enabled')::boolean IS TRUE;

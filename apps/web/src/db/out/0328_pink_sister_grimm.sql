ALTER TABLE "cloud_devices" ADD COLUMN "starter_team_id" uuid;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD COLUMN "starter_repository_id" uuid;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD CONSTRAINT "cloud_devices_starter_team_id_teams_id_fk" FOREIGN KEY ("starter_team_id") REFERENCES "public"."teams"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD CONSTRAINT "cloud_devices_starter_repository_id_repositories_id_fk" FOREIGN KEY ("starter_repository_id") REFERENCES "public"."repositories"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
-- #EXP-2372: a device whose guest already registered is past the create steps (a running device on a step now shows the progress card).
UPDATE "cloud_devices" SET "step" = NULL WHERE "state" IN ('running', 'suspended') AND "device_row_id" IS NOT NULL AND "step" IS NOT NULL;

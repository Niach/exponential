ALTER TABLE "teams" ADD COLUMN "storage_bonus_gb" integer DEFAULT 0 NOT NULL;--> statement-breakpoint
-- #EXP-2251: the paid-era 'team' comps (feedback at 2.7 GB, acme, siteviewer) become 10 GB of extra free storage, so none is blocked at the switch; 'unlimited' stays.
UPDATE "teams" SET "storage_bonus_gb" = 10, "comp_tier" = NULL WHERE "comp_tier" = 'team';

-- #ERR-40: existing jobs start OUTSIDE the `ci-jobs` shape's window, then the
-- open and the last day's go in: no client ever syncs the whole table.
ALTER TABLE "ci_jobs" ADD COLUMN "recent" boolean DEFAULT false NOT NULL;--> statement-breakpoint
ALTER TABLE "ci_jobs" ALTER COLUMN "recent" SET DEFAULT true;--> statement-breakpoint
UPDATE "ci_jobs" SET "recent" = true WHERE "completed_at" IS NULL OR "completed_at" >= now() - interval '24 hours';--> statement-breakpoint
CREATE INDEX "idx_ci_jobs_recent" ON "ci_jobs" USING btree ("completed_at") WHERE recent;

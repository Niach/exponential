-- #EXP-2724: the run's stored outcome (ci-run.json `runStatus`), so the
-- clients' lists never need a finished run's jobs (the ci-jobs shape keeps
-- only open jobs + the last 24–30 h). Backfill = the rule the clients derived
-- from the jobs: success stays success; a failure is `cancelled` when it has
-- stopped jobs and every one of them was cancelled, else `failure`.
ALTER TABLE "ci_runs" ADD COLUMN "conclusion" varchar(16);--> statement-breakpoint
UPDATE "ci_runs" SET "conclusion" = 'success' WHERE "state" = 'success';--> statement-breakpoint
UPDATE "ci_runs" r SET "conclusion" = CASE
  WHEN EXISTS (
    SELECT 1 FROM "ci_jobs" j
    WHERE j."run_id" = r."id" AND j."status" = 'completed' AND j."conclusion" = 'cancelled'
  ) AND NOT EXISTS (
    SELECT 1 FROM "ci_jobs" j
    WHERE j."run_id" = r."id" AND j."status" = 'completed'
      AND j."conclusion" IN ('failure', 'timed_out', 'action_required', 'startup_failure')
  ) THEN 'cancelled'
  ELSE 'failure'
END
WHERE r."state" = 'failure';

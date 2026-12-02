-- #VAPP-324 CUTOVER (docs/spec/apps-flag-day.md §5): HELD until every native
-- platform's first format 7 build is live and CLIENT_MIN_VERSION_* points at it.
-- Idempotent: only lowercase (format 6) kinds move; `replace(initcap(k), '_', '')`
-- = kindName7 for ^[a-z][a-z0-9_]*$. Revert: §4 D of the doc.
UPDATE "app_records" SET "kind" = replace(initcap("kind"), '_', '') WHERE "kind" ~ '^[a-z][a-z0-9_]*$';--> statement-breakpoint
UPDATE "app_record_events" SET "kind" = replace(initcap("kind"), '_', '') WHERE "kind" ~ '^[a-z][a-z0-9_]*$';--> statement-breakpoint
-- The frozen format 6 packages retire (the versions keep them for a rollback).
UPDATE "apps" SET "package" = NULL, "draft_package" = NULL WHERE "package" IS NOT NULL OR "draft_package" IS NOT NULL;

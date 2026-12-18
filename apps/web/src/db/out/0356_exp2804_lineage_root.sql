-- #EXP-2804: nullable, no default = a catalog-only change (no rewrite, no row
-- locks). Older rows are filled by scripts/backfill-lineage-root.ts in
-- batches; NULL reads as root_id meanwhile.
ALTER TABLE "sessions" ADD COLUMN "lineage_root_id" uuid;
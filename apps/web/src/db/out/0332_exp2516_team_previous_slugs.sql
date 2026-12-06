ALTER TABLE "teams" ADD COLUMN "previous_slugs" text[] DEFAULT '{}'::text[] NOT NULL;--> statement-breakpoint
CREATE INDEX "idx_teams_previous_slugs" ON "teams" USING gin ("previous_slugs");--> statement-breakpoint
-- #EXP-2516: prod's team e891ab20 went `feedback` → `exponential` on 2026-12-05 by a SQL edit (before the trigger existed); keep its old slug so stored links redirect. A no-op wherever that team is absent or `feedback` is a live slug.
UPDATE "teams" SET "previous_slugs" = array_append("previous_slugs", 'feedback') WHERE "id" = 'e891ab20-6354-485f-a4ec-f0369a6de726' AND "slug" <> 'feedback' AND NOT ('feedback' = ANY("previous_slugs")) AND NOT EXISTS (SELECT 1 FROM "teams" "t" WHERE "t"."slug" = 'feedback');

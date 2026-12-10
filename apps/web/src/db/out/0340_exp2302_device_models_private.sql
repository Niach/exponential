ALTER TABLE "devices" ADD COLUMN "models_private" jsonb;--> statement-breakpoint
-- #EXP-2302: reports stored before the split move their `ui` items (report order kept).
UPDATE "devices" SET
  "models_private" = jsonb_build_object('items', COALESCE((SELECT jsonb_agg(e.item ORDER BY e.n) FROM jsonb_array_elements("models"->'items') WITH ORDINALITY AS e(item, n) WHERE e.item->>'kind' = 'ui'), '[]'::jsonb)),
  "models" = jsonb_set("models", '{items}', COALESCE((SELECT jsonb_agg(e.item ORDER BY e.n) FROM jsonb_array_elements("models"->'items') WITH ORDINALITY AS e(item, n) WHERE e.item->>'kind' IS DISTINCT FROM 'ui'), '[]'::jsonb))
WHERE jsonb_typeof("models"->'items') = 'array'
  AND EXISTS (SELECT 1 FROM jsonb_array_elements("models"->'items') AS i(item) WHERE i.item->>'kind' = 'ui');

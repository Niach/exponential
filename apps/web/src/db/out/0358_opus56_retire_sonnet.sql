-- Owner 2026-12-21: Claude Opus 5.6 is the one default (`opus`, contract `codingModel.opusModel`) and Sonnet is
-- retired (`codingModel.retired`: `sonnet` -> `opus`). Every stored `sonnet` pick reads as `opus`: a device's launch
-- defaults (each agent's model, the computer-use model, the genUI model and fallback; the CAS stamp moves so every
-- device converges on the rewritten copy), an agent definition's model, and a live (not ended) session's model + subagent model; an ended row keeps its history
-- (a revival folds it: the server's foldRetiredModel, the device's claude_cli_model).
-- Idempotent: a second run matches nothing.
UPDATE "devices" SET "launch_defaults" = jsonb_set("launch_defaults", '{computerUseModel}', '"opus"'), "launch_defaults_updated_at" = now()
WHERE jsonb_typeof("launch_defaults") = 'object' AND "launch_defaults"->>'computerUseModel' = 'sonnet';
--> statement-breakpoint
UPDATE "devices" SET "launch_defaults" = jsonb_set("launch_defaults", '{genuiModel}', '"opus"'), "launch_defaults_updated_at" = now()
WHERE jsonb_typeof("launch_defaults") = 'object' AND "launch_defaults"->>'genuiModel' = 'sonnet';
--> statement-breakpoint
UPDATE "devices" SET "launch_defaults" = jsonb_set("launch_defaults", '{genuiFallback}', '"opus"'), "launch_defaults_updated_at" = now()
WHERE jsonb_typeof("launch_defaults") = 'object' AND "launch_defaults"->>'genuiFallback' = 'sonnet';
--> statement-breakpoint
UPDATE "devices" SET "launch_defaults" = jsonb_set("launch_defaults", '{agents}', (
  SELECT jsonb_object_agg(e.key, CASE
    WHEN jsonb_typeof(e.value) = 'object' AND e.value->>'model' = 'sonnet' THEN jsonb_set(e.value, '{model}', '"opus"')
    ELSE e.value END)
  FROM jsonb_each("launch_defaults"->'agents') AS e
)), "launch_defaults_updated_at" = now()
WHERE jsonb_typeof("launch_defaults"->'agents') = 'object'
  AND EXISTS (
    SELECT 1 FROM jsonb_each("launch_defaults"->'agents') AS e
    WHERE jsonb_typeof(e.value) = 'object' AND e.value->>'model' = 'sonnet'
  );
--> statement-breakpoint
UPDATE "agents" SET "defaults" = jsonb_set("defaults", '{model}', '"opus"')
WHERE jsonb_typeof("defaults") = 'object' AND "defaults"->>'model' = 'sonnet';
--> statement-breakpoint
UPDATE "sessions" SET "model" = 'opus' WHERE "model" = 'sonnet' AND "status" <> 'ended';
--> statement-breakpoint
UPDATE "sessions" SET "subagent_model" = 'opus' WHERE "subagent_model" = 'sonnet' AND "status" <> 'ended';

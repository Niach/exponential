-- #EXP-2307: `sessions.ultracode` is dropped by the contract step `0329_drop_sessions_ultracode` (contract-steps.ts), with the per-kind sidebar_layout rows (#EXP-2504). Here only the data no release reads: an old device's stored `agents.<cli>.ultracode` launch default (#EXP-2306 stopped writing it; every reader ignores it).
UPDATE "devices" SET "launch_defaults" = jsonb_set("launch_defaults", '{agents}', (
  SELECT jsonb_object_agg(e.key, CASE WHEN jsonb_typeof(e.value) = 'object' THEN e.value - 'ultracode' ELSE e.value END)
  FROM jsonb_each("launch_defaults"->'agents') AS e
))
WHERE jsonb_typeof("launch_defaults"->'agents') = 'object'
  AND EXISTS (
    SELECT 1 FROM jsonb_each("launch_defaults"->'agents') AS e
    WHERE jsonb_typeof(e.value) = 'object' AND e.value ? 'ultracode'
  );

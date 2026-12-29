-- #EXP-2956, once: a computer whose app brought its service, and that merged
-- before `devices.merge` carried the name and the icon (#699), gets both from
-- the app's former device. `into` still has the name its computer gives
-- itself and no icon: neither is its owner's choice. The two are one computer
-- by a sign-in that stands, and by it each is the other's only match. The
-- former device takes the plain name, as `moveLookInTx` leaves it.
WITH "pairs" AS (
  SELECT DISTINCT i."id" AS "into_id", i."label" AS "into_label", i."icon" AS "into_icon", i."caps", i."created_at",
    f."id" AS "from_id", f."label" AS "from_label", f."icon" AS "from_icon", f."last_seen_at"
  FROM "devices" i
  JOIN "device_sign_ins" si ON si."user_id" = i."user_id" AND si."device_id" = i."device_id"
  JOIN "auth_sessions" a ON a."id" = si."sign_in_id" AND a."user_id" = i."user_id"
  JOIN "device_sign_ins" sf ON sf."user_id" = i."user_id" AND sf."sign_in_id" = si."sign_in_id"
  JOIN "devices" f ON f."user_id" = i."user_id" AND f."device_id" = sf."device_id"
  WHERE i."kind" = 'server' AND i."space_host_id" IS NULL AND f."kind" = 'desktop' AND f."space_host_id" IS NULL
), "single" AS (
  SELECT *, count(*) OVER (PARTITION BY "into_id") AS "froms", count(*) OVER (PARTITION BY "from_id") AS "intos" FROM "pairs"
), "names" AS (
  SELECT "into_id", "into_label", "from_id", "from_label", "from_icon" FROM "single" p
  WHERE "froms" = 1 AND "intos" = 1
    AND "caps" @> '["desktop-app", "app-service"]'::jsonb
    AND "created_at" > "last_seen_at" AND "last_seen_at" < now() - interval '90 seconds'
    AND "into_icon" IS NULL AND ("from_label" <> "into_label" OR "from_icon" IS NOT NULL)
    AND EXISTS (SELECT 1 FROM "installs" n WHERE n."device_id" = p."into_id" AND n."kind" = 'daemon' AND n."revoked_at" IS NULL AND n."label" = left(p."into_label", 64))
    AND NOT EXISTS (SELECT 1 FROM "installs" n WHERE n."device_id" = p."from_id" AND n."kind" = 'desktop' AND n."revoked_at" IS NULL)
)
UPDATE "devices" d SET
  "label" = CASE WHEN d."id" = p."from_id" THEN p."into_label" ELSE p."from_label" END,
  "icon" = CASE d."id" WHEN p."into_id" THEN p."from_icon" WHEN p."from_id" THEN NULL ELSE d."icon" END,
  "updated_at" = now()
FROM "names" p
-- The spaces a device hosts read as it (`devices.rename`).
WHERE d."id" IN (p."into_id", p."from_id") OR d."space_host_id" = p."into_id";

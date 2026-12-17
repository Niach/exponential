-- Read-only: the people with an API key now or before, by internal user id,
-- one per line, for `end-sign-ins.ts --people-file`. No name or email.
--   key now    = an API key of any kind today, hidden ones included
--   key before = none today, but a desktop app, CLI, device or daemon on
--                record (each of these made a hidden key). A chat or agent
--                session alone does not count: those run on someone's device
--
--   psql "$DATABASE_URL" -At -v ON_ERROR_STOP=1 -v which=both -f end-sign-ins-people.sql > people.txt
--   which = now | before | both | count (count = the size of each group only)
BEGIN TRANSACTION READ ONLY;
SET LOCAL statement_timeout = '60s';
WITH p AS (
  SELECT u.id,
    EXISTS (SELECT 1 FROM apikeys k WHERE k.reference_id = u.id) AS key_now,
    EXISTS (SELECT 1 FROM user_client_platforms c WHERE c.user_id = u.id AND c.platform IN ('desktop', 'cli'))
      OR EXISTS (SELECT 1 FROM devices d WHERE d.user_id = u.id)
      OR EXISTS (SELECT 1 FROM installs i WHERE i.user_id = u.id AND i.kind IN ('desktop', 'daemon')) AS trace
  FROM users u),
g AS (SELECT id, CASE WHEN key_now THEN 'now' WHEN trace THEN 'before' END AS grp FROM p)
SELECT CASE WHEN :'which' = 'count' THEN 'key ' || grp || ': ' || count(*) ELSE NULL END
FROM g WHERE grp IS NOT NULL AND :'which' = 'count' GROUP BY grp
UNION ALL
SELECT id FROM g WHERE :'which' <> 'count' AND (grp = :'which' OR (:'which' = 'both' AND grp IS NOT NULL));
ROLLBACK;

# hetzner-1 disk

hetzner-1 (75 GB) carries prod web + Postgres, the package repo and GlitchTip
on one disk. On 2026-11-12 GlitchTip's debug-file uploads filled it to 100%
(#ERR-15). What keeps it from filling again:

| What | Where | When |
| --- | --- | --- |
| Upload only what symbolication reads: an ELF with DWARF goes up as its zlib-compressed debug sections (`objcopy --only-keep-debug --compress-debug-sections=zlib`, same build-id, identical lookups in GlitchTip's `symbolic`) | `.github/scripts/glitchtip-debug-files.sh` | every upload |
| Delete upload chunks an hour after the upload (GlitchTip waits 24 h) | Coolify service `glitchtip` → scheduled task `glitchtip-chunks`: `python /ops/glitchtip_maintenance.py chunks` in `worker` | hourly, :07 |
| Keep, per platform (desktop, CLI, iOS, Android, eDE, each on its own), the debug files of the last 2 releases + the version `/api/version` advertises + the floor release (the oldest release at or above `CLIENT_MIN_VERSION_*` from `/api/version`; eDE: the oldest `ede-v*` whose desktop component meets the desktop floor), and nothing below the floor release, even one of the last 2: every floor raise prunes what falls below it (#ERR-40). Unknown files stay; a missing floor refuses the run, and a refused or failed run mails GlitchTip's superusers (#EXP-2147, the rules are the script's docstring) | scheduled task `glitchtip-dif-retention`: `GLITCHTIP_DIF_KEEP=2 python /ops/glitchtip_maintenance.py retention --apply`; also `scripts/release/advert.sh` after every client advert (`glitchtip-retention.sh`) and disk-keeper's first aid | daily, 03:40 UTC; each advert; at 90% |
| Proguard mappings keep a `kind` (#ERR-24: GlitchTip 6.2.6 stores proguard rows without one, and its resolver's `exclude(data__kind__in=…)` then drops every mapping) | scheduled task `glitchtip-proguard-kind` in `postgres`: `UPDATE difs_debuginformationfile SET data = data \|\| '{"kind":"mapping"}' WHERE data->>'symbol_type'='proguard' AND NOT (data ? 'kind')` | every 5 min |
| Alert at 80% used, to a person | prod web's memory watch (`MEMORY_WATCH=on`): `host-disk` at `MEMORY_WATCH_DISK_USED_PERCENT` (80) used, mailed to every instance admin (verified email) + `MEMORY_ALERT_EMAIL`, and to GlitchTip; Coolify → server `hetzner-1`: disk-usage notification threshold 80, mailed to the Coolify team's email notification recipients | every minute (3 in a row), at most one mail a day |
| Build cache ≤ 1 GB, dangling images, the GlitchTip worker's `/tmp/tmp????????` files older than the container's last start (#EXP-2867: a killed worker leaves ~210 MB per try, 7.3 GB by 2026-12-17); at 80% (once an hour) debug-file retention + chunks now; first aid at 90% (debug-file retention + chunks now, unused images > 1 day, journal to 100 MB) | `disk-keeper.sh`, root systemd timer `exp-disk-keeper` (`install-disk-keeper.sh`) | every 15 min |
| Journal ≤ 200 MB | `/etc/systemd/journald.conf.d/exp-size.conf` (`install-disk-keeper.sh`) | always |
| Container logs 3 × 10 MB | `/etc/docker/daemon.json` | always |
| Unused images | Coolify → server `hetzner-1` → Docker cleanup (forced) | daily, 00:00 |

`glitchtip_maintenance.py` reaches the worker as a Coolify file storage
(`/data/coolify/services/<glitchtip>/ops/glitchtip_maintenance.py`, declared
as a bind in the service compose). To change it: edit it here, update the
storage's content in Coolify (Service → worker → Storages, or `coolify service
storage update`), restart the service. Coolify's storages API answered 200 but
kept the old `content` on 2026-11-25: check the host file's sha256 after every
GlitchTip redeploy.

Debug files live in the Hetzner bucket `exponential-glitchtip-c2c2e7` since
2026-12-27 13:13Z, not on the host disk. Service env `AWS_ACCESS_KEY_ID`,
`AWS_SECRET_ACCESS_KEY`, `AWS_STORAGE_BUCKET_NAME` (a key for this bucket
only); `web` and `worker` run with `DJANGO_SETTINGS_MODULE=glitchtip_s3`
(bind `./ops/glitchtip_s3.py`: GlitchTip's own settings plus region, path
style and `AWS_S3_MAX_MEMORY_SIZE`, whose default 0 keeps every download in
RAM). To go back to local files, delete the three `AWS_*` variables as well:
the service's `.env` reaches every container and GlitchTip uses S3 as soon as
it sees them. Files uploaded after the switch exist only in the bucket.

The worker takes one event at a time (#EXP-2867): `VTASKS_INGEST_CONCURRENCY=1`,
`VTASKS_INGEST_BATCH_COUNT=1` (else up to 25 events share one task, and a kill
loses them all) and `MALLOC_ARENA_MAX=1`, `MALLOC_TRIM_THRESHOLD_=131072`,
`MALLOC_MMAP_THRESHOLD_=131072` (else the fourth or fifth macOS crash in a row
still kills it at 2 GB). A macOS crash takes 40-60 s on prod and everything
behind it waits.

GlitchTip's `web` has `mem_limit: 2048m` (#ERR-24): the Android upload
(`sentry-cli upload-proguard`, the legacy `POST files/dsyms/`) parses the
whole R8 mapping inside the web process, ~920 MB RSS for the 190 MB 0.14.161
mapping. At 896m every Android upload from 2026-11-25 on killed the granian
worker (Cloudflare 502, the release went on without its mapping). The chunked
path is no way out: GlitchTip's assemble only opens native archives. A
release whose mapping failed is backfilled with Actions → `glitchtip-symbols`
(product `android`, the tag, and the `SENTRY_PROGUARD_UUID` from its log).

Without `--apply` it only prints what it would delete (per
file, then kept/dropped GiB per platform), from a release machine:

```
scripts/release/glitchtip-retention.sh            # dry run on the host
scripts/release/glitchtip-retention.sh --apply    # what advert.sh runs
DRY_RUN=1 scripts/release/glitchtip-retention.sh  # prints the host command only
```

or on the host: `docker exec worker-<glitchtip> python /ops/glitchtip_maintenance.py retention`.

`GLITCHTIP_DIF_KEEP` (default 2, 3 until 2026-12-22, #EXP-2920) is how many releases stay besides
the advertised one and the floor release. The worker has NO such env var: it is set inline in the scheduled
task's command (#ERR-21), so change it there. Release dates come from
GitHub's release list and the iOS tags' commits, cached for good in
GlitchTip's Django cache (Valkey): a run asks GitHub ~3 times, not ~24. On
2026-12-02 every run was refused by GitHub's 403 rate limit (60 unauthenticated
calls an hour per host IP), so nothing aged out and the disk filled. GitHub
failing now means the cached tags alone (which only keeps more); no cache
either refuses. An optional read-only `GITHUB_TOKEN` in the task's command
lifts the limit. `GLITCHTIP_VERSION_URL` overrides `/api/version`. A refused
or failed run exits 1 (the Coolify task shows failed) and mails GlitchTip's
active superusers through GlitchTip's own mail settings (`EMAIL_URL`).

A build below the floor gets HTTP 426, so its crashes lose only their
symbols; a build between the floor release and the last 2 loses them too.
Steady state per platform: at most 4 releases' debug files (last 2, advertised, floor), fewer when the
floor sits among the last 2 (#ERR-40). Tests:
`python3 .github/hetzner/test_glitchtip_maintenance.py`.

The memory watch (`MEMORY_WATCH=on` on prod web) mails the disk alert at 80%
used to the instance admins. #ERR-40 (13.3 GB free on 2026-11-28) reached
GlitchTip only: the watch mailed `MEMORY_ALERT_EMAIL` alone (unset or
undelivered: nobody got it), and nobody read GlitchTip. Coolify's 80% mail
goes to its team's email notification recipients: keep the owner's address
there and the server's disk-usage notification on.

Budget (2026-12-02, from the build logs of desktop/CLI 0.14.193, eDE 0.2.42,
Android 0.14.165, iOS 0.14.150): a tag uploads only the binary it builds,
each debug id once (sentry-cli skips build-ids GlitchTip has; desktop, CLI
and eDE build distinct binaries, so nothing overlaps), production builds
only. `build-desktop.yml` (`desktop-v*`, `-p app`) uploads `exp-desktop`
alone: the macOS dSYMs of both slices (arm64 + x86_64, 2 × 0.77 GB), the
Windows PDB (0.6 GB) and the Linux debug sections (1.39 GB → 0.29 GB
compressed) ≈ 2.4 GB. `build-cli.yml` (`cli-v*`) uploads `exponential`
alone: its macOS dSYM (~0.3 GB) and the two Linux debug sections (0.76 GB →
0.16 GB each) ≈ 0.6 GB. An eDE release uploads 11 debug files, 2.66 GB →
0.63 GB compressed (`exponential-app` 0.28 GB of it); Android 3 native
libraries + the R8 mapping, iOS 7 dSYMs (< 0.2 GB each). The macOS dSYMs and
the PDB stay whole: GlitchTip reads no compressed Mach-O or PDB, Breakpad
loses inline frames, and the PDB is already built from line tables only (a
stripped PDB drops the line info); a universal dSYM would hold the same two
slices. The lever left: dropping the x86_64 macOS dSYM (0.77 GB a desktop
release; Intel Macs' crashes would lose symbols).

Logs: `journalctl -t exp-disk-keeper`; the scheduled tasks' runs are under the
service's Scheduled Tasks in Coolify (a failure notifies like the disk alert).

# Prod Postgres PITR

Since 2026-11-12 (after a tool-test script hard-deleted 16 prod issues and the
only backup was the nightly dump), prod Postgres (`hqc1ofbam3x5kyxjexwj1oio`,
postgres:17-alpine) archives every WAL segment with WAL-G to Hetzner Object
Storage, so it can be restored to any second of the last 14 days.

| What | Where | When |
| --- | --- | --- |
| WAL archiving: `archive_mode = on`, `archive_command = '/walg/walg-env wal-push %p'`, `archive_timeout = 300` (a quiet DB still ships a segment every 5 min) | Coolify → database → Custom PostgreSQL configuration (`postgres_conf`) | every segment |
| Base backup + prune (`delete before FIND_FULL <now-21d>`; that also drops the base just before the cut, so 21 days keep the last 14 always restorable and nothing older than 28 days) | `pitr-cron.sh base` (this dir; on the host at `/data/walg/pitr-cron.sh`), root crontab `0 1 * * 0`, log `/var/log/walg-pitr.log` | weekly, Sun 01:00 UTC |
| Nightly `pg_dump` | Coolify's scheduled backup (daily 00:00 UTC): the newest kept locally, every one also uploaded to the bucket `exponential-db-backup` (`save_s3`), where Coolify deletes those older than 30 days (`database_backup_retention_days_s3`) | daily |
| Copies made by hand before a change | ONLY in a folder `/data/coolify/backups/databases/root-team-0/manual-<what>/` (or `pre-<what>/`); `pitr-cron.sh manual` deletes each file after 14 days, root crontab `30 1 * * *` | daily |
| Check of all of it | `backup-check.sh` (this dir; on the host in `/data/backup-check/`), root crontab `30 * * * *`, log `/data/backup-check/log` | hourly |

Storage: bucket `exponential-pitr`, prefix `prod/` (`basebackups_005/`,
`wal_005/`), endpoint `https://nbg1.your-objectstorage.com` (same region as
hetzner-1), zstd. About 1.1 GB of WAL a day before compression, DB 285 MB.
Keys: KeePassXC Root > exponential > "Hetzner Object Storage (PITR)" and the
mint `~/.secrets.md`; never committed.

How WAL-G gets into the container: Coolify's API refuses host-path mounts on
databases, so it is a Coolify persistent storage (named volume
`hqc1ofbam3x5kyxjexwj1oio-walg-hqc1ofbam3x5kyxjexwj1oio`, mounted at `/walg`)
holding three files, owned `root:70` (70 = postgres in the alpine image):

- `wal-g`: a STATIC build of WAL-G v3.0.9 (the release binaries are glibc and
  do not run on alpine): `CGO_ENABLED=0 GOEXPERIMENT=jsonv2 go build -trimpath
  -ldflags "-s -w" ./main/pg` in `golang:1.24` with `GOTOOLCHAIN=auto`.
- `walg-env`: the wrapper in this dir (loads `walg.env`, execs `wal-g`).
- `walg.env` (0640, secret): `WALG_S3_PREFIX=s3://exponential-pitr/prod`,
  `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`,
  `AWS_ENDPOINT=https://nbg1.your-objectstorage.com`, `AWS_REGION=nbg1`,
  `AWS_S3_FORCE_PATH_STYLE=true`, `WALG_COMPRESSION_METHOD=zstd`,
  `WALG_UPLOAD_CONCURRENCY=4`, `PGHOST=/var/run/postgresql`,
  `PGUSER=exponential`, `PGDATABASE=exponential`.

`/data/walg/` on the host keeps the master copies; after changing one, copy it
into the volume (`docker volume inspect -f '{{.Mountpoint}}' <volume>`).

Health: `docker exec <pg> psql -U exponential -Atc 'select archived_count,
failed_count, last_failed_wal from pg_stat_archiver'` must show
`failed_count` not growing (a failing archive_command makes `pg_wal` grow on
the host disk). `docker exec -u postgres <pg> /walg/walg-env backup-list`.

## The backup check

`backup-check.sh` sends an error to GlitchTip when the newest nightly copy is 25
hours old or more, or less than half the size of the last good one; when the
database has archived no WAL for 30 minutes; or when the newest base backup is 8
days old. It looks at the copy on the server, not at the one in the bucket. Each
complete run pings a GlitchTip heartbeat monitor, so a check that no longer runs,
or can't deliver its error, raises the alarm too. GlitchTip runs on the same
server: with the whole server down, neither speaks up.

Setting it up:

1. GlitchTip: a project `backups` with an alert "1 event in 5 minutes", uptime
   alerts on, email to the team; in it an uptime monitor of type Heartbeat,
   interval 7200 s (missing for 2 to 4 hours = the alarm).
2. Server: `/data/backup-check/` (0700) with the script and `env` (0600):
   `GLITCHTIP_DSN='http://<key>@<host>/<project>'`,
   `HEARTBEAT_URL='<the monitor's endpoint, with http>'` and
   `GLITCHTIP_CONTAINER='web-<glitchtip>'`. With the container named, both go
   straight to it (port 8000): the public address answers with Cloudflare's login
   page. Run it once by hand, look for the ping in the monitor, then add the
   crontab line.

A copy that is rightly much smaller: delete `/data/backup-check/last-good-size`.

## Restoring to a point in time

Never into the prod container. Into a scratch Postgres (mint or any Docker
host with the keys), then copy out what is needed:

```
docker volume create pitr-restore
M="-v pitr-restore:/var/lib/postgresql/data -v <wal-g>:/usr/local/bin/wal-g:ro \
   -v <walg.env readable by uid 70>:/etc/wal-g/walg.env:ro -v <walg-env wrapper>:/usr/local/bin/walg-env:ro"
# (for a local wrapper, point it at /etc/wal-g/walg.env and /usr/local/bin/wal-g)
docker run --rm $M --entrypoint sh postgres:17-alpine -c 'chown 70:70 /var/lib/postgresql/data && chmod 700 /var/lib/postgresql/data'
docker run --rm -u 70 $M --entrypoint sh postgres:17-alpine -c \
  '/usr/local/bin/walg-env backup-fetch /var/lib/postgresql/data LATEST && touch /var/lib/postgresql/data/recovery.signal'
docker run -d --name pitr-restored $M postgres:17-alpine \
  -c 'restore_command=/usr/local/bin/walg-env wal-fetch %f %p' \
  -c "recovery_target_time=2026-11-12 16:57:40.320022+00" \
  -c recovery_target_action=promote -c archive_mode=off -c wal_level=logical
docker logs pitr-restored | grep 'recovery stopping'   # stops at the target
```

`recovery_target_time` takes Postgres's format (`YYYY-MM-DD HH:MM:SS+00`), not
ISO `T…Z`. Use `backup-fetch <name>` with the newest base backup BEFORE the
target when LATEST is newer than it.

Verified 2026-11-12: a restore to `16:57:40.320022+00` stopped "before commit
of transaction 5837058, time 16:57:40.395376+00"; messages/issues/sessions/
events matched prod's rows at or before the target exactly, and
`devices.last_seen_at` stopped at 16:57:36 while prod had moved on.

## Restarting prod Postgres

Any restart of a DB container can give it a NEW IP on the `coolify` network.
Since #2715 the web app's pool heals on its own: verified on staging on
2026-11-12 by restarting Postgres onto a new IP (172.18.0.3 → .5): db:false
for ~2 s, then ok, same web container, no restart. Electric exits when the DB
hostname briefly stops resolving and comes back through its `unless-stopped`
restart policy within ~30 s (`/api/health` shows electric:false meanwhile).
Before #2715 the web app kept dialing the old IP (`ECONNREFUSED`,
`/api/health` db:false, Coolify's proxy served 503): the PITR go-live restart
cost ~2 min of 503s until the web container was restarted by hand. If that
ever recurs: `docker restart <hzoe7vty…>`, then `/api/health`.
# 504s from "OnePlus8Pro" right after an Android release

On 2026-11-12/13 GlitchTip's android project filled with empty 504s
(`SentryHttpClientException`, ANDROID-4..9, 13, 17) on `/api/auth-config`,
`/api/monitoring/config`, passkey and email-otp, in bursts at 11:51–11:55,
18:33–18:37, 07:40–07:45 and 15:23–15:24 UTC. Not ours:

- Nothing sits in front of Traefik: `app.exponential.at` resolves straight to
  hetzner-1 (A only, no AAAA, no Cloudflare, so no cf-ray). The web app never
  answers 504, and Traefik's own 504 carries a `Gateway Timeout` body; these
  had `Content-Length: 0` and came back in 13–70 ms, faster than the same
  device's 200s (115–490 ms), between successful requests.
- The web container was up and serving other sign-ins in the same seconds. The
  "AbortError" burst in its log is Bun's `The connection was closed.`
  (`ABORT_ERR`; `TIMEOUT_ERR: 23` is only the constant table Bun prints with
  every DOMException): clients hanging up long-polls.
- The device is a Play pre-launch report robot (Firebase Test Lab): 288×448 px
  at density 0.66, 2 CPUs, 4 GB storage, timezone Asia/Singapore, booted
  minutes before, foreground/background every 2–5 s, signed in with the Play
  Console app-access account, sometimes a clock weeks ahead. Each burst
  followed an `android-v*` tag (Play upload) by 30–50 min.

Since 2026-11-13 the Android app reports from a Test Lab device as
environment `prelaunch` and skips its HTTP-error events; filter GlitchTip by
environment `prod` for real users. A device counts as Test Lab when
`Settings.System` `firebase.test.lab = true`, its Build.MODEL is
`OnePlus8Pro`, or its screen is 288×448 px: the robots don't all set the
setting (#ERR-22, 0.14.137+220 reported as `prod`).

# Central logs (`logs.exponential.at`, #EXP-2757)

Every container's stdout/stderr on hetzner-1 goes to VictoriaLogs, which
sessions query through a private MCP and Danny through vmui. Coolify service
`logs` (uuid `abvba48gsgaxsdlfckt6stan`, project exponential), defined in
`logs/` here:

| container | image | cap | role |
| --- | --- | --- | --- |
| `victorialogs` | `victoriametrics/victoria-logs:v1.56.0` | 256m | storage: 30 days, at most 2 GiB (oldest days go first), stops ingesting below 6 GiB free on the host (the 80 % disk alert is ~15 GiB free) |
| `vector` | `timberio/vector:0.63.0-alpine` | 128m | `docker_logs` over the read-only socket (`logs/vector.yaml`): strips ANSI, `resource`/`service`/`project`/`env` from the `coolify.*` labels, a `level` (JSON field, else the first level word), redacts bearer tokens, `token=`/`password=`, URL credentials, DSN keys, GitHub/sk- keys and JWTs; drops the GlitchTip worker below `warn` (85 % of all lines) except the lines that name a task, without the ingest types and the uptime dispatch (#EXP-2867: what ran before an OOM kill) and its own service |
| `mcp` | `ghcr.io/victoriametrics/mcp-victorialogs:v1.11.0` | 64m | read-only tools (query, hits, facets, stats, field and stream names); `MCP_AUTH_TOKEN` = Coolify's `SERVICE_PASSWORD_64_LOGSMCP` |
| `mcp-proxy` | `caddy:2.10-alpine` | 96m | `logs/Caddyfile`: `/mcp` strips the Access headers and injects the bearer; `/select/vmui` + `/select/logsql` → VictoriaLogs; everything else (`/insert`, `/delete`, `/internal`) 404 |
| `cloudflared` | `cloudflare/cloudflared:2026.10.7` | 128m | tunnel `logs-hetzner` (`TUNNEL_TOKEN` = env `CF_TUNNEL_TOKEN`): `logs.exponential.at` → `http://mcp-proxy:8080` |

No ports, no Coolify proxy route. Cloudflare Access: app "Logs (owner only)"
on `logs.exponential.at` (Danny's email, OTP) and "Logs MCP (service token)"
on `logs.exponential.at/mcp` (service token `exponential-logs-mcp`, one
`Authorization` header carrying `{"cf-access-client-id":…,"cf-access-client-secret":…}`,
expires 2027-12-13). Exponential: team MCP server `Logs`, `auth: secret`, off
by default, connected by Danny only (not shared). Keys: mint `~/.secrets.md`
"Central logs".

Stream fields: `host, project, env, resource, service`; plain fields: `level`
(`fatal|error|warn|info|debug|trace|unknown`), `stream`, `container`, `image`.
Queries: `{resource="exponential-web"} level:error _time:1h`,
`_time:1d "ECONNRESET" | stats by (resource) count()`.

To change it: edit `logs/`, then `python3 .github/hetzner/logs/render-coolify.py`
gives the compose for Coolify (it inlines `vector.yaml` and the `Caddyfile` as
file `content:`; neither may contain a dollar sign), paste it into the service
(or `PATCH /api/v1/services/<uuid>` with `docker_compose_raw`, base64) and
restart. Coolify 4.7.12 never updates an EXISTING file mount's content (the
API calls it read-only; an inline `content:` for a known path is ignored), so
a changed `vector.yaml` goes in under a NEW file name: on hetzner-1 since #422
(2026-12-17) the bind is `./vector-422.yaml` → `/etc/vector/vector-422.yaml`
and vector's `--config` points there (the old `vector.yaml` mount stays
on the host, unread: never edit it); the next change takes another name.
Check the host file's sha256 against master after every change. Locally: `docker compose up` in `logs/` with
`SERVICE_PASSWORD_64_LOGSMCP` and `CF_TUNNEL_TOKEN` set (drop `exclude_from_hc`).
Vector reads from its own start on (no backfill); a host's logs before that
exist only in Docker's 3 × 10 MB files.

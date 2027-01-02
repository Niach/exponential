# Release scripts

The release shepherd's deploy tooling: web deploys staging-first, client adverts, the eUI
tag, Play tracks. They drive Coolify (`coolify` CLI on a LAN machine), `ssh` to the deploy
host, `gh` and `git`; nothing here holds a secret or a host.

## Config (local, never committed)

`~/.config/exponential/release.env` (or `$EXP_RELEASE_ENV`), sourced at runtime:

| key | what |
|---|---|
| `EXP_SSH` | `user@host` of the deploy host |
| `EXP_APP_PROD`, `EXP_APP_STAGING` | Coolify uuids of the web apps |
| `EXP_APP_PUSH_RELAY` | Coolify uuid of the push relay |
| `EXP_DB_PROD`, `EXP_DB_STAGING` | Coolify uuids of the Postgres containers |
| `EXP_GLITCHTIP_WORKER` | optional: the GlitchTip worker container (default the one `disk-keeper.sh` names) |
| `PLAY_SERVICE_ACCOUNT_JSON` | path of the Play publisher key (`play.py`) |
| `EXP_COOLIFY_CONTEXT`, `EXP_COOLIFY_CONFIG` | optional: which `coolify` CLI context (default: its default) and config file `exposure.sh` reads the API token from |
| `EXP_PROD_URL`, `EXP_STAGING_URL`, `EXP_PUSH_URL`, `EXP_WEB_IMAGE`, `EXP_STATE` | optional overrides |

## Scripts

| script | does |
|---|---|
| `exposure.sh` | **runs first in `webdeploy.sh` and `advert.sh`** (exit 1 = nothing touched): fails when anything internal-only is reachable from outside: a Coolify app/service with a domain not on its `PUBLIC_HOSTS` allowlist (Electric, Postgres, Valkey, GlitchTip workers, the embedder…), a database `is_public` or keeping a `public_port`, a host port mapping, a Traefik `Host` rule for an unlisted host, a host port published by anything but `coolify-proxy` 80/443. Exit 2 = could not run. `EXPOSURE_FIXTURES=<dir>` reads the inputs from files (`DRY_RUN` defaults to `fixtures/exposure/clean`); a new public host = edit `PUBLIC_HOSTS` in the same PR |
| `webdeploy.sh <sha7>` | exposure check, device-shares on both DBs, the host pulls the image, staging (one retry on a failed deployment; revision + health + boot log; prod and its tag untouched on any failure), prod, revision on both, prune at the end (#EXP-1974); `STAGING_ONLY=1` for a soak, `PRE_PROD_HOOK=…`. Exit 1 = failed/duplicates, 2 = shares check could not run, 3 = revision mismatch |
| `land-deploy.sh <PR> <mig 0/1> <relay 0/1>` | waits for `(#PR)` on master, then the above (a migrations-only suite first when asked), then the push relay; one deploy at a time; `WAIT_EXACT=1` = that PR's own image only |
| `hotfix-web.sh` | after a `release-suite -f only=migrations` dispatch: migrations job, image, `webdeploy.sh` |
| `advert.sh KEY=VER…` | sets prod's `CLIENT_LATEST_VERSION_*`, redeploys prod's current image, then `glitchtip-retention.sh --apply` (a refusal only prints) |
| `glitchtip-retention.sh [--apply]` | GlitchTip's debug-file retention on the deploy host now: per platform the last 2 releases + the advertised one + the floor release stay, nothing below the floor (`.github/hetzner/README.md`); without `--apply` a dry run, `DRY_RUN=1` prints the host command |
| `eui-tag.sh <ver> <PR>` | full release suite on master after the PR; tags `eui-v<ver>` only if every eUI leg is green |
| `shares.sh` | `shares.sql` (= `lib/device-share-duplicates.ts`) via `docker exec psql` on the deploy host; exit 0 clean, 1 duplicates, 2 **could not run** (timeout/ssh/psql: never a result) |
| `deploy.sh <uuid> <url>` · `verify.sh` | building blocks: deploy.sh fails unless Coolify ends `finished`; verify.sh = `require_rev` (the running container's revision label), `require_healthy` |
| `play.py <pkg> show / promote / to` | Play tracks (`to` never targets production) |

**Offering a desktop release:** `advert.sh`, then `gh workflow run build-ede.yml --ref desktop-v<version>
-f publish=true`: the tag only built `exponential-app`, this puts it into the package repositories (arcOS).
**Holding one back:** an app that can't reach `/api/version` takes the newest published release, so make the
GitHub release a draft too (first mark the previous `desktop-v*` as latest; the download links use it).

**Pins:** `tagkeep.sh` records each web app's image tag before a deploy and settles it after:
an app that was on `latest` goes back to `latest`; a **pinned** app (`sha-*`, e.g. prod during
a migration soak) stays pinned, on the image now running. Nothing here sets `latest` on a
pinned app. `test-tagkeep.sh` checks that in a dry run (CI: `test.yml` › `release-scripts`), then runs
`test-deploy.sh`: webdeploy/shares/deploy against stubbed `ssh`, `coolify` and `curl`, and
`test-exposure.sh`: the clean fixture passes, each kind of exposure fails, and webdeploy/advert stop on it.

**Truth (#EXP-1838):** Coolify's "finished" is not proof. A deploy passes only when the app's newest
running container carries the image revision `<sha>`; staging must be on it and healthy before
prod's tag is even set.

**Container limits:** a memory limit changed in Coolify (`limits_memory`, `limits_memory_swap`) takes effect
with the next deploy; check it afterwards with `docker inspect -f '{{.HostConfig.Memory}}' <container>`.

GitHub's API quota is shared by every session on one login: the scripts watch landings with
`git fetch` and images in the registry, and poll `gh` at most every 5 minutes.

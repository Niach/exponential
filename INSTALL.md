# Install Exponential (self-hosted)

> **name**: install-exponential
> **description**: Install and operate a self-hosted Exponential instance (a realtime issue tracker with local coding agents) from the published Docker images. No repo checkout, no build step.
> **when to use**: A human or agent wants Exponential running on a server or workstation they control. Follow the steps top to bottom; every command is copy-pasteable. If you are an agent: run the steps, verify each checkpoint, and ask your human only for the decisions marked **[decision]**.

## Prerequisites

- **Docker Engine with Docker Compose v2.23.1+** (the compose file uses inline `configs:` content). Check:

  ```sh
  docker compose version
  ```

- **Ports 80/tcp, 443/tcp and 443/udp free** on the host (Caddy binds all three: 443/udp is HTTP/3, and 443 only actually serves once you configure a domain).
- **An S3-compatible bucket + access key**: the one external dependency, used for attachments and widget screenshots. Any provider works: Hetzner Object Storage, MinIO, Cloudflare R2, AWS S3, … The app uses path-style addressing and streams all attachment traffic server-side, so the endpoint never needs to be reachable by browsers. A LAN MinIO is fine. **[decision]** which provider; if none exists yet, a local [Garage](https://garagehq.deuxfleurs.fr) or MinIO container is a fine single-binary answer, run and bootstrapped by you next to (not inside) this stack.
- Outbound HTTPS to `ghcr.io` for image pulls.

## 1. Get the two files

```sh
mkdir exponential && cd exponential
curl -fsSLO https://raw.githubusercontent.com/Niach/exponential/master/selfhost/docker-compose.yaml
curl -fsSL https://raw.githubusercontent.com/Niach/exponential/master/selfhost/.env.example -o .env
```

## 2. Fill in `.env`

Generate the two secrets (once, keep forever):

```sh
sed -i "s/^POSTGRES_PASSWORD=$/POSTGRES_PASSWORD=$(openssl rand -hex 32)/" .env
sed -i "s/^BETTER_AUTH_SECRET=$/BETTER_AUTH_SECRET=$(openssl rand -hex 32)/" .env
```

(macOS: `sed -i ''`, or just edit the file.)

Recommended: a vault key for the OAuth tokens and MCP server credentials the app keeps at rest. Unset, it is derived from `BETTER_AUTH_SECRET`; your own key can be rotated:

```sh
sed -i "s|^VAULT_KEY=$|VAULT_KEY=k1:$(openssl rand -base64 32)|" .env
```

To rotate, set a new `VAULT_KEY` (another kid, e.g. `k2:…`) and move the old one into `VAULT_KEYS_RETIRED` (comma-separated); the daily sweep re-encrypts every value and nobody reconnects. A malformed value stops the server at boot.

Then set the S3 block (`S3_ENDPOINT`, `S3_ACCESS_KEY`, `S3_SECRET_KEY`, `S3_BUCKET`, `S3_REGION`) to your provider's values. Create the bucket up front, or grant the key bucket-create permission and the app creates it at first use.

Leave `DOMAIN`/`APP_URL` commented for now. The stack serves plain HTTP on `http://localhost` out of the box.

## 3. Start

```sh
docker compose up -d
```

The web image applies database migrations **and** its custom trigger SQL at every boot. There are no manual SQL steps, on install or on any update.

**Checkpoint** (the web container waits for Postgres and can take ~30s on first boot):

```sh
docker compose ps                              # all services running
curl -fsS http://localhost/api/health          # => {"ok":true,"db":true,...}
```

If health fails, read `docker compose logs web --tail 50`. A proxy or orchestrator probing the web container directly should match the body (`"ok":true`), not just the 200, and dial `127.0.0.1` rather than `localhost`: the server listens on IPv4 only, and busybox `wget` resolves `localhost` to `::1`.

## 4. First account

Open `http://localhost`, register, and create your first team. Verify attachments work (this is the S3 credentials smoke test): open any issue and paste or drag an image into the description. It must render back. If it errors, the `S3_*` values are wrong (`docker compose logs web` shows the S3 error).

If you want the admin console (instance-wide users and teams), set `INITIAL_ADMIN_EMAILS=you@example.com` in `.env` before your first sign-in and `docker compose up -d`. There is no other way to become an admin.

## 5. Go live on a domain (optional)

1. Point DNS (an `A`/`AAAA` record) at the host.
2. Set **both** in `.env` (mismatched values break sign-in):

   ```sh
   DOMAIN=issues.example.com
   APP_URL=https://issues.example.com
   ```

3. `docker compose up -d` (recreates web + caddy). Caddy provisions Let's Encrypt certificates automatically; ports 80/443 must be reachable from the internet for that.
4. **[decision]** Once everyone has an account, close public sign-up: set `AUTH_SIGNUP_ENABLED=false` in `.env` and `docker compose up -d` again. New teammates then join via invite links.

Native apps (iOS, Android, desktop) connect to a self-hosted instance: on the sign-in screen choose **Use a self-hosted instance** and enter `https://issues.example.com` as the **Server URL**.

The headless `exponential` CLI installs against a self-hosted instance with `curl -fsSL https://exponential.at/install.sh | EXP_INSTANCE=https://issues.example.com sh` (the script is always served from the cloud site; the instance rides `EXP_INSTANCE`).

## 6. Optional subsystems

All configured by appending vars to `.env` (the whole file reaches the web container) and re-running `docker compose up -d`. Full reference: [`.env.example`](https://github.com/Niach/exponential/blob/master/.env.example) at the repo root; deeper walkthroughs: [self-host docs](https://exponential.at/docs/get-started/self-host/).

- **Email** (password reset, invites, notification digest, widget reporter magic links): `SMTP_HOST`/`SMTP_PORT`/`SMTP_USER`/`SMTP_PASS` + `EMAIL_FROM`, or Amazon SES via `AWS_SES_REGION` + AWS credentials. Without a transport, email features are silently off; everything else works.
- **Sign-in providers**: `GOOGLE_CLIENT_ID`/`GOOGLE_CLIENT_SECRET`/`GOOGLE_LOGIN_ENABLED=true`; Sign in with Apple via `APPLE_CLIENT_ID` (an Apple *Services ID*) + `APPLE_PRIVATE_KEY`/`APPLE_KEY_ID`/`APPLE_TEAM_ID` + `APPLE_LOGIN_ENABLED=true`; or any OIDC IdP via `OIDC_PROVIDERS` (JSON array: Authentik, Keycloak, Zitadel, …).
  - **Existing accounts and invited members**: an OIDC sign-in joins the account that already has its address only when the provider sends `email_verified: true`. If yours sends `false` or nothing, the person is told to ask their admin, and the server log names the setting. Where every address in the provider is confirmed (people can't enter one of their own unchecked), add `"trustEmail": true` to its entry, or `OIDC_TRUST_EMAIL=true` with the single-provider variables. Authentik, for example, sends `false` by default since 2025.10: `OIDC_PROVIDERS='[{"id":"authentik","name":"Authentik","clientId":"...","clientSecret":"...","discoveryUrl":"https://auth.example.com/application/o/app/.well-known/openid-configuration","trustEmail":true}]'`. Accounts already linked keep signing in, and a signed-in person can always add the provider under Account.
- **GitHub App** (only needed for coding, which means repo-backed boards, coding sessions and PRs). Members connect their own GitHub account from Settings → Repositories (or from the Start coding checklist), install the App on the accounts whose repositories they want, and add repositories they can push to. Create the App at GitHub → Settings → Developer settings → GitHub Apps → New GitHub App:
  1. **Callback URL**: `https://issues.example.com/api/auth/callback/github`. Leave "Request user authorization (OAuth) during installation" unchecked.
  2. **Setup URL**: `https://issues.example.com/integrations/github`, with "Redirect on update" ticked. It is a plain redirect back to the guided page after an install.
  3. **Webhook**: `https://issues.example.com/api/webhooks/github` with a secret (`GITHUB_WEBHOOK_SECRET`), or leave the webhook inactive and set `GITHUB_POLLING=true` when GitHub cannot reach your server (behind NAT).
  4. **Permissions**: Repository → Contents (read and write), Pull requests (read and write), Metadata (read); subscribe to the Pull request and Repository events (Repository keeps a repo's visibility and name in step after a change on GitHub). For CI status and the CI wake (a session wakes when its PR's checks finish), also grant Repository → Checks (read-only) and Actions (read-only) and subscribe to the Check run, Check suite and Workflow run events; without them no checks are known, the `pr` op reports `checks: none`, and nothing errors. Add Account → Email addresses (read) only if GitHub should also be a login method (`GITHUB_LOGIN_ENABLED=true`).
  5. Generate a private key and a client secret, then set `GITHUB_APP_ID`, `GITHUB_APP_SLUG`, `GITHUB_APP_PRIVATE_KEY` (the PEM, base64-encoded: `base64 -w0 app.private-key.pem`), `GITHUB_APP_CLIENT_ID` and `GITHUB_APP_CLIENT_SECRET`.

  Optional: `GITHUB_TOKEN`, a scopeless personal access token used **only** for public-repo reads (PR diffs, the Reviews queue) on repos the App isn't installed on — it lifts GitHub's anonymous 60 requests/hour per IP to 5000.
- **Steer relay** (device presence, remote start, Stop/kill/compact, voice calls): set `STEER_RELAY_SECRET` (any random string) and `STEER_RELAY_URL=wss://issues.example.com/steer` in `.env`, then

  ```sh
  docker compose --profile steer up -d
  curl -fsS https://issues.example.com/steer/healthz
  ```

  Caddy proxies the relay under `/steer` on your app domain (it is not exposed on any other port), so it shares the site's Let's Encrypt certificate and the WebSocket is TLS-encrypted — required, because that socket carries bearer steer tickets and voice call audio. The relay never sees session content in clear: watching and steering a session goes over P2P, end-to-end encrypted, between the viewer and the device that runs it, and when that connection drops the relay forwards the encrypted bytes. Plain `ws://` is cleartext: only use it on a trusted LAN with the no-domain plain-HTTP setup (`STEER_RELAY_URL=ws://<host>/steer`, health check `http://localhost/steer/healthz`), never across the internet.

  The same plain-HTTP LAN setup boots, but MCP OAuth (connecting Claude Code and other MCP clients by signing in) needs HTTPS: most clients refuse a plain-`http://` authorization server, and the web container logs one warning saying so at start. Connect MCP clients there with a personal API key instead, or serve the app over HTTPS.

  Two notes on networking: the relay's port 4002 is deliberately **not published** to the host — if you carried a `STEER_RELAY_URL=ws://<host>:4002` over from an older setup, change it to the `/steer` form above or nothing can reach the relay. And the web container's own relay calls (device lists, remote start, kill) go straight to the relay over the compose network (`STEER_RELAY_INTERNAL_URL`, defaulted to `http://steer-relay:4002` in the compose file) rather than out through public DNS and back in — home routers often lack hairpin NAT, which would otherwise leave remote start broken while phones and desktops connect fine.

- **Response hardening** (`SECURITY_HEADERS_ENABLED`, default **on**): the web image stamps CSP, HSTS, `nosniff`, `X-Frame-Options` and `Referrer-Policy` on every response, because the bundled Caddy sets none. Self-hosted HSTS is `max-age` only (no `includeSubDomains`, so sibling subdomains of your apex are untouched), and with a plain `http://` `APP_URL` the CSP also allows `ws:` for the LAN steer relay. Set `SECURITY_HEADERS_ENABLED=false` when a proxy in front already sets its own CSP/HSTS: two CSPs do not merge, browsers enforce the **intersection**, which typically breaks avatars or the steer socket.
- **Semantic issue search** (on by default with this compose file, nothing to configure): the web container computes one embedding per issue itself, with a small multilingual model baked into the image. No issue text and no embedding leaves your server, and nothing is downloaded at runtime. It needs the pgvector extension, which is why the compose file runs `ghcr.io/niach/exponential-postgres:18-pgvector0.8.7`: the stock `postgres:18-alpine` image plus pgvector, nothing else. Existing issues are embedded in the background after the first start (about a minute per hundred issues). While the model is loaded the web container uses about 0.7 GB more memory (0.9 GB for a moment while it loads); it is unloaded after five idle minutes. To keep that out of the web container (several web containers on one host, or a tight one), run the one embedder instead: set `ISSUE_EMBEDDER_URL=http://embedder:3000` and `ISSUE_EMBEDDER_SECRET` in `.env` and start with `docker compose --profile embedder up -d`. It has its own memory limit, no published port, and answers only with the secret; while it is down, search is lexical. `ISSUE_EMBEDDINGS=off` in `.env` turns it off. See [Semantic issue search](#semantic-issue-search-the-postgres-image) under Upgrading if your install predates it.
- **Memory limits and alerts**: every container has a memory limit without extra swap (`WEB_MEMORY_LIMIT`, `POSTGRES_MEMORY_LIMIT`, `ELECTRIC_MEMORY_LIMIT` default to `2g` each, `EMBEDDER_MEMORY_LIMIT` to `1g`), so one runaway container restarts instead of taking the host down; raise them on a busy instance. `MEMORY_WATCH=on` with `MEMORY_ALERT_EMAIL` mails you when the host's memory or swap runs low or a container nears its limit.
- **Push notifications: cloud only for the store mobile apps**, see [Limitations](#limitations).

## Upgrading

```sh
docker compose pull && docker compose up -d
```

The image self-migrates on boot. No other steps. `latest` tracks upstream `master`; to move deliberately instead, pin `IMAGE_TAG` in `.env` to a [release tag](https://github.com/Niach/exponential/tags) (e.g. `IMAGE_TAG=0.18`, which tracks the latest patch of that minor) and bump it when you choose.

### Upgrade notes

Newest first. Each applies once, when your upgrade crosses it.

**Web ≥ 059b9c8942 (#4100): plans are pages only.** The server now stores and reads a plan card's pages only; cards written before it need a one-time backfill. Until it runs, those plan cards still render, but their chat-list and Needs-you previews are empty. The script is not in the image: copy it into the running web container from the same commit as your image (`master` for `latest`) and run it from `/app/apps/web`, where it reads the container's `DATABASE_URL`. The write cannot be undone, so take a [Postgres backup](#backup-and-restore) first.

```sh
REF=master
SRC=https://raw.githubusercontent.com/Niach/exponential/$REF/apps/web
curl -fsSL $SRC/scripts/backfill-plan-pages.ts -o backfill-plan-pages.ts
curl -fsSL $SRC/src/lib/sessions/plan-pages-backfill.ts -o plan-pages-backfill.ts
docker compose exec web mkdir -p apps/web/scripts apps/web/src/lib/sessions
docker compose cp backfill-plan-pages.ts web:/app/apps/web/scripts/
docker compose cp plan-pages-backfill.ts web:/app/apps/web/src/lib/sessions/
docker compose exec -w /app/apps/web web bun scripts/backfill-plan-pages.ts           # dry run: counts only
docker compose exec -w /app/apps/web web bun scripts/backfill-plan-pages.ts --apply   # writes
```

Run `--apply` again until it prints `remaining 0` (a card that changed mid-run is picked up by the next run). Encrypted plan cards are never touched. The copied files go away with the next container restart.

**better-auth 1.6 OAuth import.** Migration `0267` (#2485) moves MCP OAuth clients, consents and tokens to better-auth 1.7's tables, and an import at boot then fills the confidential clients' secrets, which SQL cannot. An instance from before it (every web release up to `v0.20.54`, and images built before 2026-11-09) must first boot a version that includes both, then move on. Do not skip straight to a later release that no longer carries the boot import: MCP clients connected under 1.6 would have to connect again.

**Client floors.** Set `CLIENT_MIN_VERSION_IOS`, `CLIENT_MIN_VERSION_ANDROID`, `CLIENT_MIN_VERSION_DESKTOP` and `CLIENT_MIN_VERSION_CLI` to the current releases, the newest `ios-v*`, `android-v*`, `desktop-v*` and `cli-v*` [tags](https://github.com/Niach/exponential/tags), so older apps show the update screen (details below).

**A2UI 1.0 release: back up first, and update the clients with it.** This server reads and writes A2UI 1.0 only. At its first boot it runs a one-shot data migration (apps, app versions, agents' triggers and chat cards) before it listens, so take a [Postgres backup](#backup-and-restore) BEFORE you pull the image, and raise `CLIENT_MIN_VERSION_*` to the versions the release notes name: an older client cannot read this server's apps and cards. Open each Local desktop once with the new version; it moves its own store. A row that fails is logged and does not stop the boot; re-run `bun scripts/a2ui10-migrate.ts --apply` for it, from `apps/web` in a checkout of the same release, with `DATABASE_URL` pointing at this database (without `--apply` it only counts). Cards in encrypted chats cannot be rewritten: an older one shows "This view could not be drawn" in its view's place and keeps its title, question or plan text.

**At every upgrade, also raise `CLIENT_MIN_VERSION_*` in `.env` to the versions the release notes name** (and `CLIENT_LATEST_VERSION_*` alongside), then `docker compose up -d`. Those floors are what stops an out-of-date Android, iOS, desktop or CLI client from talking to a server that no longer speaks its dialect — a below-floor client gets HTTP 426 and a blocking update screen instead of mystery failures. Leaving them unset turns the gate off entirely.

The reverse floor matters too: native clients updated from the stores or the desktop self-updater expect a server at least as new as the release they shipped with (since iOS 0.14.23 / Android 0.14.25 / desktop 0.14.30 they attach steering images through `/api/sessions/{id}/files`, which needs web v0.18.53 or newer). Upgrade the server before, or together with, the clients.

### Semantic issue search: the Postgres image

The compose file's database image changed from `postgres:18-alpine` to `ghcr.io/niach/exponential-postgres:18-pgvector0.8.7`. That image **is** `postgres:18-alpine` with the pgvector extension's files added (same Alpine/musl base, same data directory, same entrypoint and flags; built from [`infra/postgres/Dockerfile`](https://github.com/Niach/exponential/blob/master/infra/postgres/Dockerfile)), so it opens your existing `pgdata` volume as it is: no dump, no restore. `docker compose pull && docker compose up -d` is the whole switch; on its next start the web container creates the extension and the `issue_embeddings` table and embeds your issues in the background.

**You do not have to switch.** An install that keeps `postgres:18-alpine` (or any Postgres without pgvector) upgrades, boots and migrates exactly as before: nothing in the migrations needs the extension, and issue search simply stays lexical.

To go **back** to the stock image after the extension was created, drop it first, or Postgres can no longer read the embeddings table: `docker compose exec postgres psql -U postgres -d exponential -c 'DROP EXTENSION vector CASCADE'` (this deletes only the embeddings; they are recomputed if you switch again).

Do not use the upstream `pgvector/pgvector` image on an existing volume: it is Debian-based, and a different C library under an existing data directory silently changes text sort order and corrupts text indexes.

### Electric: the patched image and its volume

The compose file's Electric image changed from `electricsql/electric:1.8.1` to `ghcr.io/niach/exponential-electric:1.8.1-p1`: the same Electric release with its Debian packages upgraded for security fixes (built from [`infra/electric/Dockerfile`](https://github.com/Niach/exponential/blob/master/infra/electric/Dockerfile)). Keeping the upstream image works exactly the same; put it back in `image:` if you prefer.

Electric's shape storage now lives on a named volume, `electric_data` (`/app/persistent`), instead of inside the container, and `ELECTRIC_MAX_SHAPES` (default 2000, set in `.env`) caps how many shapes it keeps, so it no longer grows without bound. The first start after `docker compose pull && docker compose up -d` begins with an empty volume: every client resyncs once on its own. The old storage inside the replaced container goes with it.

### PostgreSQL 17 → 18 (one time)

The compose file runs PostgreSQL 18 (`postgres:18-alpine`, since the section above with pgvector added) on a new volume, `pgdata`, mounted at `/var/lib/postgresql`. A PG 18 server cannot open a PG 17 data directory, so the data moves over with a dump and a restore. The old `postgres_data` volume is never touched, which is also the rollback. Do this **before** pulling the new compose file:

```sh
# 1. Dump the roles and the database while the old (PG 17) stack still runs
docker compose exec -T postgres pg_dumpall -U postgres --roles-only > pre-pg18-roles.sql
docker compose exec -T postgres pg_dump -U postgres -Fc exponential > pre-pg18.dump
docker compose down

# 2. Fetch the new compose file, start ONLY Postgres 18 (a fresh, empty database)
curl -fsSLO https://raw.githubusercontent.com/Niach/exponential/master/selfhost/docker-compose.yaml
docker compose up -d --wait postgres

# 3. Restore before the web container boots ("role postgres already exists" is expected), then start everything
docker compose exec -T postgres psql -U postgres -q < pre-pg18-roles.sql
docker compose exec -T postgres pg_restore -U postgres -d exponential --no-owner --exit-on-error < pre-pg18.dump
docker compose up -d
```

**Checkpoint:** `docker compose exec postgres psql -U postgres -d exponential -tAc 'select version()'` names PostgreSQL 18, and you can sign in with your existing account. Clients resync on their own (Electric rebuilds its shapes against the new server).

**Rollback:** `docker compose down`, put the previous compose file back, `docker compose up -d`: PG 17 starts on the untouched `postgres_data` volume (writes made after the cutover are lost). Once you are happy, free the space with `docker volume rm exponential-selfhost_postgres_data`.

Development checkouts: the same steps against the repo's `docker-compose.yaml` (`git pull` instead of the `curl`), or start over with `bun run backend:clear`.

## Backup and restore

A backup contains readable data, so protect it like the server itself. The text of end-to-end encrypted chats (messages, cards, titles) is ciphertext in the database, and the members' devices hold the keys: a restore brings back what the clients can open again and makes none of it readable on the server. Everything else is readable: issues, comments, drafts, issues forwarded to an agent, files in the bucket, chats that never received a key and chats started by an outside MCP client. MCP call audit rows (`mcp_calls`) are kept 90 days and purged by a daily sweep.

Four named volumes (`pgdata`, `electric_data`, `caddy_data`, `caddy_config`) plus your
external S3 bucket hold all state; `.env` holds the secrets that make them
readable.

```sh
# Database: the only irreplaceable local state
docker compose exec -T postgres pg_dump -U postgres -Fc exponential > exponential-$(date +%F).dump

# Restore into a fresh stack (bring it up first so migrations have run)
docker compose exec -T postgres pg_restore -U postgres -d exponential --clean --if-exists < exponential-YYYY-MM-DD.dump
```

Back up `.env` alongside the dump. A lost `BETTER_AUTH_SECRET` invalidates
every session, and lost `S3_*` credentials orphan every attachment. Attachments
live in your S3 bucket, so back that up with your provider's tooling.
`caddy_data` only holds Let's Encrypt certificates, which re-issue
automatically, and `electric_data` only a cache of shapes that Electric
rebuilds from the database (clients resync once).

> **`docker compose down -v` deletes all four volumes, including the
> database.** Use `docker compose down` to stop the stack.

## Troubleshooting

| Symptom | Cause / fix |
| --- | --- |
| `docker compose up` errors on `configs` | Compose < 2.23.1. Upgrade Docker Compose. |
| Port 80/443 already allocated | Another proxy owns them. Either stop it, or change the caddy `ports:` mapping and front this stack with your proxy (keep its read timeouts ≥ 5m and streaming/flush on, since Electric uses long-polls). |
| Sign-in loops or "origin not allowed" | `DOMAIN` and `APP_URL` disagree (scheme included). Set both to the same origin and `docker compose up -d`. |
| Image pastes/attachments fail | Wrong `S3_*` values, missing bucket, or key without create permission. `docker compose logs web` shows the S3 error. |
| Nobody can register | `AUTH_SIGNUP_ENABLED=false` in `.env`. This stack defaults it to `true`, so an explicit `false` is the only way to get here. Set it back to `true` while onboarding, or configure an OAuth/OIDC provider. |
| No certificates on your domain | Ports 80/443 not reachable from the internet, or DNS not propagated. Check `docker compose logs caddy`. |

## Limitations

**Push notifications are not available for self-hosted mobile apps.** The store-distributed iOS and Android apps are compiled against the first-party Firebase/APNs project, so a self-hosted instance cannot push to them. Web and desktop apps are fully featured; the mobile apps work against your instance (build them from source), they just won't receive push. 

## Licensing

Exponential is free to self-host under [Apache-2.0](https://github.com/Niach/exponential/blob/master/LICENSE): open source, any team size, no restrictions. Optional Enterprise Support (SLA, priority support, deployment help, custom development) is available at [exponential.at/contact](https://exponential.at/contact/) or support@exponential.at.

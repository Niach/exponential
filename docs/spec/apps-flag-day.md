# The format 7 flag day (#VAPP-324)

> Epic #VAPP-310. The flag-day PR switches the server and the web to format 7 (App Express, docs/spec/apps.md Part I). The native hosts follow in client releases. A dated **cutover** retires format 6 for good.
> Release shepherd: you run everything below. No one else touches staging or prod.

## 1. What changes, and what doesn't

**Old clients use path (b), a compatibility window until the cutover.** At the flag day no native build reads format 7. iOS is at 0.14.149 live with a 0.14.148 floor, Android at 0.14.164, desktop and CLI at 0.14.192. So **no `CLIENT_MIN_VERSION_*` changes at the flag day**.

| | flag day (this PR + the script) | cutover (held PR, target 2026-12-10, once format 7 iOS is live) |
|---|---|---|
| `apps.package`, `apps.draft_package` | **untouched** by the script. A later version WRITTEN as format 6 moves them to its source on write and publish (`app_versions.package6`). Old clients and the server's format 6 readers run them | set to NULL. The format 6 versions stay in `app_versions` |
| `apps.express`, `express_draft`, `express_hash` | new, SYNCED: the published format 7 envelope, the head's while ahead, its `blake3:` address | the only package |
| `app_versions` | + `format` (6/7), `package_hash` (`blake3:…`, indexed with `app_id`), `package6` (the format 6 source of a converted version), `superseded_at`. The script adds format 7 rows after the head; format 6 rows stay, marked superseded | unchanged |
| upsert / create / import / restore | every version is **stored as format 7**. A format 6 package still WRITES until the cutover (the app skill and agents): it must pass the format 6 rules, then converts server-side (#3834). A clean conversion is stored, with the converter's warnings returned (MCP `format7Warnings`; a dropped test is `testDropped:<code>`). Any issue outside `/tests` refuses, with the issues listed. Restoring a format 6 version converts it the same way. The gallery imports the signed `samples/apps/v7` envelopes | a format 6 write is refused (`FORMAT6_RETIRED`) |
| publish | serves the version's envelope on `express`. A version with a format 6 source also moves `apps.package` to that source | |
| `app_records.kind` | **unchanged** (lowercase). The server maps a PascalCase kind to the stored spelling (`storedKindOf`), and new hosts normalise rows (`kindName7`, idempotent) | renamed in place to PascalCase (Drizzle migration at boot, idempotent) |
| record data | unchanged (format 6 JSON forms: Dec = number, ids = uuid). Every host maps at the boundary (`packages/eengine/fixtures/express-host.json`) | unchanged |
| web | reads only format 7 (`hostView` → the renderer; actions run in the wasm engine and commit through `apps.records.batch`) | |
| desktop, iOS, Android | old builds keep the frozen format 6. New builds read only format 7 (eengine-ffi / `eengine-express` `host`) | `CLIENT_MIN_VERSION_*` = the first format 7 builds |

**The server's format 6 readers stay on format 6 until the cutover:** automations, exposes (the apps broker), share links, upstream reads and agent hand-off. This is the smaller of the two options: no reader changes at the flag day, and they keep reading `apps.package`, which still follows every format 6 write and publish (`package6`). An app edited ONLY in format 7 after the flag day leaves them on its last format 6 package. Moving them to `express` is required before the cutover (follow-up issue).

**Kind rename:** this is **not** part of the flag day. It's the cutover PR's Drizzle migration, which runs at boot and touches only lowercase kinds (`WHERE kind ~ '^[a-z]'`), so a second run is a no-op. The flag-day PR's own Drizzle migration (`0320_vapp324_format7`) is additive only and runs at boot. It's harmless before the script runs.

**Between the deploy and `--apply`,** web users see migrated apps as "not published", because the web reads only `express`. Keep that window short: deploy, dry run, apply.

## 2. The script

From `apps/web` in the deployed image, or in a checkout of the same commit. `DATABASE_URL` is the instance's database under the app's own role: the one the server uses, which owns `apps` and `app_versions`. **No signing key and no vault key are needed.** Migrated user apps are unsigned envelopes addressed by their `blake3:` hash. The gallery templates were signed in the repo.

```bash
cd apps/web
# 1. dry run: ONE read-only transaction, writes nothing; prints one line per app + totals
bun scripts/express-flag-day.ts --report /tmp/express7-dry.json
# 2. apply (idempotent: a second run reports every app `current`)
bun scripts/express-flag-day.ts --apply --report /tmp/express7-apply.json
# optional
bun scripts/express-flag-day.ts --apply --only <app id|slug>,...          # just these apps
bun scripts/express-flag-day.ts --apply --publish-held <app id|slug>,...  # publish a held app anyway (a person decided)
```

- **Exit code:** 1 if any app `failed`, else 0.
- **Re-runs after a converter fix:** the `current` check compares hashes, so a converter change re-migrates what it changes. Since #VAPP-338 a list action param keeps its `max`: an app the script migrated before that whose actions take a list param converts to a new hash, and a re-run `migrate`s it once (a new format 7 version, published as before). Apps whose published or head version an editor wrote stay `current` (#VAPP-339).
- **Statuses:**
  - `migrate`: written, or would be.
  - `current`: already migrated, or (#VAPP-339) its published or head version is a format 7 version the script did not write (an editor's or agent's write, e.g. a held app's rework): the app is left as it is, its line names that version. Without this a re-run converted the frozen format 6 `apps.package` again and, for a held app, unpublished the rework. The script's own rows are the ones with the note `Format 7 (converted from vN)` and no author or session.
  - `held`: converted, but its actions lose something, it declares a port no synced format 7 host serves (#VAPP-340, `portUnserved`), writes into a session no host seals (#VAPP-342, `sealedWriteUnsealed`), the engine refuses it, or (#VAPP-328) the web renderer would show "This app needs an update" for it (the same package check, `express-migrate/renderer-check.ts`). It gets a draft only and stays unpublished on format 7 hosts; old clients keep running it. Its editor reworks it.
  - `skip`: no version, or (#VAPP-328) a trashed app whose package predates format 6 (no `formatVersion`), noted as such.
  - `failed`: nothing is written for that app.
- **Over the package cap (#VAPP-328):** the cap (`packageMaxBytes`, 131,072 B) is a write rule, and the migration is no one's write. So an app whose conversion grows past it is still `migrate`d and published whole; its line shows `overCap: <bytes>`, and no client checks the cap at load. Its next save by a person or an agent is refused with the cap's message until it is trimmed. Prod `arbeitsstunden` is one (134,539 B).
- **The port-kind gate (#VAPP-340):** each app's line shows its ports, each `served` (`ui`, `exponential`), `screen upstream` (an `mcp` port scoped to a team MCP server that no action uses: the screens' `upstream:` bindings), `expose upstream (broker)` (one only converted `exposes` use: the format 6 broker serves them from `apps.package` until the cutover) or `UNSERVED` (held); a `port kinds:` line sums them up. `express-browser-check.ts export` prints the same per app.
- **Sealed writes (#VAPP-342):** each app's line names its writes into a session (its screens' calls and its `exponential` port's ops, `app-actions.json` `sealedWrites`): `sealed` (every host seals `exponential_sessions_send` like the composer's send) or `UNSEALED` (`exponential_sessions_end`'s summary: refused in an end-to-end encrypted chat), which HOLDS the app (`sealedWriteUnsealed`); a `sealed writes:` line sums them up. Every host seals `exponential_sessions_send`'s text, name and card answers. `express-browser-check.ts export` prints the same per app.
- **Each line shows:** published `vP→vN`, head `vH→vM`, the hashes, the converter issues and warnings, the kind mapping (`entry→Entry`), record counts per kind (unchanged), and the format 6 versions kept as superseded.
- **Left-out values (#VAPP-360):** the line `left-out values` names the apps whose served format 7 package writes null over a stored value when a call leaves the param out. `migrate` = this script's own conversion: `--apply` converts it again. `current` = a later version than the conversion: a person checks it. One line per team gives the numbers (apps, later versions, stored values set to null since: at most, a form that emptied a field counts too).
- **Diff review:** compare the staging and prod dry runs app by app. Expected on prod (the #VAPP-315 round 3 dry run: 16 apps, 9 with versions, 36 versions): about 7 `migrate`, 1 `held` (app 4: three `set`s read `data.touched.rows` / `data.draft.lut`), and the rest `skip`. Stop on more than ~10 % deviation in any total, or on any `failed`.
- **Hand fixes:**
  - App 4 is reported `held`. Its editor reworks the three surface reads as action params on its format 7 draft, then publishes. Or the owner says publish as is: `--publish-held`.
  - The two time-tracker copies (apps 5 and 6) lose only their 3 record-policy tests each (`testAccess`, `testError` under `/tests`). They are `migrate`. The records service keeps enforcing those policies, and the tests stay hand-written.
- **Self-hosted** instances run the same migration once at boot (`data_migrations` row `express7`). #VAPP-360: once more at the next update (row `express7-left-out-values`), for the packages an earlier converter wrote: only apps nobody edited since, each as a new version, logged like the first run. An app served today that a stricter check holds keeps serving what it has.

## 3. Verified on staging (the checklist)

After `--apply` on staging, with the new web image:

1. **Report:** the apply's totals equal the dry run's. A second `--apply` reports every app `current` and `versionsWritten 0`.
2. **DB spot checks** (read only):
   - `SELECT count(*) FROM app_versions WHERE format = 7` = `versionsWritten`.
   - `SELECT count(*) FROM app_versions WHERE format = 6 AND superseded_at IS NULL` = 0.
   - `SELECT count(*) FROM apps WHERE published_version > 0 AND express IS NULL AND deleted_at IS NULL` = the `held` count.
   - The total of `app_records` is unchanged (compare with the snapshot).
3. **Web, as a member:**
   - The time tracker (or any migrated app) **opens** and paints its screens.
   - **Records read:** the existing entries show with the same totals as before.
   - **Records write:** log an entry. It appears, and the row's `kind` in the DB is still lowercase (`entry`).
   - **A form's checks:** log 0 hours. The action rolls back with its message as a toast, and nothing is written.
   - Edit and delete an entry.
4. **Gallery:** create an app from each template (time tracker, CRM, standup, leave planner). It opens, publishes v1 as format 7, and its sample records show.
5. **Editor / MCP:**
   - `exponential_apps {op: "get"}` returns a format 7 package.
   - An `upsert` of a clean format 6 package is stored as a format 7 draft and returns `format7Warnings`. Publish moves `apps.package` too. A format 6 package whose actions read screen state (e.g. `data.x.rows` in a `require`) is refused, with the issue named.
   - An `upsert` of a format 7 envelope makes a new draft version, and `publish` serves it.
6. **Old clients** (any installed desktop ≤ 0.14.193, Android ≤ 0.14.165, iOS 0.14.149): a migrated app still opens from the frozen format 6 package, and logging an entry still works. The record lands with a lowercase kind and shows on the web too.
7. **Native format 7 builds,** when one exists for a platform: the same as 3 on that platform.
8. **Logs:** no new 5xx on `/api/trpc/apps.*` or `/api/shapes/apps`.

### 3a. The browser check (#VAPP-328), before prod

The dry run and the acceptance passed while two gallery templates showed "This app needs an update". So before prod, every prod app is opened once on staging from a copy of its **package only** (no records). Run it from a checkout of the deployed commit, on a machine with Playwright's Chromium (`cd apps/web && bunx playwright install chromium` once).

```bash
cd apps/web
# 1. prod, READ ONLY (one read-only transaction): one JSON per app, packages + the agent's triggers, never a record
DATABASE_URL=<prod, read-only> bun scripts/express-browser-check.ts export --out /tmp/prod-apps
# 2. staging, as a test user (a DB-inserted session token, as for the §3 checks)
bun scripts/express-browser-check.ts run --base-url https://next.exponential.at --bearer "$TOKEN" \
  --report /tmp/browser-check.json --shots /tmp/browser-check-shots /tmp/prod-apps ../../samples/apps/v7
```

- **What `run` does:**
  - It creates a team `Express check <time>` and imports each package as a new published app. A format 6 package is converted exactly as the flag-day script converts it (`convertStored`). An export taken after the flag day uses the stored `express`/`express_draft` as they are.
  - It walks every screen at `web` (1440×900) and `web-mobile` (390×844), and opens each action's form once without submitting.
  - At the end it deletes the team. `--keep` keeps it.
- **Exit 1 = stop:**
  - any `FAILED` app: "needs an update", a console or page error, an HTTP 4xx/5xx, an empty screen, or a form button that opens nothing;
  - or a refused import.
- **Expected results:** the line of an app the flag day holds lists its `HELD` issues. A held app's failure is not served to members on format 7, so it doesn't block. Since #VAPP-331 the erechner samples `rechnungen` and `shopify-rechnungen` (not in the gallery) paint too.
- **Afterwards:** delete the test user, its session and its `installs` rows (Playwright registers one per load).

**Submit parity (`--submit`, #VAPP-328).** Add `--submit --member-bearer "$MEMBER_TOKEN"` to the `run` above. The member is a second test user who is not in the team: the run's owner invites them through an invite link (no mail) and they accept. `--no-walk` skips the screen walk.
- **What it does:**
  - Each package is imported the way the flag day leaves a migrated app: v1 is its format 6 package, which the server converts and `apps.package` keeps for old clients. If the envelope under check is a different one, it's published as v2 over it.
    - The format 6 package comes from the export's `package`/`draft_package`, or from a format 6 app file with the same id (`samples/apps/*.app.json` pairs with `samples/apps/v7`).
  - As the member, it presses the app's main create action, then its main edit action on the row that create made, then its first port action (#VAPP-337, `portAction`: a `pick`, an `open_edit`, a device or network call) on that row, with an id param holding the row's stored id as a Table's select passes it. It runs each through both runners with the same inputs and the same clock:
    - format 6: eUI's `runAction` on `apps.package`;
    - format 7: the web host's `runExpressAction` on `apps.express`.
    - Each runner commits ONE `apps.records.batch`. No `call` step runs. A format 7 port other than `ui` is a stub (`express-stub-ports.ts`): its registered kind (express-check.json built-ins, ports.json `builtins` and capability snapshot), a read answered with a placeholder of its result type, effects recorded and never sent. A port action that needs a real answer (a kind with no stub, a format 6 call waiting for its result) is a note, not a finding. Nothing reaches mail or the network.
  - The rows are read back (`apps.records.list`, computed fields included) and compared field by field: kind, id shape, author, and per field absent vs null vs "", JSON type and value.
  - The screen writes are compared too (`screenDiff`: format 6 `set` vs format 7 `ui.setSurface`): path, value and JSON type, so a Dec reaching the screen as text or an engine id where format 6 wrote the stored uuid fails.
- **Inputs** (`express-parity.ts` `parityArgs`):
  - The create leaves every optional Text "" and every optional number null, as an empty form does. An optional Date holds the run's day, as a date field defaults to it. When the create has an optional Date, a separate phase, `create (empty dates)`, presses it again with those dates "" (the host's `today` is the next day, so a one-per-day rule doesn't see the first create).
  - A choice takes its first value. That's an enum, or a Text the format 6 package lists as an `enum`.
  - The edit fills every param with other values.
  - They are realistic where a host could slip (#VAPP-337): a person param (`userId`, `member`, `who`…) and every plain Text of the edit hold a uuid-shaped value (`PARITY_UUID`), decimals have cents (7.25, 0.1), dates sit at month ends. The host's inputs (`now`, `today`, `me`) stay unset: the host fills them.
- **Exit 1** on any difference, including one path committing while the other refuses.
- **Command:**
  ```bash
  bun scripts/express-browser-check.ts run --base-url https://next.exponential.at --bearer "$TOKEN" --submit --member-bearer "$MEMBER_TOKEN" \
    --report /tmp/browser-check.json --shots /tmp/browser-check-shots /tmp/prod-apps ../../samples/apps/v7 ../../samples/apps
  ```
- **Known differences** (`express-parity.ts` `KNOWN_DIFFERENCES`, matched by app, action, phase and field): shown in the report as `known difference (<reason>)` notes, never a failure. Every other difference still exits 1.
  - standup `post`, `create (empty dates)`, `date`: format 6 refuses an empty optional date; format 7 applies the app's own `_today` fallback.
- **Not failures, listed as notes:**
  - an app with no format 6 package: no old client runs it;
  - a format 6 package that doesn't import: a held app;
  - no fillable create or edit action;
  - both paths refusing.

The gate runs the cheap version on every PR: `apps/web/src/lib/apps/express-gallery-paint.test.tsx` paints every `samples/apps/v7` screen through the web host and the React renderer, and opens each action's form.

## 4. Rollback

Take the snapshot **before** anything, as in the shepherd's procedure: `pg_dump` plus the WAL-G mark.

**A. Undo the data and keep the backup untouched.** This is the normal path: nothing else was rewritten. Run it from the NEW image or a checkout of the flag-day commit, **before** redeploying the previous image:

```bash
cd apps/web
bun scripts/express-flag-day.ts --rollback --report /tmp/express7-rollback-dry.json          # what it would do
bun scripts/express-flag-day.ts --rollback --apply --report /tmp/express7-rollback.json      # do it
```

For every app this does the following:
- drops its format 7 version rows (the report keeps each dropped package, and the backup has them too);
- resets `published_version` to the format 6 version whose package is the frozen `apps.package` (otherwise the newest format 6 version), and `head_version` to the newest format 6 version;
- empties `express*` and clears `superseded_at`;
- removes the self-hosted marker.

`apps.package`, `draft_package` and every record were never touched. Format 7 versions written by editors after the flag day are lost from the live DB, but they stay in the report and the backup. Then **redeploy the previous image** (prod pin before the flag day). The additive columns stay; the old code ignores them.

**After a rollback A (#VAPP-328):**
- Apps CREATED after the flag day have only format 7 versions, so the rollback drops them from the live DB. They restore from the report, which keeps every dropped package.
- An app EDITED since the flag day can show "This app needs an update" on the old image. Its format 6 source was validated by the newer code, and the old image's checks read it differently: on staging, crm and crm-2 failed on the wording of their tests. So run the browser check (`scripts/express-browser-check.ts`) after any rollback, and restore any such app's previous format 6 version.

**B. Re-serve format 6 without a redeploy:** not possible. The new code refuses format 6. A is the path.

**C. Restore from the backup:** only if A fails or data is damaged. Restore the `pg_dump` taken before step 1 (or WAL-G PITR to the mark), then redeploy the previous image. Anything written after the snapshot is lost: records, issues, everything. Prefer A.

**D. Reverting the kind rename (cutover only).** The flag day renames nothing. If the cutover's rename must be undone:

```sql
BEGIN;
UPDATE app_records r SET kind = m.k6
FROM (SELECT DISTINCT v.app_id, k6, replace(initcap(k6), '_', '') AS k7
      FROM app_versions v, jsonb_object_keys(v.package->'records') AS k6
      WHERE v.format = 6 AND jsonb_typeof(v.package->'records') = 'object') m
WHERE r.app_id = m.app_id AND r.kind = m.k7;
UPDATE app_record_events e SET kind = m.k6
FROM (SELECT DISTINCT v.app_id, k6, replace(initcap(k6), '_', '') AS k7
      FROM app_versions v, jsonb_object_keys(v.package->'records') AS k6
      WHERE v.format = 6 AND jsonb_typeof(v.package->'records') = 'object') m
WHERE e.app_id = m.app_id AND e.kind = m.k7;
COMMIT;
```

`replace(initcap(k), '_', '')` is exactly `kindName7` for format 6 kinds (`^[a-z][a-z0-9_]*$`), so this is the rename's exact inverse. Then lower the floors back.

## 5. The cutover (held PR)

Once the first format 7 build of every native platform is live in its store:
1. Set `CLIENT_MIN_VERSION_{IOS,ANDROID,DESKTOP,CLI}` to those builds.
2. Move the server's format 6 readers (automations, exposes, share links) to `express`.
3. Land the held PR. It refuses format 6 writes (`FORMAT6_RETIRED`), and its Drizzle migration renames `app_records.kind` and `app_record_events.kind` in place, idempotently, and sets `apps.package` and `draft_package` to NULL. From then on `storedKindOf` stores PascalCase.

Rollback for the cutover: D above, plus the floors.

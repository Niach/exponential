# eengine

The **Engine** (#VAPP-259, `docs/spec/apps.md` §13.1): one runtime for Apps in every host: Exponential, the softcoded app, eDE, Spezl and exported apps. The Apps format and its pure logic stay in genUI's host (`eui_core::host`). The Engine is the stateful, I/O-bearing part around it.

- `lifecycle`: an app instance's lifecycle (launch, foreground, background, terminate, online, deep links, notification taps) as one reducer with effects.
- `broker`: the capability catalog and the one broker for app UI and agent calls. The manifest (format 5 `capabilities`) is the ceiling, consent comes next, then the audit row.
- `consent`: the sheet's answer, grant writes (only the ConsentUi, only after a gesture), the Vault record and its reconcile, and the ask and Permissions sheets as genUI surfaces made only of existing components.
- `providers`: `RecordStore`, `BlobStore`, `SyncTransport`, `Identity`, `Vault`, `WindowHost`, `Clock`, `HostZone`, plus `HostConfig`, which has no telemetry and no update field.
- `outbox`: O1's outbox (`app-records.json` `outbox`), moved here from the desktop's `domain`.
- `capability`: the runtime of the broker. A host's `Capability` is a native tool provider. Each app instance has ONE `Broker` that serves its UI and its agents. Asking goes through a host's `ConsentUi`, or the host paints the sheet and calls `answer`. `set_grant` is the only way a grant changes, and only after a gesture. Audit rows go to `CallAudit`.
- `tools`: capabilities v1 (#VAPP-265). The catalog's tools with their app-facing and native schemas, the schema-subset validator, and the bridge every capability call takes: validate, map to the native arguments (app files through the `BlobStore`), call, check the native's result, store the files it carries.
- `pdf`: `print.pdf`, which the Engine answers itself. One A4 layout (headings, text, JPEG and PNG images, page breaks) in the standard Helvetica fonts, byte-identical with the TS twin.
- `hub` (feature): mounts each capability under its catalog name on an in-process MCP Proxy hub, gated by the same broker. `agent_grant` is a run's grant.
- `ports` (#VAPP-313, App Express v1): ports, the one permission model. The host port SDK (`Port` + `PortRegistry`; an app such as erechner registers its own invoice, pdf, archive or mail ports through it), host profiles, the broker's load check (declared kinds and ops, scopes, used ⊆ declared, `app` imports pinned by hash and signer, acyclic) and call check, the consent sheet generated from the ports, grants across updates, the effects outbox runner (idempotency keys, deterministic backoff, status for the UI, Retry and Dismiss), package triggers (cron, event, record, webhook with HMAC; debounce), long-running jobs (batches under fuel, progress, cancel, a resumable cursor) the generic first-party ports `files`, `net`, `webhook`, `kv` and `vault`, and the format 6 capabilities migrated onto `device.<name>` ports. Ports, grants `{ops, scope}` and triggers are read from the format 7 IR; `PortRegistry::port_kinds` is the `portKinds` the core's checker reads. Locked by `packages/eengine/fixtures/ports.json` (`tests/ports.rs`).
- `express` (#VAPP-313 part 3): the host driver of a format 7 app around `eengine-core`: load (host check + the core's checker under the install's grants), every port call through the broker, `reserve` ops committed or aborted with the transaction, blobs stored, the outbox released under the core's keys, record triggers, trigger fires as `trigger` invocations, and cross-app calls with the imported apps' sides committing or rolling back together.
- `instance`: `AppInstance` loads, verifies and validates a package, then drives its lifecycle, sources, `records_*`, `app_navigate` and capability calls.
- `stores`: `MemoryRecordStore`, `LocalIdentity` (a device uuid, no account), `FsBlobStore` and `MemoryVault`.

Features: `sqlite` (`SqliteRecordStore`, the app-records table `elocal` owns, #EDE-55) and `hub` (capabilities as MCP tools on an in-process MCP Proxy hub, #VAPP-262).

The contract is `packages/eengine` (fixtures plus the TS twin `@exp/eengine`). `tests/fixtures.rs` replays it, and `tests/dependency_gate.rs` keeps app crates and path dependencies out.

Licence: Apache-2.0

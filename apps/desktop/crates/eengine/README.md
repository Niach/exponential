# eengine

The **Engine** (#VAPP-259, `docs/spec/apps.md` §13.1): one runtime for Apps in every host: Exponential, the softcoded app, eDE and exported apps. The Apps format and its pure logic stay in genUI's host (`eui_core::host`). The Engine is the stateful, I/O-bearing part around it.

- `lifecycle`: an app instance's lifecycle (launch, foreground, background, terminate, online, deep links, notification taps) as one reducer with effects.
- `capability`: the `Capability` trait, a host's native tool provider (`photos`, `files`, …).
- `providers`: `RecordStore`, `BlobStore`, `SyncTransport`, `Identity`, `Vault`, `WindowHost`, `Clock`, `HostZone`, plus `HostConfig`, which has no telemetry and no update field.
- `outbox`: O1's outbox (`app-records.json` `outbox`), moved here from the desktop's `domain`.
- `tools`: capabilities v1 (#VAPP-265). The catalog's tools with their app-facing and native schemas, the schema-subset validator, and the bridge every device call takes: validate, map to the native arguments (app files through the `BlobStore`), call, check the native's result, store the files it carries.
- `pdf`: `print.pdf`, which the Engine answers itself. One A4 layout (headings, text, JPEG and PNG images, page breaks) in the standard Helvetica fonts, byte-identical with the TS twin.
- `ports` (#VAPP-313, App Express v1): ports, the one permission model. The host port SDK (`Port` + `PortRegistry`; an app such as erechner registers its own invoice, pdf, archive or mail ports through it), host profiles, the broker's load check (declared kinds and ops, scopes, used ⊆ declared, `app` imports pinned by hash and signer, acyclic) and call check, the consent sheet generated from the ports, grants across updates, the effects outbox runner (idempotency keys, deterministic backoff, status for the UI, Retry and Dismiss), package triggers (cron, event, record, webhook with HMAC; debounce), long-running jobs (batches under fuel, progress, cancel, a resumable cursor) the generic first-party ports `files`, `net`, `webhook`, `kv` and `vault`, and the native capabilities as `device.<name>` ports. Ports, grants `{ops, scope}` and triggers are read from the format 7 IR; `PortRegistry::port_kinds` is the `portKinds` the core's checker reads. Locked by `packages/eengine/fixtures/ports.json` (`tests/ports.rs`).
- `express` (#VAPP-313 part 3): the host driver of a format 7 app around `eengine-core`: load (host check + the core's checker under the install's grants), every port call through the broker, `reserve` ops committed or aborted with the transaction, blobs stored, the outbox released under the core's keys, record triggers, trigger fires as `trigger` invocations, and cross-app calls with the imported apps' sides committing or rolling back together.
- `instance`: `AppInstance` checks a package, then drives its lifecycle, sources, `records_*` and `app_navigate`. A device call is the host's (`eengine-plan` `Devices`).
- `stores`: `MemoryRecordStore`, `LocalIdentity` (a device uuid, no account), `FsBlobStore` and `MemoryVault`.

Feature: `sqlite` (`SqliteRecordStore`, the app-records table `elocal` owns, #EDE-55).

The contract is `packages/eengine` (fixtures plus the TS twin `@exp/eengine`). `tests/fixtures.rs` replays it, and `tests/dependency_gate.rs` keeps app crates and path dependencies out.

## 0.2.0

An app is a format 7 envelope, and installing it is the yes to the device ports it declares. Gone with the version 6 loader:

- the modules `broker`, `consent` and `hub` (and the feature `hub`), the grants, the ask and Permissions sheets, `CallResult::Ask`, `CallAudit`;
- `package::verify_package_file` and its types: `eui_core::host::package7::verify_envelope` checks an app's signature;
- `HostConfig::consent` and `HostConfig::audit`;
- in `eengine-ffi`: `Engine.load` (use `loadApp`), `ConsentUi`, `answerConsent`, `setGrant`, `grantsJson`, `permissionsSheetJson`, `agentAccess`, `revokeAgent`.

A version 6 app that is imported, exported again and bundled starts without its old records: they were stored under the package's id, a format 7 app's are under the bundle's id.

Moved: `VerdictKind` to `ports::broker`, `CallOutcome` to `tools`, `capability_name_valid` to `providers`.

Licence: Apache-2.0

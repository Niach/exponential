# erechner-sample

#VAPP-318, the App Express v1 acceptance test (epic #VAPP-310). It holds the erechner MVP from plan v3 §2.9.3 as two App Express packages:

- `samples/apps/erechner/rechnungen.express`: contacts, invoices and incoming invoices. Its actions are issue, importFile, datevExport, pollInbox, sendInvoice, backup, markPaid, plus the screen.
- `samples/apps/erechner/shopify-rechnungen.express`: paid Shopify orders become invoices through a cross-app call (`uses-app "rechnungen"`).

It also holds erechner's TEST native ports, registered through the host port SDK. erechner ships its real ports itself, and nothing here goes upstream.

| kind | here |
|---|---|
| `invoice`, `pdf`, `archive` | deterministic stubs (`src/stubs.rs`); outputs recorded in `samples/apps/erechner/fixtures` |
| `mail` | plain IMAP and SMTP (`src/mail.rs`) against an in-process test server (`src/mailserver.rs`) |
| `storage` | a folder standing in for SMB, WebDAV or SFTP |
| `files`, `net`, `webhook` | the Engine's builtins (`net` over a recorded Shopify) |
| `seq`, `ui` | the engine's own |

## Tests

- `tests/package.rs`: both packages compile (a2ui-express), pass the core's checker and run their own package tests.
- `tests/host.rs`: every action runs end to end on `eengine::express`, with rollback (no number consumed, reservations aborted), effects only through the outbox after commit, schedule, record and webhook triggers, and the cross-app call.
- `tests/signed.rs`: `samples/apps/v7/{rechnungen,shopify-rechnungen}/package.json` verify under the samples' pinned signer and match their sources.

`ERECHNER_RECORD=1 cargo test -p erechner-sample` rewrites the recordings. `EXP_APP_TEMPLATES_SEED=… cargo run -p erechner-sample --bin erechner-pack` re-signs the packages after a source change.

The desktop app's New › App › Install from file… installs the signed packages (`crates/ui/src/local_apps.rs`). A build with `--features erechner-sample` registers these test ports there.

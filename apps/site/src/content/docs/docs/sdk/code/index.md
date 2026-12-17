---
title: Code
description: Git and CI as one library. Forge providers (GitHub or our own), PR trees, a pipeline file and runners on your team's devices, with or without a server.
---

Code is git and CI in one library. One set of traits covers where objects go (`Remote`), the review unit (`Forge`) and pipelines (`Ci`). GitHub is one provider; Code's own is the other, and it runs with the Exponential server or with no server at all. Apache-2.0.

## Status

The spec, the server seam, our own git and our own CI are built and ship in Exponential. Our own git and CI are still being proven on real work (#EXP-2170): use them beside GitHub, not yet as a team's only copy of its code. The library has no release tag yet.

| Part | Where | State |
|---|---|---|
| **Contract + fixtures** | `@exp/ecode` (private): forge, checks, pipeline, runner, remote | built |
| **Pure core** | `ecode-core` (Rust; serde only, no I/O) | built |
| **Swift / Kotlin** | generated into ExpCore (`ECode`) and the Android app (`com.exponential.app.ecode`) | built |
| **Server seam** | GitHub and our own git behind one `Forge` interface in Exponential | built (#EXP-1614) |
| **Device crate** | `ecode`: the traits, local repos on gix, the providers | built (#EXP-1615) |
| **Own git** | `exp://<team>/<name>`: refs on the host, packs in the team bucket, `git-remote-exp` in the CLI and the desktop app; bundle backups, restore, an optional GitHub mirror | built, in dogfood (#EXP-1616) |
| **Own CI** | `.exponential/ci.json`, else a subset of `.github/workflows`; a runner in the daemon on your team's devices; logs in the bucket; results as check rows | built, in dogfood (#EXP-1617) |
| **Plain `git clone` over HTTPS** | stock git with no Exponential software | planned (#EXP-2177) |
| **Release** | the `ecode-v*` tag | planned |

## Push an existing project

In the project's git repository, with the [CLI](/docs/build/cli/) signed in:

```sh
exponential repo add <team>/<name>   # add --create to create it
git push -u exponential main
```

The first command adds the remote `exponential` (`exp://<team>/<name>`) and links `git-remote-exp`, which git uses for `exp://` URLs.

An owner can protect a repository's default branch: in the web app, on the repository's Settings tab, switch on **Default branch only changes through pull requests**. `git push` then creates that branch once, and after that a push to it is refused. An owner who has to push directly switches the setting off, pushes, and switches it on again.

While the setting is on, an owner makes these changes in the web app only: the repository's default branch, name, sync and required checks, restoring a backup, deleting it, and the team's merge mode, new owners and deletion. A session's or an API key's Merge now puts a pull request next in line; it is tested like any other and lands when the test is green. An owner's own Merge now lands untested, and only the commit they saw.

Name the repository's required checks too: without any, a pull request can land with nothing proven.

## What the spec covers

| Fixture | What |
|---|---|
| Forge | Open a PR on any base, list by base, retarget, mergeability, squash merge (the children move onto the base), ordered multi-merge, close, files, `rebase --onto`, push |
| Checks | The rollup and the merge gate over the required checks |
| Pipeline | `.exponential/ci.json`: validation, globs, and the planner (triggers, `needs`, matrix, `paths`, forks never run) |
| Runner | Claim by labels and slots, timeouts, lost runners, jobs queued too long, cancel |
| Remote | Remote URLs, the credential-helper scope, token refresh, log redaction |

Next: [Guides](/docs/sdk/code/guides/) · [Reference](/docs/sdk/code/reference/)

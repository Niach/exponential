# The permission epoch (#EXP-2827, option 1b, proof in check-desktop-macos.yml)

macOS keeps Screen Recording and Accessibility for an app's designated requirement. Until now ours named no version, so every older signed Exponential met it and kept the permissions Danny gave the app. From epoch 2, a Developer ID build is signed with today's requirement plus `info [ExpTccEpoch] = "2"` (whether that keeps older copies out on a real Mac is pending the signed-build proof) (`Info.plist`, `build-macos-app.sh`, the `designated-requirement` input of `.github/actions/macos-app`). No older build has that key. Staging gets the same, under its own bundle id.

Whether the stored grant still accepts OLDER builds is asked of the **canary** (`assets/packaging/tcc-canary`, `coding::tcc_epoch`): `Contents/Helpers/ExpTccCanary.app`. It has the app's own bundle id and signature but no epoch, so it meets only the older requirement. It is signed with that requirement, the hardened runtime and NO entitlements, so nothing can be loaded into it. It reads `AXIsProcessTrusted` and `CGPreflightScreenCaptureAccess`, prints them, waits for its stdin to close and exits. No argument or environment changes that.

The app does the following at its GUI start, and again right before it asks the OS for either permission:
1. copies the canary OUT of its bundle into a fresh private folder (`mkdtemp`). Nested, macOS judges Screen Recording by the enclosing app; copied out, by the canary itself (run 49725160094);
2. checks the copy's signature against the older requirement;
3. starts it with its responsibility disclaimed;
4. checks the RUNNING process's signature by pid;
5. reads the line;
6. deletes the folder.

Either permission granted, or no clear answer, means the stored grant accepts older builds. The app then resets its own two grants (`tccutil reset ScreenCapture|Accessibility <own id>`), at most once per start, and logs one line ("permissions reset: the stored grant accepted older builds"). No marker decides it.

Order of the first start in the combined release:
1. the reset;
2. ONE notice that says why (`computer-use-banner.json` `updateNotice`; it names the password only in a build with `held-computer-switch`). It is shown only if the app held either permission before the reset or Computer use is on, and kept until dismissed, across a quit. Nothing asks (screen memory's capture included) until it is dismissed;
3. the permission flow;
4. the Computer use password question (#EXP-2805: the switch reads off until confirmed).

The CLI daemon, helper modes, test instances (`EXP_DATA_DIR`) and builds without an epoch never reset.

**Why the nested canary may hold Screen Recording.** Nested inside an epoch-2 app, the canary reads Screen Recording as granted under a new grant (shape (a) in run 49725160094). That is harmless: it can do nothing but read two booleans, and with the hardened runtime and no entitlements no code can be loaded into it. The stand-in job asserts that it carries no entitlements and has the runtime flag.

## The updater accepts it

This answers the Assistant's condition. The macOS updater (`crates/updater/src/lib.rs`) checks only two things:
- the minisign signature over the feed's `SHA256SUMS.txt`;
- the staged DMG's sha256 against it.

It installs by `hdiutil attach -readonly` and `rsync -a --delete` of the `.app` over the running bundle. It runs no `codesign --verify`, requirement, team or bundle id check, and no Gatekeeper assessment (the app's own download carries no quarantine flag). A changed requirement is invisible to it:
- **0.14.209 to epoch 2** updates as before.
- **Epoch 2 to epoch 2** updates as before.
- **Other permissions:** the new requirement is the old one plus the epoch clause, so the new build still meets the old stored grants. Microphone, audio capture and notifications stay. Only the reset drops the two.

**Evidence:** `check-desktop-macos.yml` (jobs `tcc-epoch-*`, dispatch only). Job `stand-ins` runs the updater's install path between stand-in bundles, old to epoch 2 and epoch 2 to epoch 2. Job `candidate` repeats it with the signed candidate and the public 0.14.209.

## After the merge: the signed-build proof

#314 merges first; no macOS release goes out before this is green.
1. **Build a signed master artifact:** `gh workflow run build-desktop.yml --repo Niach/exponential --ref master -f channels=both`. On master, `desktop-build.yml` gets the `release` environment, so it signs and notarises. Its `release` job publishes only on `desktop-v*` tags, so nothing is published.
2. **Note its run id:** `gh run list --repo Niach/exponential --workflow build-desktop.yml --branch master --limit 1`. The artifacts are `exp-desktop-production-universal-apple-darwin` and `exp-desktop-staging-universal-apple-darwin`.
3. **Run the candidate job on master:** `gh workflow run check-desktop-macos.yml --repo Niach/exponential --ref master -f candidate_run=<that run id>`. Optionally add `-f candidate2_run=<a second master build>` for the epoch 2 → epoch 2 update; `old_version` defaults to 0.14.209. The `tcc-epoch-*` jobs and the dispatch trigger are on master after the merge.

## Proof

**Status:** shown with stand-in signing (run 49740961194) and on the signed master build: run 49963777395 (job `tcc-epoch-candidate`, script of #376) against the build of run 49939311012 passed (a), (b) and (c): the reset once, the candidate granted (tccd: Allowed (System Set) for both services), 0.14.209 and 0.14.150 refused, the canary under our Developer ID, and the updater.

`gh workflow run check-desktop-macos.yml --repo Niach/exponential --ref exp/EXP-2827-tcc-epoch` runs `stand-ins`. It uses a self-signed identity and a tiny stand-in executable, signed through the release's own `bundle.sh`, and proves:
- the requirement shape;
- that bundle.sh without the input is unchanged;
- that a requirement that doesn't compile is refused;
- that TCC grants epoch-2 builds and refuses the old one;
- the app's reset command line, without root;
- the updater path.

`candidate` (inputs `candidate_run`, `candidate2_run`) needs a SIGNED candidate. That is `build-desktop.yml` with the certificate, which only gets the `release` environment on a tag or on master. The real chain waits for it:
- the requirement on our Developer ID;
- staging's;
- Gatekeeper;
- TCC with the real app: (a) reset once, (b) the candidate granted under the new rows, read from tccd's answers to the app (since #300 its login shell runs disclaimed and answers for itself): Accessibility with both rows, Screen Recording in a start with its row alone (the app's start check asks Screen Recording only when Accessibility says no), an explicit 2 for each; old releases refused; every answer, grant row and compared requirement is printed;
- (c) the updater from 0.14.209.

## Limits

New releases are signed so that permissions granted from this version on are tied to it; the app checks at start whether an older copy would still be accepted and, if so, asks you to allow Screen Recording and Accessibility again. Once you allow them again, copies of Exponential made before this update are refused both (run 49963777395 on the signed master build of run 49939311012). A copy that is already running keeps them until it quits; log out or restart your Mac once to be sure. An older copy can still make macOS ask for Exponential again: if macOS asks and you didn't just update, say no. A program on your Mac that interferes at the exact moment Exponential checks can, with luck, hide an older grant; when it fails you are asked again.

- **Running copies:** in run 49725160094 a running old copy kept both readings after its grant was rewritten, through every daemon restart tried; freshly started copies were refused at once.
- **Moment of the check (review R1):** the canary is started suspended and checked before it runs. A program that resumes it in that instant could swap what runs. That needs exact timing, and a miss resets and asks again.
- **Re-seeding:** a program that keeps re-seeding an old grant gets the person asked again at each start: a nuisance, not a way in.

## Release-candidate checks

- The reset with SIP **on** (hosted runners run with SIP off).
- The reset from an app whose runs disclaim responsibility (#300): shown on the signed build (run 49963777395, (a)).

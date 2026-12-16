# The permission epoch (#EXP-2827, option 1b, proof in check-desktop-macos.yml)

macOS keeps Screen Recording and Accessibility for an app's designated requirement. Until now ours named no version, so every older signed Exponential met it and kept the permissions Danny gave the app. From epoch 2, a Developer ID build is signed with today's requirement plus `info [ExpTccEpoch] = "2"` (`Info.plist`, `build-macos-app.sh`, the `designated-requirement` input of `.github/actions/macos-app`). No older build has that key. Staging gets the same, under its own bundle id.

On its first start, the app resets its own two grants once per epoch (`tccutil reset ScreenCapture|Accessibility <own id>`, `app::macos_integration`). It logs one line, "permissions reset for epoch 2", and keeps the epoch in `~/Library/Application Support/Exponential/tcc-epoch-<id>`. The ordinary permission flow then asks again, so macOS stores the new requirement. Order of the first start in the combined release:
1. the epoch reset;
1. one notice that says why (`computer-use-banner.json` `updateNotice`; nothing asks until it is dismissed);
2. the permission flow;
3. the Computer use password question (#EXP-2805: the switch reads off until confirmed).

The CLI daemon, helper modes and test instances (`EXP_DATA_DIR`) never reset.

## The updater accepts it

This answers the Assistant's condition. The macOS updater (`crates/updater/src/lib.rs`) checks only two things:
- the minisign signature over the feed's `SHA256SUMS.txt`;
- the staged DMG's sha256 against it.

It installs by `hdiutil attach -readonly` and `rsync -a --delete` of the `.app` over the running bundle. It runs no `codesign --verify`, requirement, team or bundle id check, and no Gatekeeper assessment (the app's own download carries no quarantine flag). A changed requirement is invisible to it:
- **0.14.209 to epoch 2** updates as before.
- **Epoch 2 to epoch 2** updates as before.
- **Other permissions:** the new requirement is the old one plus the epoch clause, so the new build still meets the old stored grants. Microphone, audio capture and notifications stay. Only the reset drops the two.

**Evidence:** `check-desktop-macos.yml` (jobs `tcc-epoch-*`, dispatch only). Job `stand-ins` runs the updater's install path between stand-in bundles, old to epoch 2 and epoch 2 to epoch 2. Job `candidate` repeats it with the signed candidate and the public 0.14.209.

## Proof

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
- TCC with the real app: (a) reset once, (b) old releases refused;
- (c) the updater from 0.14.209.

## Limits

- **An old build can still make macOS ask for "Exponential" again.** That needs the person's click. If macOS asks again for Exponential and you didn't just update, say no.
- **A program that deletes the epoch marker** makes every start drop the two grants and ask again: a nuisance, not a way in. Whether a stored grant already carries the new requirement can't be read without Full Disk Access, so the reset is once per epoch.

## Release-candidate checks

- The reset with SIP **on** (hosted runners run with SIP off).
- The reset from an app whose runs disclaim responsibility (#300; not on this base).

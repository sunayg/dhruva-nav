<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# How to release

Every merge to `main` already builds the Linux app and the Android APK
(the `Deliver` workflow). A release is a version that a person picks,
tags and publishes by hand. Nothing reaches users automatically: Dhruva
is a navigation app.

## What the numbers mean

- The minor number (0.2, 0.3…) goes up for any new feature, the patch
  number (0.2.1…) for fixes only.
- Test builds that only the maintainer tries are `-alpha.N`. They are not
  tagged or published.
- Builds for the closed test in Google Play are `-beta.N`
  (`v0.2.0-beta.1`, `v0.2.0-beta.2`…). When testers are happy, the same
  code is tagged without the suffix (`v0.2.0`; only the version line
  changes) and promoted in Play.
- An alpha needs no App Bundle: run Deliver by hand with `build_aab` off.
  That takes about 11 minutes instead of 16 to 20. A cache was tried and
  taken out: GitHub's 10 GB limit dropped it within the hour, and it took
  room from the caches pull requests use.
- Alpha and beta builds of one version share one count, so the Android
  version code always goes up: after `1.0.0-alpha.9` comes
  `1.0.0-beta.10`, never `1.0.0-beta.1`.
- 1.0 is kept for plugins.
- The watch app and the plugins keep their own versions. The plugin
  interface has its own version number.
- Only tags become releases. A build from `main` is a nightly build.

## Branches

- `release/0.x` is the 0.x line: fixes only, no new features. 0.x
  releases (`v0.3.0`, `v0.3.1`, `v0.3.1-beta.1`…) are tagged on it.
- `main` is the way to 1.0 (plugins). New features go there.
- A 0.x fix: open the pull request into `release/0.x`. After it merges,
  merge `release/0.x` into `main` (a merge, never a rebase or force
  push), so `main` has every fix.
- The `Release` workflow accepts a tag on `main` or on a `release/`
  branch.

## Steps

1. Set `version:` in `app/pubspec.yaml` to the new version, for example
   `version: 0.2.0-beta.1+2`, and `version` under `[workspace.package]`
   in `Cargo.toml` to the same version without the `+` part
   (`0.2.0-beta.1`), then run `cargo update --workspace` to update
   `Cargo.lock` (and `crates/dhruva-engine/hooks-check/Cargo.lock`, which
   lists the same crates). Merge that change into the branch you release from. (The number after `+` is
   only for builds from `main`; a release takes its Android version code
   from the tag, see below.)
2. Tag the merged commit on its branch (`release/0.x` for 0.x) and push
   the tag:

   ```bash
   git switch release/0.x && git pull && git tag -a v0.2.0-beta.1 -m "Dhruva 0.2.0-beta.1" && git push origin v0.2.0-beta.1
   ```

3. The `Release` workflow (`.github/workflows/release.yml`) runs. It
   - checks that the tag matches `version:` in `app/pubspec.yaml`
     (`v0.2.0-beta.1` needs `0.2.0-beta.1`) and that the tag is on `main`, and stops
     with a plain message if not;
   - builds the Linux tarball, the arm64 APK and the App Bundle for
     Google Play with the `Deliver` jobs, and checks the bundle
     (`scripts/check_aab.sh`);
   - creates a **draft** GitHub Release with the files:
     `dhruva-<version>-linux-x86_64.tar.gz`,
     `dhruva-<version>-android-arm64.apk`, `dhruva-<version>.aab` and
     `dhruva-<version>-native-debug-symbols.zip`. The notes list
     the commits since the last tag and say "Not for primary navigation."
4. Open the draft under Releases. Check the notes and try the files.
5. Publish the draft by hand. Only then can users see it.

A tag with a dash, such as `v0.2.0-beta.1`, makes a pre-release. Only
`-alpha.N`, `-beta.N` and `-rc.N` (N from 1 to 48) are accepted.

## Android version code

Android and Google Play need a version code that goes up with every
build they install. A release takes it from its tag
(`scripts/version_code.sh`), for the APK and the bundle alike:

    major * 1000000 + minor * 10000 + patch * 100 + stage

`stage` is N for `-alpha.N` and `-beta.N`, 50 + N for `-rc.N` and 99 for the final
release. So `v0.2.0-beta.1` is 20001, `v0.2.0-rc.1` is 20051 and `v0.2.0`
is 20099. Minor and patch stay below 100.

Tagging the same version again gives the same code. Google Play refuses a
code it has seen, so once a bundle is uploaded, fix forward with a new
patch version instead of retagging.

## Google Play

Google Play takes only the App Bundle (`.aab`), not the APK. The bundle
holds 64-bit Android only: arm64-v8a (phones and tablets) and x86_64
(Chromebooks and emulators). It is signed with the same release key as
the APK.

Upload `dhruva-<version>.aab`. It carries the native debug symbols, which
let Play show crashes in the Rust engine with file and line; Play reads
them from the bundle. `dhruva-<version>-native-debug-symbols.zip` is a
copy of them, kept with the release, for uploading by hand in App bundle
explorer if Play ever asks for them.

**Once, before the first upload: keep our own key.** Play App Signing
must use our release key, not one Google makes. Then APKs from GitHub and
the app from Play are signed alike and update each other, and the
developer verification of the package stays valid. When creating the first
release in Play Console, under App signing choose **Change app signing
key**, then the **Export and upload** option for a Java keystore: download
and run the PEPK tool on the release keystore and upload the encrypted
file it makes. This can only be changed before a release reaches the open
testing or production track.

## If something goes wrong

- Wrong version or a failed build: delete the tag
  (`git push origin :refs/tags/v0.2.0-beta.1`, then
  `git tag -d v0.2.0-beta.1`), fix,
  and tag again.
- To run the workflow again for a tag that already has a draft, delete the
  draft first. Creating a release for a tag that already has one fails.

## Signing

The APK and the App Bundle are signed with the project release key. The key lives in four
GitHub secrets (`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`,
`ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`), never in the repository. The
maintainer keeps the keystore and its passwords backed up offline.

- Every merge to main (deliver.yml) signs with it when the secrets are
  there. Without them, for example in a fork, it signs with the debug key
  and says so in a warning.
- A release (release.yml) refuses to build without the release key.
- A local build has no key and signs with the debug key, so
  `flutter run --release` works.

Never replace the key. Android will not install an update signed with a
different key over the old one: users would have to uninstall first, which
deletes their app data, settings and an armed anchor watch with it.

## Plugin packages

The weather plugin's repo (`dhruva-weather`) signs its packages with the
project plugin key (`dhruva-plugins.pub` ships in the app). A `v*` tag there
builds, signs and attaches the package to a GitHub Release.

You add these to that repo's GitHub environment `release`. Nobody else does,
and they never go in the repository:

- `DHRUVA_PLUGIN_SIGNING_KEY`: the minisign secret key file, as text.
- `DHRUVA_PLUGIN_SIGNING_PASSWORD`: its password. Optional: leave it out for
  a key made without one.

Restrict the environment to `v*` tags and add a required reviewer, so no
other branch or tag can sign. The job stops with an error if the key is
missing.

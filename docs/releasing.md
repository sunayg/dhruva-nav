<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# How to release

Every merge to `main` already builds the Linux app and the Android APK
(the `Deliver` workflow). A release is a version that a person picks,
tags and publishes by hand. Nothing reaches users automatically: Dhruva
is a navigation app.

## Steps

1. Set `version:` in `app/pubspec.yaml` to the new version, for example
   `version: 0.2.0+2`. Raise the number after `+` every release: Android
   uses it to tell versions apart. Merge that change into `main`.
2. Tag the merged commit on `main` and push the tag:

   ```bash
   git switch main && git pull && git tag -a v0.2.0 -m "Dhruva 0.2.0" && git push origin v0.2.0
   ```

3. The `Release` workflow (`.github/workflows/release.yml`) runs. It
   - checks that the tag matches `version:` in `app/pubspec.yaml`
     (`v0.2.0` needs `0.2.0`) and that the tag is on `main`, and stops
     with a plain message if not;
   - builds the Linux tarball and the arm64 APK with the `Deliver` jobs;
   - creates a **draft** GitHub Release with both files. The notes list
     the commits since the last tag and say "Not for primary navigation."
4. Open the draft under Releases. Check the notes and try the files.
5. Publish the draft by hand. Only then can users see it.

A tag with a dash, such as `v0.2.0-beta.1`, makes a pre-release.

## If something goes wrong

- Wrong version or a failed build: delete the tag
  (`git push origin :refs/tags/v0.2.0`, then `git tag -d v0.2.0`), fix,
  and tag again.
- To run the workflow again for a tag that already has a draft, delete the
  draft first. Creating a release for a tag that already has one fails.

## Signing

The APK is signed with the project release key. The key lives in four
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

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

The APK is signed with the Android debug key for now. Anyone can build an
APK with the same kind of key, so users cannot tell an official APK from
another one.

The two workflow files mark where a real release key would go
(search for `RELEASE SIGNING`). The key would be kept as a GitHub secret,
never in the repository.

Decide on the key before many people install Dhruva. Android will not
install an update signed with a different key over the old one. Moving
from the debug key to a release key means users must uninstall first,
which deletes their app data, settings and an armed anchor watch with it.

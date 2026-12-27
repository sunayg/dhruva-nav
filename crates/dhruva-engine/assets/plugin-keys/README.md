<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Project plugin keys

Public keys only. Dhruva ships these in the app. A plugin package with a
reserved id (`org.dhruva.*`) or the name of a built-in plugin installs
only when it is signed by one of the keys here. Any other signer, or no
signature, is refused with "This name is kept for Dhruva's own plugins."

## What goes here

- One minisign **public** key file per key, named `<name>.pub` (the file
  `minisign -G` writes, comment line and key line).
- Today it holds one key, `dhruva-plugins.pub` (key id 765ECF9A6B1CC3FA),
  the project's plugin-signing key. Adding a key is the maintainer's call.

## Never here

- Secret keys, passwords or anything that can sign. Keep the secret key
  off the repo and off CI logs. `scripts/pack-plugin.sh -k` signs with it
  on the maintainer's machine, for example
  `scripts/pack-plugin.sh DIR -k ~/.minisign/dhruva-plugins.key -p ~/dhruva-plugins.pub`.

## Revoking a key

Rename the file from `<name>.pub` to `<name>.pub.revoked` (`git mv`). The
key stays in the repo as a record, but packages signed by it are refused
like any other signer, with the same text. A plugin already installed
that was signed by a revoked key does not run: it stops at its next start
with "This plugin's signature key was withdrawn. Reinstall it from its
source." (no strike).

`crates/dhruva-engine/build.rs` reads this folder when the engine is
built. A file that is not a minisign public key is skipped, and the test
`shipped_project_keys_all_parse` fails.

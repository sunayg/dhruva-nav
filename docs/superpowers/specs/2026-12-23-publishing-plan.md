<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Publishing Dhruva to app stores: plan

Status: research and plan only. No code or workflow changes yet.

Today Dhruva ships through GitHub Releases: a Linux tarball (built on
Ubuntu 22.04) and an arm64 APK signed with the project release key
(`docs/releasing.md`). This plan covers five more channels: Google Play,
the Snap Store, our own apt repository, Flathub and F-Droid.

Every source below was read on **2026-12-23**. Store rules change often:
check the linked page again before acting on a line here. Where a line is
our own reading and not the page's words, it says "our reading".

The maintainer makes every account, pays every fee and creates and keeps
every key. CI only uses credentials the maintainer has put into GitHub
secrets.

## Summary

| Channel | Fee | Signing key we keep | Effort (first time) | Main blocker |
|---|---|---|---|---|
| Google Play | US$25 once | existing release key (uploaded to Play) + a new upload key | 1–2 weeks of work, plus 14+ days of closed testing | three permissions need changes or declarations |
| Snap Store | none | none (store signs) | 1–2 days | serial ports (later) need a manual `snap connect` |
| Own apt repo | none | new OpenPGP repo key | 1–2 days | keep the key safe; Pages size limits |
| Flathub | none | none (Flathub signs) | 3–5 days | must build from source, offline |
| F-Droid | none | existing release key, only with reproducible builds | 1–2 weeks, open-ended | geolocator pulls in Google Play Services |

Three findings matter most:

1. **Three Android permissions will block Google Play as they are.**
   `MANAGE_EXTERNAL_STORAGE` is not allowed for a chart viewer;
   `USE_FULL_SCREEN_INTENT` is only granted by default to alarm-clock and
   calling apps; and having `ACCESS_BACKGROUND_LOCATION` in the manifest
   forces a review with a video, although the app never requests it.
2. **Google Play and F-Droid can both share our existing release key**, so
   users can move between the GitHub APK and the store without losing
   data. On Play this must be chosen before the first open or production
   release. On F-Droid it needs reproducible builds.
3. **Android developer verification goes global in 2027.** After that, an
   APK from an unregistered developer can only be installed through a slow
   "advanced flow" or ADB. This hits the GitHub APK too, so the maintainer
   needs to register the package whatever we decide about Play.

---

## 1. Google Play

### Account, fee, identity

- One-time fee of US$25.
  [answer/6112435](https://support.google.com/googleplay/android-developer/answer/6112435)
- A personal account needs a government ID and proof that the developer
  has a real Android device. An organization account needs a D-U-N-S
  number (free, up to 28 days to get), an organization document and a
  verified website.
  [answer/10841920](https://support.google.com/googleplay/android-developer/answer/10841920?hl=en),
  [answer/13634885](https://support.google.com/googleplay/android-developer/answer/13634885?hl=en),
  [verification FAQ](https://developer.android.com/developer-verification/guides/faq)
- **New personal accounts** must run a closed test with **at least 12
  testers opted in for 14 days in a row** before they can apply for
  production.
  [answer/14151465](https://support.google.com/googleplay/android-developer/answer/14151465)
- **Android developer verification:** enforced since 30 September 2026,
  but only in Brazil, Indonesia, Singapore and Thailand. It goes global in
  2027 (no exact date). Unregistered apps can then only be installed or
  updated through the "advanced flow" or ADB. A Play Console account
  registers the package for us, including for copies we ship outside Play.
  If the GitHub APK is signed with a different key from Play's, that key
  must be added to the registration too.
  [verification FAQ](https://developer.android.com/developer-verification/guides/faq),
  [Play Console guide](https://developer.android.com/developer-verification/guides/google-play-console),
  [open-source guide](https://developer.android.com/developer-verification/guides/open-source-app-registration)

### Build format and target API

- New apps must be uploaded as an Android App Bundle (AAB), not an APK.
  [App Bundle](https://developer.android.com/guide/app-bundle)
- Since 31 August 2026, new apps and updates must target **API 36** or
  higher. The next raise is not announced yet.
  [target SDK](https://developer.android.com/google/play/requirements/target-sdk),
  [answer/11926878](https://support.google.com/googleplay/android-developer/answer/11926878)
- `targetSdk` comes from Flutter's default today. Our reading: pin it in
  `build.gradle.kts` so a Flutter upgrade does not change it by surprise.

### Signing: keep one key for GitHub and Play

- Play App Signing lets us upload our **existing** app signing key
  ("Change key", then "Export and upload" with Google's PEPK tool). Then
  Play installs and GitHub APKs carry the same signature and update each
  other.
- The key can only be chosen "before a release is rolled out in the open
  testing or production track". So decide this before the first open or
  production release.
- CI then signs uploads with a separate **upload key**. If the upload key
  leaks, Google can reset it; the app signing key stays the same.
- The key must be RSA 2048 bits or more and valid past 22 October 2033.
  Check our key before the first upload.
  [app signing](https://developer.android.com/studio/publish/app-signing),
  [answer/9842756](https://support.google.com/googleplay/android-developer/answer/9842756)
- Open question: on Android 17 and later, new apps default to Google's
  "hybrid" (post-quantum) signing. No page says how this works with our own
  key, or whether a GitHub APK can still update a Play install there. Test
  on an Android 17 device with an internal-test build first. A later "key
  upgrade" on Play would break updates between GitHub and Play on newer
  Android, so never upgrade the key on Play without a plan for GitHub.
  [answer/7384423](https://support.google.com/googleplay/android-developer/answer/7384423)

### Review rules that matter for Dhruva

**Background location.** Just having `ACCESS_BACKGROUND_LOCATION` in the
manifest triggers a declaration form with a video, an in-app disclosure
and a privacy policy that covers location.
[answer/9799150](https://support.google.com/googleplay/android-developer/answer/9799150)
Android counts location read by a running location foreground service as
foreground access, even with the screen off.
[location permissions](https://developer.android.com/develop/sensors-and-location/location/permissions)
Dhruva never requests background location at run time, so **we should drop
it from the manifest.** Before that, test one case on a device: restoring
an armed anchor watch after a reboot or an app kill. Starting a location
service from the background is restricted
([background start](https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start)),
with or without this permission. If the restart is refused, the app must
fail safe: a "tap to resume anchor watch" notification and an alarm, never
silence. Google also previews a declaration even for foreground location
from 27 January 2027.
[answer/16909972](https://support.google.com/googleplay/android-developer/answer/16909972)

**Foreground service type.** Our service has type `location`. Play asks for
a description, what happens to the user if it is stopped, a video and a use
case. "Navigation" is the closest listed case; anchor watch is not named.
An armed watch with a Stop button fits the policy: started by the user,
visible, can be stopped, and harmful to defer.
[answer/13392821](https://support.google.com/googleplay/android-developer/answer/13392821?hl=en),
[answer/16559646](https://support.google.com/googleplay/android-developer/answer/16559646?hl=en),
[FGS types](https://developer.android.com/develop/background-work/services/fgs/service-types)

**Full-screen alarm.** From Android 14, `USE_FULL_SCREEN_INTENT` is granted
by default only to apps whose core function is alarms or calls. Others must
ask the user and "gracefully degrade".
[answer/13392821](https://support.google.com/googleplay/android-developer/answer/13392821?hl=en),
[Android 14 changes](https://developer.android.com/about/versions/14/behavior-changes-14)
Our reading: a chart plotter will not qualify. The anchor alarm must still
sound loudly and show a high-priority notification when the full-screen
screen is not allowed. This touches the alarm, so it needs a failure-path
test.

**All files access.** `MANAGE_EXTERNAL_STORAGE` is limited to a short list
of uses (file managers, backup, antivirus and so on). A chart viewer is
not on it, and the form asks why the system folder picker is not enough.
[answer/10467955](https://support.google.com/googleplay/android-developer/answer/10467955),
[manage all files](https://developer.android.com/training/data-storage/manage-all-files)
**Expect a rejection.** The Play build needs another way to open chart
folders: the system folder picker (Storage Access Framework) with
persisted access, or copying charts into the app's own storage.
[SAF](https://developer.android.com/training/data-storage/shared/documents-files),
[app storage](https://developer.android.com/training/data-storage/app-specific)
The engine reads charts by file path, so this is real work. It could be a
Play-only build flavour while GitHub and F-Droid keep All files access.

**Data safety and privacy policy.** The data safety form is required even
when an app collects nothing. Location used only on the device is not
"collected". The chart downloader (#36) adds the `INTERNET` permission;
the answer stays "no data collected", because Dhruva sends nothing about
the user: the chart servers see only the device's IP address and the
file asked for, as any download does. The privacy policy
(`docs/privacy.md`) says so, names the servers, and says Dhruva contacts
them only when the user taps a download button.
[answer/10787469](https://support.google.com/googleplay/android-developer/answer/10787469)
A privacy policy is required anyway, on a public HTTPS page (not a PDF).
[answer/10144311](https://support.google.com/googleplay/android-developer/answer/10144311)
GitHub Pages can host it.

**Navigation apps and disclaimers.** No Play policy names navigation apps or
asks for a "not for navigation" notice. The deceptive-behaviour rules still
require an honest listing, so the store text should say "Not for primary
navigation" and claim nothing more.
[answer/9888077](https://support.google.com/googleplay/android-developer/answer/9888077)

### CI and upload

- Build an AAB (`flutter build appbundle`) signed with the upload key, in
  a new job next to the APK job.
- Upload with the Google Play Developer API: a service account, then an
  edit, upload the bundle, set the track, commit. The **first** bundle must
  be uploaded by hand in Play Console.
  [edits](https://developers.google.com/android-publisher/edits),
  [getting started](https://developers.google.com/android-publisher/getting_started)
- Our release flow stays manual: CI uploads to the internal or closed
  track only; a person promotes to production in Play Console.

### Updates

- Users get updates from Play. Staged rollout works for updates only and
  does not raise the percentage by itself.
  [answer/6346149](https://support.google.com/googleplay/android-developer/answer/6346149)
- Review can take up to 7 days or longer.
  [answer/9859751](https://support.google.com/googleplay/android-developer/answer/9859751)

### Effort and risks

Effort: 1–2 weeks of app work (storage, alarm fallback, manifest), the
listing and forms, then at least 14 days of closed testing. Risks: the
storage rework; a rejection on the location form; the Android 17 signing
question; finding 12 testers who stay opted in for 14 days.

---

## 2. Snap Store

### Account and name

- A Snapcraft account uses Ubuntu One and costs nothing. `snapcraft
  register <name>` reserves the name, which cannot be changed later.
  [register](https://ubuntu.com/docs/snapcraft/stable/how-to/publishing/register-a-snap/)
- "Verified" publisher marks are for organisations; individuals can apply
  for "Star Developer".
  [verified accounts](https://forum.snapcraft.io/t/verified-accounts/34002)

### Confinement and plugs

- Use **strict** confinement. Classic is for compilers, IDEs, terminals
  and similar tools, and needs manual approval.
  [classic review](https://snapcraft.io/docs/reference/administration/reviewing-classic-confinement-snaps/)
- Plugs Dhruva needs now:
  - `home`, `audio-playback`, and the desktop set from the gnome extension
    (`desktop`, `wayland`, `x11`, `opengl`) connect automatically.
    [interfaces](https://snapcraft.io/docs/reference/interfaces/),
    [home](https://snapcraft.io/docs/reference/interfaces/home-interface/),
    [audio-playback](https://snapcraft.io/docs/reference/interfaces/audio-playback-interface/)
  - `removable-media` (charts on a USB stick or SD card) does **not**
    connect automatically. Auto-connect needs a forum request, a vote and
    publisher vetting. Until then users run `snap connect
    dhruva:removable-media` once.
    [removable-media](https://snapcraft.io/docs/reference/interfaces/removable-media-interface/),
    [auto-connect process](https://snapcraft.io/docs/reference/administration/process-for-aliases-auto-connections-and-tracks/),
    [publisher vetting](https://forum.snapcraft.io/t/process-for-performing-snap-publisher-vetting/43531)
  - `network` plug, for the chart downloader (#36) only.
- Plugs NMEA will need later (on hold until there is a boat with NMEA):
  - `serial-port` does not connect automatically, and its slot comes from
    a gadget snap or from experimental hotplug
    (`snap set system experimental.hotplug=true`). A store reviewer wrote
    in September 2026 that auto-connect for serial ports in the global
    store "is simply not possible". Every user would run `snap connect`
    by hand.
    [serial-port](https://snapcraft.io/docs/reference/interfaces/serial-port-interface/),
    [hotplug](https://snapcraft.io/docs/explanation/how-snaps-work/hotplug-support/),
    [forum reply](https://forum.snapcraft.io/t/auto-connect-request-wissance-zerial-serial-port/53142)
  - `raw-usb` gives raw USB access, not serial ttys; `hardware-observe`
    only reads hardware details. Neither connects automatically.
    [raw-usb](https://snapcraft.io/docs/reference/interfaces/raw-usb-interface/),
    [hardware-observe](https://snapcraft.io/docs/reference/interfaces/hardware-observe-interface/)
  - Our reading: serial NMEA in a snap will need a clear "connect your
    serial port" step in the app, or users of serial NMEA should use
    another channel.

### Build and upload

- Options: the Flutter plugin and gnome extension build from source, or
  the `dump` plugin packs our existing CI tarball. The Flutter plugin
  takes the head of a Flutter channel at build time, so it does not pin
  our Flutter version. Our reading: dumping the tarball on base `core22`
  (same as Ubuntu 22.04) is simpler and keeps one build for all Linux
  channels.
  [Flutter plugin](https://ubuntu.com/docs/snapcraft/stable/reference/plugins/flutter_plugin/),
  [gnome extension](https://ubuntu.com/docs/snapcraft/stable/reference/extensions/gnome-extension/),
  [dump plugin](https://ubuntu.com/docs/snapcraft/stable/common/craft-parts/reference/plugins/dump_plugin/),
  [bases](https://ubuntu.com/docs/snapcraft/stable/reference/bases/)
- CI: `snapcraft export-login` makes a credential, stored as the
  `SNAPCRAFT_STORE_CREDENTIALS` secret; `snapcore/action-build` and
  `snapcore/action-publish` build and upload.
  [authenticate](https://ubuntu.com/docs/snapcraft/latest/how-to/publishing/authenticate/),
  [action-build](https://github.com/snapcore/action-build),
  [action-publish](https://github.com/snapcore/action-publish)
- Channels are `edge`, `beta`, `candidate` and `stable`. CI can push every
  merge to `edge` and a release to `candidate`; a person promotes to
  `stable`.
  [channels](https://snapcraft.io/docs/explanation/how-snaps-work/channels-and-tracks/)

### Signing, review, updates

- The store signs each upload. We keep only the store credential.
  [publishing process](https://ubuntu.com/docs/snapcraft/latest/explanation/snap-publishing-process/)
- An upload goes live once the automated review passes.
- snapd checks for updates four times a day and installs them by itself.
  Users can hold updates (`snap refresh --hold`).
  [manage updates](https://snapcraft.io/docs/how-to-guides/manage-snaps/manage-updates/)
  Auto-refresh on a boat at sea: our reading is that this is fine because
  a person still chooses what reaches `stable`.

### Effort and risks

1–2 days. Risks: the `removable-media` connect step confuses users;
serial NMEA later is awkward in a strict snap.

---

## 3. Our own apt repository

### Accounts and keys

- No account or fee beyond GitHub. The maintainer creates one **OpenPGP
  key** that signs the repository, and keeps it offline with a backup. CI
  gets it as a GitHub secret (or a signing subkey, so the main key stays
  offline).

### How users add it

- Publish the public key as a binary `.gpg` file. Users save it under
  `/etc/apt/keyrings/` and add a deb822 `.sources` file with
  `Signed-By:` pointing at it. Never `apt-key` or `trusted.gpg.d`: a key
  there is trusted for every repository.
  [UseThirdParty](https://wiki.debian.org/DebianRepository/UseThirdParty),
  [sources.list(5)](https://manpages.debian.org/trixie/apt/sources.list.5.en.html),
  [apt-secure(8)](https://manpages.debian.org/trixie/apt/apt-secure.8.en.html),
  [apt-key(8)](https://manpages.debian.org/bookworm/apt/apt-key.8.en.html)
- The wiki also suggests a pin file at priority 100, so our repo can never
  replace distribution packages.
  [UseThirdParty](https://wiki.debian.org/DebianRepository/UseThirdParty)
- No official guidance on key lifetime was found. The official way to
  rotate a key is a `-keyring` package that installs the new key before
  the old one expires.

### Build and upload

- Make the `.deb` from the CI tarball with `dpkg-deb --build
  --root-owner-group`, with `Depends` from `dpkg-shlibdeps`.
  [dpkg-deb](https://manpages.debian.org/trixie/dpkg/dpkg-deb.1.en.html),
  [dpkg-shlibdeps](https://manpages.debian.org/trixie/dpkg-dev/dpkg-shlibdeps.1.en.html)
- Built on Ubuntu 22.04 it needs glibc 2.35 or newer: Ubuntu 22.04+ and
  Debian 12+, not Debian 11. Debian 13 renamed GTK 3 to
  `libgtk-3-0t64`; test the package there.
  [libc6 jammy](https://packages.ubuntu.com/jammy/libc6),
  [64-bit time](https://wiki.debian.org/ReleaseGoals/64bit-time)
- Lay out and sign the repository with `reprepro` (Debian's suggestion for
  small archives) or `aptly`.
  [Setup](https://wiki.debian.org/DebianRepository/Setup),
  [Format](https://wiki.debian.org/DebianRepository/Format)
- Host on GitHub Pages: site at most 1 GB, a soft limit of 100 GB of
  traffic a month, 10-minute deploy timeout. A deploy from Actions replaces
  the whole site, so the package pool must be kept between runs (for
  example on a `gh-pages` branch). Keep only the last few versions.
  [Pages limits](https://docs.github.com/en/pages/getting-started-with-github-pages/github-pages-limits)

### Updates

Users get new versions with `apt update && apt upgrade`. The release
workflow would add the `.deb` only after a person publishes the GitHub
release.

### Launchpad PPA and official Debian

- **PPA: not practical now.** Launchpad takes source uploads only and
  builds them with no direct internet, so the Flutter SDK, all pub
  packages and all crates would have to be vendored into the source
  package. It serves Ubuntu only and has an 8 GiB quota. It also needs the
  maintainer's own GPG key.
  [PPA](https://ubuntu.com/docs/launchpad/user/reference/packaging/ppas/ppa/),
  [build farm](https://ubuntu.com/docs/launchpad/developer/reference/services/build-farm/)
- **Official Debian: not practical now.** Flutter is now in Debian
  (`flutter` in forky and sid, not trixie), but every crate and pub package
  would need its own Debian package. On top of that: an ITP bug, a
  sponsor, the NEW queue, and no promised timeline. Worth revisiting once
  Dhruva is stable, ideally with a Debian volunteer.
  [flutter in sid](https://packages.debian.org/sid/flutter),
  [Rust packaging policy](https://wiki.debian.org/Teams/RustPackaging/Policy),
  [mentors](https://mentors.debian.net/intro-maintainers/),
  [mentors FAQ](https://wiki.debian.org/DebianMentorsFaq)

### Effort and risks

1–2 days. Risks: a leaked or lost repo key (every user must re-add the
repo); the GitHub Pages size limit as versions pile up.

---

## 4. Flathub

### Account and app id

- Submit by pull request to `flathub/flathub` against the `new-pr`
  branch. A GitHub account with two-factor login is needed. No fee is
  mentioned.
  [submission](https://docs.flathub.org/docs/for-app-authors/submission)
- The id's domain must belong to the project and be reachable over HTTPS.
  For the "verified" mark, put a token at
  `/.well-known/org.flathub.VerifiedApps.txt` or in a DNS record.
  `org.dhruvanav.dhruva` therefore needs us to own `dhruvanav.org`; if we
  don't, use an `io.github.` id instead. **Decide before submitting**:
  changing the id later is hard.
  [requirements](https://docs.flathub.org/docs/for-app-authors/requirements),
  [verification](https://docs.flathub.org/docs/for-app-authors/verification)

### Review rules

- Build from source, with no network during the build. "Binary or
  precompiled files must not be present." Our CI tarball cannot be used.
  [requirements](https://docs.flathub.org/docs/for-app-authors/requirements)
- An AppStream MetaInfo file is required (licence `GPL-3.0-or-later`,
  launchable, releases, content rating, at least one screenshot). The repo
  has none yet. `flatpak-builder-lint` checks every build; a person reviews
  the permissions.
  [MetaInfo](https://docs.flathub.org/docs/for-app-authors/metainfo-guidelines),
  [linter](https://docs.flathub.org/docs/for-app-authors/linter),
  [review](https://docs.flathub.org/docs/for-team-members/review)
- Permissions: Wayland with X11 fallback, `--device=dri`,
  `--socket=pulseaudio`, `--share=network` for the chart downloader
  (#36) only, and portals before broad file access. If the
  folder picker does not keep access to chart folders after a restart, we
  need `--filesystem=home:ro` (or similar) with a stated reason. Serial
  ports for NMEA later will probably need `--device=all` (our reading;
  the docs don't mention serial).
  [sandbox permissions](https://docs.flatpak.org/en/latest/sandbox-permissions.html),
  [portals](https://docs.flatpak.org/en/latest/portals.html)

### Build

- Rust comes from the `org.freedesktop.Sdk.Extension.rust-stable`
  extension, with `flatpak-cargo-generator` turning `Cargo.lock` into
  offline sources.
  [rust-stable](https://github.com/flathub/org.freedesktop.Sdk.Extension.rust-stable),
  [builder tools](https://github.com/flatpak/flatpak-builder-tools)
- Flathub has no official Flutter guide. Flathub asks Flutter apps to
  build from source, and the community tool `flatpak-flutter` pins the SDK
  and makes offline pub and cargo sources.
  [Flathub post](https://discourse.flathub.org/t/to-all-publishers-of-flutter-apps-lets-build-from-source/8682),
  [flatpak-flutter](https://github.com/TheAppgineer/flatpak-flutter)
- Flathub's own build servers build and publish. Our CI only regenerates
  the manifest sources for each release.

### Signing and updates

- Flathub signs its repository. We keep no signing key.
- Each new version is a pull request to our app's repo under the Flathub
  organisation; a checker bot can open these for us. Users get it through
  their software centre or `flatpak update`.
  [maintenance](https://docs.flathub.org/docs/for-app-authors/maintenance)

### Effort and risks

3–5 days the first time, then a regenerated-sources PR each release.
Risks: the offline Flutter + Rust build; the file-access review; the app
id decision.

---

## 5. F-Droid

### Account and process

- No account fee. We open a merge request to `fdroiddata` (or a request
  issue). F-Droid builds the app from our source itself. An accepted app
  appears about 24–48 hours after merge. The app id should be on a domain
  we control.
  [quick start](https://f-droid.org/docs/Submitting_to_F-Droid_Quick_Start_Guide/),
  [inclusion policy](https://f-droid.org/docs/Inclusion_Policy/)

### Review rules

- **Google Play Services is forbidden**; apps that need it are rejected.
  [inclusion policy](https://f-droid.org/docs/Inclusion_Policy/),
  [anti-features](https://f-droid.org/docs/Anti-Features/)
- **Blocker:** the `geolocator` plugin's Android side compiles in
  `play-services-location`. Its `forceLocationManager` option only picks a
  client at run time; the library stays in the APK. Fix: replace it with a
  small in-repo plugin that uses Android's `LocationManager`. None of our
  other plugins pull in Google libraries.
  [geolocator_android](https://pub.dev/packages/geolocator_android),
  [its build.gradle](https://raw.githubusercontent.com/Baseflow/flutter-geolocator/main/geolocator_android/android/build.gradle)
- No F-Droid rule against `MANAGE_EXTERNAL_STORAGE` or background location
  was found. The F-Droid client itself uses All files access.
  [client FAQ](https://f-droid.org/docs/FAQ_-_Client/)
- Flutter builds are supported (an official template and Flutter
  srclib). There is no official Rust guide, but other apps build Flutter
  with Rust and `flutter_rust_bridge` there.
  [Flutter template](https://gitlab.com/fdroid/fdroiddata/-/raw/master/templates/build-flutter.yml),
  [build metadata](https://f-droid.org/docs/Build_Metadata_Reference/)

### Signing

- By default F-Droid signs with its own key. Then GitHub and F-Droid
  installs cannot update each other: switching means uninstalling, which
  loses settings and an armed anchor watch.
- F-Droid ships **our** signature only if its build is byte-for-byte the
  same as ours (reproducible builds). Set `Binaries:` to our GitHub APK
  URL and `AllowedAPKSigningKeys:` to our certificate's SHA-256. This
  needs a pinned toolchain, a fixed build path and
  `--remap-path-prefix` for Rust.
  [reproducible builds](https://f-droid.org/docs/Reproducible_Builds/),
  [developer FAQ](https://f-droid.org/docs/FAQ_-_App_Developers/),
  [signing](https://f-droid.org/docs/Signing_Process/)

### Updates

`UpdateCheckMode: Tags` and `AutoUpdateMode: Version` make F-Droid build
each new git tag. It builds about once a day, so a version can take a few
days to appear.
[build metadata](https://f-droid.org/docs/Build_Metadata_Reference/)

### Effort and risks

geolocator swap 1–3 days, recipe 2–5 days, reproducible APK 2–5 days and
open-ended. Main risk: if the build never reproduces, F-Droid users are
stuck on F-Droid's key. Developer verification also applies to F-Droid
apps from 2027.
[open-source registration](https://developer.android.com/developer-verification/guides/open-source-app-registration)

A smaller repository that ships our own signed APK exists, but its limit
is 30 MB per app and our v0.1.0 APK is about 40 MB.
[inclusion policy](https://izzyondroid.org/docs/general/AppInclusionPolicy/)

---

## Recommended order

1. **Register the package for Android developer verification** (through a
   Play Console account, which also starts the Play path). This protects
   the GitHub APK before 2027.
2. **Own apt repository.** Small, uses the existing tarball, no third-party
   review.
3. **Snap Store.** Small; reuses the tarball through the `dump` plugin.
4. **App changes needed by both Android stores** (one PR): drop
   `ACCESS_BACKGROUND_LOCATION` after the restart test; make the anchor
   alarm work without full-screen intent; replace `geolocator` with a
   `LocationManager` plugin; pin `targetSdk`; add an AAB build.
5. **Google Play**: upload our release key to Play App Signing, internal
   test (including the Android 17 signing test), 14-day closed test with
   12 testers, then production. Do the storage rework (folder picker) for
   the Play build before submitting.
6. **Flathub**: needs the app id decision, a MetaInfo file and an offline
   source build.
7. **F-Droid**: after step 4, with reproducible builds so it can keep our
   signature.

Each step needs its own plan before code, and the storage rework needs a
small design note (it changes how the engine opens charts).

## Done by hand vs done by CI

**The maintainer does by hand** (no session handles accounts, payments or
keys):

- Create a Google Play developer account, pay US$25, pass the identity
  check; decide personal or organization (D-U-N-S).
- Register the package for developer verification; add the GitHub key if
  it differs from Play's.
- Check the release key (RSA 2048+, valid past 22 Oct 2033); export it
  with PEPK and upload it to Play App Signing before the first open or
  production release.
- Create a Play **upload key**, keep it backed up, and put it into GitHub
  secrets.
- Create a Google Cloud service account for the Play API, give it access
  in Play Console, and put its JSON key into a GitHub secret.
- Upload the first AAB by hand; fill in the store listing, data safety
  form, foreground-service form and content rating; record the videos.
- Write and publish the privacy policy page.
- Find 12 closed-test testers for 14 days; promote releases to production.
- Create a Snapcraft (Ubuntu One) account, register the name, run
  `snapcraft export-login`, store the credential as a secret; promote to
  `stable`; file the `removable-media` auto-connect request.
- Create the apt repository OpenPGP key, back it up offline, put a
  signing subkey into a GitHub secret.
- Decide the app id (own `dhruvanav.org` or use `io.github.`); place the
  Flathub verification token; open the Flathub submission PR.
- Open the F-Droid merge request and answer its reviewers.

**CI can do** (once the secrets exist):

- Build the AAB signed with the upload key and upload it to the internal
  or closed track.
- Build and upload the snap to `edge` on merge and to `candidate` on a
  release.
- Build the `.deb`, add it to the repository, sign the index and publish
  to GitHub Pages after a release is published.
- Regenerate the Flathub offline sources for each release.
- Keep the GitHub APK build reproducible, so F-Droid can match it.

Nothing reaches users without a person: Play production, Snap `stable`,
the apt repository and Flathub all wait for a release a person published.

<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Testing Dhruva: a guide for testers

Thank you for testing Dhruva, an open-source chart plotter for sailors. This is
the Android closed test on Google Play. You need an Android phone or
tablet (Android 8 or newer).

> **Not for primary navigation.** Dhruva has no certification and can be
> wrong. Test it alongside your normal navigation: official charts, a
> proper watch and your usual instruments. Never rely on Dhruva alone,
> least of all on its alarms.

## Join the test

1. Open the opt-in link you were sent, on the phone you will test with.
   Sign in with the Google account that is on that phone.
2. Tap **Become a tester**.
3. Tap the Play Store link on that page and install **Dhruva**. Or search
   for it in the Play Store.
4. Updates arrive through Play like any other app.

**To leave:** open the opt-in link again and tap **Leave the test**, then
uninstall Dhruva. Uninstalling deletes the charts you imported into
Dhruva, so keep your originals.

## First start

Dhruva opens on the chart. There is no menu bar; the buttons are on the
right. See [First start and the simulator](first-start.md).

- Allow **location** when asked. Without it Dhruva has no boat position.
- Allow **notifications** when asked, so the man overboard alarm can show.
- No boat handy? Use the simulator: **Menu → Settings → GPS → Simulator**.

Dhruva collects nothing about you. See the [privacy policy](../privacy.md).

## Get charts

Use only charts you are allowed to use. Read the terms of any chart you
download or copy. Official charts are best; free sources are for trying
Dhruva.

You can add charts in three ways. Details are in
[Charts](charts.md).

1. **Download in Dhruva.** Open **Menu → Settings → Charts →
   Get charts**. Find your area (pan the small map on a phone, or the chart
   on a laptop): OpenSeaMap or NOAA. The list shows the packs there. Tap
   **Download** on a row and follow it in the row; when it is done, tap
   **Details**, then **Show on chart**. This is the only time Dhruva
   uses the internet. Big files: use Wi-Fi.
2. **Import from files.** If you already have chart files on the phone,
   tap **+ Add charts** in **Settings → Charts**, then **Import files**
   (or **Import a folder**). Dhruva copies them in.
3. **Copy over USB.** Plug the phone into a computer, copy the charts to
   the folder shown in **Settings → Charts**, then tap **Rescan
   charts**.

## Try it

Use Dhruva however you like: at home, on the water, with the simulator.
There is no list to work through. If something is wrong or missing, tell
us. If you stop using it, tell us why.

## Send feedback

Please report problems on GitHub:
[github.com/sunayg/dhruva-nav/issues](https://github.com/sunayg/dhruva-nav/issues).
Tap **New issue**. You need a free GitHub account. If you don't have one,
send your report to the person who invited you.

Copy this and fill it in:

```
Phone model:
Android version:
Dhruva version (Settings → About):

What I did, step by step:
1.
2.

What I expected:
What happened (the words on any strip or message, exactly):

Screenshot attached: yes / no
```

A screenshot helps a lot. Leave out anything private: GitHub issues are
public. Please don't post your exact home location.

More help: [Troubleshooting](troubleshooting.md).

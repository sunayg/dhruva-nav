<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Testing Dhruva: a guide for testers

Thank you for testing Dhruva, a free chart plotter for sailors. This is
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

**Stay opted in for 14 days.** Google requires a group of testers to
stay opted in for 14 days in a row. If you leave early, the test may not
count. Keep the app installed, and open it now and then.

**To leave:** open the opt-in link again and tap **Leave the test**, then
uninstall Dhruva. Uninstalling deletes the charts you imported into
Dhruva, so keep your originals.

## First start

Dhruva opens on the chart. There is no menu bar; the buttons are on the
right. See [First start and the simulator](first-start.md).

- Allow **location** when asked. Without it Dhruva has no boat position.
- Allow **notifications** when asked, so the man overboard alarm can show.
- No boat handy? Use the simulator: **Menu → Settings → Simulator**.

Dhruva collects nothing about you. See the [privacy policy](../privacy.md).

## Get charts

Use only charts you are allowed to use. Read the terms of any chart you
download or copy. Official charts are best; free sources are for trying
Dhruva.

You can add charts in three ways. Details are in
[Charts](charts.md).

1. **Download in Dhruva.** Open **Menu → Settings → Chart folders →
   Get charts**. Pick your area on the **Map** tab or in the **List**
   tab: OpenSeaMap or NOAA. Check the sizes on its screen and tap
   **Download**. Follow it in the **Downloads** tab; when it is done, tap
   **Details**, then **Show on chart**. This is the only time Dhruva
   uses the internet. Big files: use Wi-Fi.
2. **Import from files.** If you already have chart files on the phone,
   pick **Import files** (or **Import a folder**) in Settings → Chart
   folders. Dhruva copies them in.
3. **Copy over USB.** Plug the phone into a computer, copy the charts to
   the folder shown in **Settings → Chart folders**, then tap **Rescan
   charts**.

## What to try in the first week

- Start Dhruva and check the boat position appears (or use the simulator).
- Add charts one way, then another. Do they show where they should?
- Pan and zoom the chart. Change Day, Dusk and Night. Is Night dark
  enough, with no white?
- Make a mark and a route, and follow the route. See
  [Marks, routes and tracks](routes-marks-tracks.md) and
  [Following a route](following.md).
- Record a track while you walk or drive, then look at it.
- Try the man overboard button and stop the alarm. See
  [Man overboard](mob.md).
- Turn the phone off and on again, and lock the screen for a while. Does
  everything come back?
- On the water, if you can: compare Dhruva with your usual chart plotter
  or paper chart.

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

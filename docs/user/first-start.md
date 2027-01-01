<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# First start and the simulator

## The first start

Dhruva opens on the chart screen. The chart fills the screen. There is no
menu bar:

- **Buttons on the right**: the red MOB button first, then the **Charts**
  button (the layers icon), **Menu** and the centre button (`Centre on boat` /
  `Centred on boat`).
- **Instruments along the bottom**: SOG (speed over ground, kn), COG
  (course over ground), POS (position). While you follow a route, DTW,
  BTW and XTE join them (see [Following a route](following.md)). Tap POS
  for the position panel.

**Menu** has these rows: **Routes**, **Tracks**, **Marks**, **Anchor** (on
Linux only), one for each plugin page, and **Settings**. On a wide window
the menu is in the sidebar and has a **Charts** row first. At the bottom
are **Auto**, **Day**, **Dusk** and **Night**, for the colours (see
[Display](display.md#auto-day-dusk-and-night)).

With no charts yet you see the built-in world base map: land outlines,
enough to find your way round the globe but not for navigation. Dhruva
then asks one thing at a time, until you have charts.

1. **GPS.** On Android, a strip says `GPS is off. It shows where you
   are.` Tap **Turn on** and allow it, or **Not now**. The card about
   charts waits for your answer.
2. **Looking.** With GPS on, a strip says `Looking for GPS. The first
   position can take a minute.` After 20 seconds the card `Where do you
   sail?` comes too.
3. **Found.** At the first position the chart goes to the boat, unless you
   have moved the chart yourself or picked a place. The card says `No
   charts yet` and offers the charts for where you are, with who makes
   them and their size. **Download** gets them; **All areas** opens the
   whole list (see [Charts](charts.md#get-charts)).
4. **No GPS.** After **Not now** or a refusal, the card says `Where do you
   sail?`. Tap `Town, sea or country` and pick a place. The chart goes
   there and the card offers its charts. The GPS strip stays, so you can
   still turn GPS on.
5. **Download** shows a bar in the card, with **Cancel**. When it is done,
   the chart zooms to the new charts. With no internet the card says so
   and has **Try again** and **Add files**. On mobile data, or with too
   little space, **Download** opens the download page, which asks first.

Where there is nothing to download for the place, the card says `No charts
to download here.`, with **Add files** and **All areas**. Nothing goes over
the internet before you tap **Download**.

Later the card may say `No chart here`: you have charts, but none covers
the middle of the screen. It shows only when you are zoomed in far enough
to expect one (zoom level 10, where a phone shows some 20 to 35 nautical miles
across, or closer).

Close either card with **×** and it stays away until you start Dhruva
again. A download you started goes on; see it in **Get charts**.
It also gets out of the way while you draw a route, pick an area or a
place, have a man overboard up, or an alarm shows.

**On Android** Dhruva does not ask for your location at launch. A strip
says `GPS is off`: tap **Turn on** and allow it, or the boat position and
MOB get nothing from the device GPS. **Not now** is there only while you
have no charts and have not answered yet. (A phone or tablet does not run the
anchor watch: see [Anchor watch](anchor-watch.md#where-it-runs).) Dhruva
also asks to show notifications the first time a MOB starts; allow that
too, so the alarm can show on the lock screen.

Besides that, the strip has one button:

- **Turn on** asks for the permission. If location is off on the device, it
  opens Android's location settings instead.
- **Settings** opens Dhruva's page in Android's settings, once Android will
  not ask again.

Come back to Dhruva afterwards and the GPS starts by itself. Once you have
given the permission, it starts by itself at every launch.

**On Linux** the position comes from the system location service
(GeoClue). Many laptops have no GPS; they may show no position or only a
rough one from the network. If the strip says `No GPS found`, **Set up**
opens **Settings → GPS**. With no charts yet, the order above is the same,
with **Set up** as the strip's button. Use the simulator to try things out.

**Settings → GPS** starts with the state: `GPS is working`, `Looking for
GPS`, or `GPS is off` (on Linux `No GPS found`). On Android the
**Battery** row opens the battery settings: turn off battery optimisation
for Dhruva there, so a track goes on with the screen off.

Until there is a position, **Start track** on the Tracks page is off, and
the centre button reads `No position`.

Until the first position arrives, the chart opens where you last left it.
The very first time, it shows the whole world, and goes to the boat at the
first position (see above).
Once a position comes in, the centre button keeps the boat in the middle
of the chart. Pan the chart by hand and it stops following; tap the
centre button to follow again.

## Panels on a phone

On a narrow window, what you open on the chart (a mark, **Info**,
**Charts on screen**, a tide station, a plugin's page and so on) is a panel
over a live chart. Drag the chart to move it behind the panel, pinch to
zoom, and tap or hold as usual. A tap on the chart does not close the panel;
**×** does.

The panel has three heights: low (the title and main button, with your
instruments in view under it), half and full. Drag its handle or title, or
tap either of them for the next height. With the phone upright, the time bar,
when it shows, sits on top of a panel at half or full. With the phone on its
side the panel is on the right and is either low or open; open, the
instruments are beside it (on a very small phone with a wide panel, partly
under it). Turn the phone back and the panel has its height again.

**Back** goes back a page in the panel, then closes it. On the bare chart it
says `Press again to leave`.

## When the position is old

If no position comes for 15 seconds, or the device GPS goes off, Dhruva
stops showing the last one as if it were now:

- A strip says `NO GPS POSITION — last one at 14:32` (or
  [`GPS is off`](troubleshooting.md#gps), with its button).
- SOG, COG and a route's DTW, BTW and XTE show dashes.
- The position stays, quieter, labelled `LAST POS 14:32`.
- The boat is a hollow ring with a `?`: the last known place.
- The centre button reads `Last position`, with a no-GPS sign, and hovering
  shows no range and bearing.
- **Start track** and dropping the anchor at the boat wait for a new
  position. A recording can always be stopped.
- Holding the boat does not use its old position: a mark goes where you
  held, and the small menu says `GPS is old: a mark goes where you held.`

It all comes back with the next position.

Next: [add your charts](charts.md).

## The simulator

The simulator is a pretend boat, for trying Dhruva on land.

1. Open **Menu → Settings → GPS**.
2. Turn on the **Simulator** switch.
3. Change **Speed (kn)** (0 to 99) and **Course (°T)** (0 to 360) if you
   like. They save when you leave the box, and the boat carries on from
   where it is.

The pretend boat starts at the centre of the chart and sails at that speed
and course. While it runs, a banner at the top of every screen says
`SIMULATOR — not real GPS`, so a pretend position is never taken for a
real one. The simulator is off again after Dhruva restarts.

On Linux you can also start Dhruva with the simulator already running:
set `DHRUVA_SIM=1` in the environment before you start it. It then starts
at the centre of the chart. To start somewhere else, give a position
instead: `DHRUVA_SIM=50.8,-1.3` (latitude, longitude in degrees).

How the simulator meets the safety features:

- **Anchor watch**: uses simulator positions only until the first real
  GPS position arrives, then real ones only. See
  [Anchor watch](anchor-watch.md#the-simulator-and-the-anchor-watch).
- **MOB**: uses a simulator position only when no real GPS position has
  come in since the simulator started.
- **Everything else** (the boat on the chart, route following, track
  recording) uses only the simulator while it runs.

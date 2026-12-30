<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Sizes and colours

## Size

**Menu → Settings → Display → Size**:

- **Comfortable**: large buttons and text, for touch screens and for use
  under way.
- **Compact**: smaller buttons, more chart, for a laptop with a mouse.
  In Compact the instrument numbers can fold to a thin bar
  (**Hide instruments** / **Show instruments**).
- **Auto** picks Compact on Linux and Comfortable on Android; the line
  under it says which.

In every size, buttons stay big enough to hit, the instrument numbers
stay large, and the safety strips and alarm screens never shrink or hide.

## On a laptop

A window wide enough (a laptop, a tablet held sideways) shows the chart
with a sidebar on the right. MOB and **Centre on boat** are at its top.
Below them is the menu, or the page you opened from it; **‹** goes back.
**Hide** shrinks it to a thin strip with MOB and Centre; your
choice is kept. On a short screen the sidebar folds by itself so the
safety strips keep their room. A phone held sideways keeps the phone
layout.

## Auto, Day, Dusk and Night

Pick **Auto**, **Day**, **Dusk** or **Night** at the bottom of the menu.
The line under them says what shows now and until when, such as
`Night until first light, 06:40`.

- **Day**: bright, for sunlight.
- **Dusk**: darker.
- **Night**: red on black on every screen, with no white anywhere, to
  keep your night vision. On vector charts the water goes from near black
  (deep) to dark blue (shallow), drying areas are dark green and land is
  dark brown, so you can tell them apart on a dimmed screen. Places with no
  depth data are dark grey. Marks, lines and text are brightened to stand
  out.

The colours apply to every screen and every chart.

### Auto

**Auto** follows the sun where the boat is:

| Time | Colours |
|---|---|
| From sunrise to sunset | Day |
| Civil twilight: after sunset and before sunrise, with the sun less than 6° below the horizon | Dusk |
| The rest of the night | Night |

It works without internet. It uses the current position, or else the last
known one, which Dhruva keeps after a restart. A simulator position is not
kept. If Dhruva has never had a position, the colours stay as they are and
the line says `Auto needs GPS`.

### Picking a colour yourself

With Auto on, a **Day**, **Dusk** or **Night** that you pick holds until
the next sunrise or sunset. Then Auto goes on. There are two exceptions:

- **Day** or **Dusk** picked in the evening twilight ends when it gets
  dark.
- **Night** picked between sunset and first light ends at first light, so
  Dusk comes before Day.

Where the sun does not rise or set for 24 hours, your choice ends after
24 hours.

While an anchor alarm screen or a MOB screen is up, Auto may make the
colours darker but never brighter. The brighter change comes when you
close that screen.

### Turning Auto off

Turn off **Auto colours** under **Menu → Settings → Display**. The menu
then shows **Day**, **Dusk** and **Night** only, and your choice stays
until you change it.

### After an update

Nothing changes at once. The Day, Dusk or Night you had counts as a colour
you picked, so the first change comes at the next sunrise or sunset. Dhruva
says once `Colours now follow the sun`. A new installation starts on Auto.

## Bearings: true or magnetic

All bearings are true unless you choose otherwise. Under
**Settings → Display**:

- **Bearings**: **True**, **Magnetic** or **Both**. Every bearing says °T
  or °M.
- **Variation** (shown only for Magnetic or Both): **Automatic**
  works it out from the World Magnetic Model built into Dhruva. **Manual**
  lets you type it, like `3.5 W` or `2 E`; it saves when you leave the
  box.
- Under Automatic, **Update** takes a newer `WMM.COF` model file;
  **Remove file** goes back to the built-in one.

Magnetic values are only for display. The alarms and route following
always work in true bearings.

Dhruva warns when magnetic values may be wrong: when the model is out of
date, when the device date looks wrong, and near the magnetic poles
("Compass unreliable near the magnetic pole").

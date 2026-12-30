# Night mode: clear depths, land and menu text

Issues: #335 (chart), #337 (menu). Planned 2026-12-30. **Not to be built
until Sunay says so.** The two are independent and can be separate PRs.

## Part 1: chart areas (#335)

**Cause.** The S-52 night table gives deep and medium deep one near black,
medium shallow and very shallow another, and land and drying areas two more.
Nothing is dimmed twice. ENC and CM93 share the table.

**Picked by Sunay, 2026-12-30: Softer.** Use that column.

**Design.** Dhruva sets its own Night colours for areas: water goes from near
black (deep) to dark blue (shallow), drying is dark green, land dark brown.
Red stays for the controls. Day and Dusk do not change.

| Token | Now | Clearer (not picked) | Softer (picked) |
|---|---|---|---|
| `DEPDW` deep | 7, 7, 7 | 4, 5, 7 | 4, 5, 7 |
| `DEPMD` medium deep | 7, 7, 7 | 8, 20, 32 | 7, 16, 26 |
| `DEPMS` medium shallow | 3, 4, 19 | 12, 31, 54 | 10, 27, 47 |
| `DEPVS` very shallow | 3, 4, 19 | 15, 42, 76 | 14, 38, 68 |
| `DEPIT` drying | 8, 11, 9 | 22, 44, 31 | 18, 38, 28 |
| `LANDA` land | 13, 10, 8 | 44, 33, 19 | 38, 29, 17 |
| `CHBRN` built-up | 15, 13, 5 | 54, 41, 20 | 47, 36, 18 |
| `LANDF` land features | 23, 17, 5 | 95, 74, 34 | 88, 68, 32 |

The least colour difference between any two of the first six (CIE76) is 0
now, 8.8 in Clearer and 7.2 in Softer.

Lighter shallows lower the contrast of marks, so Night marks get about
1.25 times more gain in `lift.rs`, within today's limits (no channel over
225, greys at most 120). Worked out for ten mark colours, all keep at least
3:1 on every area in Softer; the lowest is about 3.2 (`CHBLK`).

**Steps** (failing test first)
1. `crates/dhruva-s52/tests/library.rs`: new test that at Night the four
   depths, drying and land each differ from every other by at least 7
   (CIE76), and that the water gets lighter from deep to shallow. Replace the
   Night part of `area_tokens_and_day_are_unchanged` with the Softer column;
   Day and Dusk still match the file. Add `DEPIT` and `LANDA` to the areas
   marks must reach 3:1 on.
2. `crates/dhruva-s52/src/colours.rs`: a Night table for the eight tokens,
   used on load. `chartsymbols.xml` stays as it is.
3. `crates/dhruva-s52/src/lift.rs`: raise the Night gains until step 1
   passes. `boundaries_quieter_than_dangers_and_contour_brighter` must hold.
4. `app/lib/theme.dart` `ShoreColours.night` and
   `app/test/depths_page_test.dart`: the same colours, for the Depths page.
5. `CLAUDE.md` (night mode line), the vector chart design ("Night colours"),
   `docs/user/display.md`: areas now have Dhruva's own night colours.

**Check before merging**
- Night wind colours over the new water. By calculation, neighbouring depths
  stay apart under the wash at three strengths; look at it on a chart too.
  `deep_water_colour` (the key's ground) turns from 7, 0, 0 to 4, 0, 0 at
  Night.
- Areas with no data (`NODTA`) stay 7, 7, 7, close to deep water, and are
  told apart by their pattern: check that it shows.
- The edge where a vector chart meets the base map (sea black, land
  30, 10, 0).
- ENC and CM93, on a real dimmed phone.

**Picture charts** do not change. BSB charts use their own night palette or a
dark red version; MBTiles are dimmed to 30 %.

## Part 2: menu and list text (#337)

**Cause.** The theme asks for `titleLarge` in list rows, but takes it from a
text theme that has no sizes yet, so rows fall back to 14 sp. Dialogs, snack
bars, pop-up menus and tooltips take their styles the same way.

**Design.** List rows use `DhruvaSizes.rowTitle`, as chart rows do: 22 sp in
Comfortable, 16 sp in Compact, in every colour mode. Row heights stay. No
wording changes.

**Night red.** `#B00000` has about 2.85:1 contrast on black. `#D00000` has
about 3.8:1. This would change every Night screen, so it is a separate choice.

**Steps** (failing test first)
1. Widget test: a menu row is 22 sp in Comfortable and 16 sp in Compact, in
   all three modes, and no text style in the theme lacks a size.
2. `app/lib/theme.dart` `_build`: build the component styles from a text
   theme with sizes, and use `sizes.rowTitle` for `listTileTheme`.
3. Look at every `ListTile` and `SwitchListTile` (chart sheet, chart folder,
   GPS settings, tapped object, chart menu, plugin panel, tides) and at
   dialogs, snack bars, pop-up menus and tooltips, which grow too. Fix what
   no longer fits.
4. Both UI sizes, a narrow phone, a phone held sideways, and system text at
   200 %. In the mock-up at 200 % the menu kept every word and scrolled.
5. If the brighter red is picked: `nightRed` in `theme.dart`, and the first
   Night colour in `crates/dhruva-s52/src/plugin_palette.rs`, which copies it.

## Mock-ups

The chart pictures were drawn with the engine's own painter on NOAA's Newport
charts, with depths set to 2, 6 and 11 m so that all four shades show. The
menu pictures are the real menu widget with only the row size changed, and
the red recoloured afterwards. None of this is app code.

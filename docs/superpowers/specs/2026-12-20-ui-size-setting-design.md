# UI size setting and collapsible chart controls

## Why

Dhruva is touch-first. On phones and tablets that works well. On laptops,
especially small ones, the large controls take space away from the chart.
Dhruva is a public project, so we cannot assume how anyone uses a laptop.
Some plan passages at a desk with a mouse. Others use it as the plotter at
the nav station while under way, maybe on a touch screen. So the size must
be a setting each user can change, with a sensible default for each platform.

## Goals

- A **Size** setting with three choices: **Auto**, **Comfortable** and **Compact**.
  - Auto picks Compact on Linux desktop and Comfortable on Android.
  - The choice is kept across launches.
- Compact gives the chart more room:
  - smaller buttons, icons, list rows, dialog buttons, page headers and top strips;
  - the three big map buttons (Menu, Colour, Centre) become a slim toolbar;
  - the instrument strip can be folded away and opened again, and stays the
    way the user left it.
- Comfortable looks exactly as the app does today.

## Non-goals

- No change to the layout based on window size (approach C below).
- No automatic switch when a mouse or a touch is detected.
- No change to colour modes, chart drawing or the watch app.
- Windows, macOS and iOS stay out of scope, as in the main design.

## Anti-goals (failure even if it works)

- A warning that cannot be seen. The anchor-watch strip, the GPS-off
  banner, the restore-error and monitor-lost strips, the alarm screen and
  the SIMULATOR banner never fold, in any size. In Compact they may be
  shorter, but their text keeps the same weight.
- Instrument numbers that are too small to read. The numbers keep their
  rule of never going below 40 px in every size (44 px in Comfortable,
  40 px in Compact). Compact saves space by trimming padding and labels,
  and by letting the user fold the strip. It never shrinks the numbers
  below the floor.
- A Compact control too small to hit with a finger on a touchscreen laptop.
  The smallest target is 40 px, still usable by touch.

## Approaches

| Approach | Trade-off | Decision |
|----------|-----------|----------|
| **A. Size setting with a platform default, plus collapsible chart controls** | One setting the user controls. Auto gives a good start. Touchscreen laptops and gloved hands can override it. | **Chosen** (2026-12-20) |
| B. Automatic only, by input device (mouse means compact, touch means large) | Nothing to set, but it guesses wrong on touchscreen laptops and has no override. | Rejected |
| C. By window size only | A small laptop window and a tablet have about the same logical size, so window size cannot tell them apart. | Rejected |

## How

- **Sizes come from one place.** All sizes are hard-coded today: icons 32,
  map buttons 64, list rows 64, the back button and dialog buttons 56, the
  anchor strip 56, the GPS banner 48, and so on (about 47 places). Each of
  these will read from a theme extension (for example `DhruvaSizes`) with a
  Comfortable set and a Compact set. `DhruvaTheme.of` takes the size as
  well as the colour mode.
- **Storing the choice** works like the colour mode: a small file, `ui_size`,
  in the app's data folder, with a store like `FileColourModeStore`.
  `DhruvaApp` owns the choice and passes it to the theme.
- **The Settings screen** gets a "Size" section next to "Colour mode", with
  the same kind of three-way choice. Auto shows what it resolves to, for
  example "Auto (Compact)".
- **Map buttons in Compact:** one vertical toolbar of 40 px buttons, with
  the same keys and tooltips, so the existing tests and accessibility
  labels still work.
- **Folding the instrument strip:** in Compact, a small handle on the strip
  folds it to a thin bar and opens it again. The folded state is kept
  across launches. While a route is being followed, the folded bar shows a
  "Following route" hint, so the user knows the numbers are hidden.

## Left to the builder

- The exact Compact sizes, within the floors above (40 px targets, 40 px
  numerals). Suggested: icons 24, map buttons 40, list rows 48, back and
  dialog buttons 40, top strips 36 px minimum, page title `titleLarge`
  in place of `headlineMedium`.
- How the folded bar and handle look, within the colour-mode rules (Night
  stays red on black, with no white).
- Widget tests: sizes for each choice, a test that the warning strips
  never fold, a test that the numerals stay at 40 px or more, and saving
  and loading the choice.

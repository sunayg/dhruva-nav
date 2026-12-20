# Dhruva: rules for every change

## Two UI sizes: build and test both
Every screen, tool and control must work in both Compact and Comfortable.

- No hard-coded sizes. Read them from the theme:
  `DhruvaSizes.of(context)` (`app/lib/theme.dart`). Add a field there,
  with a Comfortable and a Compact value, if you need a new one.
- Comfortable is the touch-first size; Compact is for laptops.
  Auto picks Compact on Linux and Comfortable on Android.
- Test each change in both sizes (`DhruvaTheme.of(mode, density: …)`).
  Size tests also run as Linux (`debugDefaultTargetPlatformOverride`),
  because desktop density differs from Android.

## Floors that hold in every size
- Tap targets at least 40 × 40 px.
- Instrument numbers never under 40 px.
- Safety strips (anchor watch, GPS off, restore error, monitor lost,
  sound may be on), the alarm screen and the SIMULATOR banner never fold
  or hide.
- The alarm's Stop button stays full size (56 px).
- Night mode: red on black, no white anywhere.

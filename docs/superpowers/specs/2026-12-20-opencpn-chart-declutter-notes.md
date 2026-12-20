# How OpenCPN keeps vector charts uncluttered

Notes from reading OpenCPN's source (master, December 2026). They were
written after the first Linux run of Dhruva's vector charts looked far too
busy.

File keys:
- `S` = `libs/s52plib/src/s52plib.cpp`
- `cnsy` = `s52cnsy.cpp`
- `navutil` = `gui/src/navutil.cpp`
- `platform` = `gui/src/ocpn_platform.cpp`
- `vars` = `model/src/config_vars.cpp`
- `app` = `gui/src/ocpn_app.cpp`

## Which text is shown

- **Text group.** The last TX/TE argument is the S-52 text group (S:1641).
- **"Important text only".** This drops groups of 20 and above (S:2460).
- **Master switch.** `m_bShowS57Text` turns all chart text on or off (S:2375).
- **Light descriptions.** LIGHTS text is shown only if
  `m_bShowLdisText` is set (S:2379).
- **Names.** Other aids-to-navigation text, such as buoy and beacon
  names, is shown only if `m_bShowAtonText` is set (S:2381).
- **One light text per position.** Only the first light at a position gets
  text (S:2386-2394). The record of positions is reset every frame (S:11379).
- **Fresh-install defaults** (`platform`:1179-1200, applied when the
  config is new, `app`:1039):

  | Setting | Default |
  |---|---|
  | Chart text | on |
  | Important only | off |
  | AtoN names | **off** |
  | Light descriptions | **off** |
  | Soundings | on |
  | SCAMIN | on |
  | De-clutter text | on |
  | Display category | Other (all) |

## Labels never overlap

- **Scope.** OpenCPN keeps one list of the text rectangles already drawn
  for the whole screen. The list is cleared at the start of each render
  (s57chart.cpp:1608, 2255).
- **Overlaps are dropped.** A label that intersects one already drawn is
  dropped, not moved (`CheckTextRectList`, S:2359-2371; used at S:2018,
  2222, 2332). The first label drawn wins.
- **Symbols are never de-cluttered** by this list.

## Text size

The size comes from the CHARS field. For example, `'15110'` gives a body
size of 10 (S:1630-1632). OpenCPN then works out the point size as:

    pt = base + min(20, body) / 20 * 4
    pt = max(10, pt)

Here `base` is the user's chart-text font, which defaults to the system
font (S:2531-2551). A source comment says NOAA's requested sizes "look
very disproportioned". The user text scale is `2^(n/5)`, and its default
is n = 0 (S:11383).

Text offsets: OpenCPN moves a label by `xoffs` average character widths
and `yoffs` rendered text heights (S:2279-2282). Dhruva scales both by the
text size (the em), so its x offsets are about 1.7 to 2 times OpenCPN's.

## Symbol and line size

- **Symbols.** Raster symbols are drawn at their file pixels times a user
  factor, and that factor defaults to 1 (S:3160-3205, `vars`:154).
  - The one exception is small screens. Below 200 mm wide, a buoy is
    forced to about 4 mm tall (S:3175).
- **Lines.** A line of width `w` draws `w` px, with a minimum of 1 px.
  - Above 7 px/mm it becomes `w/6` mm (S:4371-4385, 5135-5151).
- **Light sectors.** Arcs are 20 mm and sector legs 25 mm (cnsy:1216-1217,
  1519-1520).

## SCAMIN

- **On by default.**
- **Exempt objects.** Display Base and priority-group-1 objects are never
  hidden (S:10861-10866).
- **Zoom detail factor.** The default factor of 3 gives a modifier of 3.5.
  Objects shrink to half size between Scamin and Scamin × 3.5, then hide
  (S:10869-10889).

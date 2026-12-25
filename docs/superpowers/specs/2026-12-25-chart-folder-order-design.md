# Chart folder order: show, hide and reorder from the Charts sheet — design

Date: 2026-12-25. Status: approved by the user (2026-12-25), with one
change: CM93 moves like the other folders. Issue #106.

This changes one approved rule. "What shows on the chart"
(`2026-12-21-what-shows-on-the-chart-design.md`, "Layer order" and decision
11) fixed the order: official charts over tile packs. That order becomes
the **default**, and the user can change it.

## UI (as the two mocks the user liked)

Today's Charts sheet; groups and Tides don't change. In "Charts here",
headed "Charts here · top draws over bottom", each folder row gets:
- an **eye** on the left, in place of today's switch. It calls the same
  saved `set_folder_on`, and today's "only chart here" lock still applies
  (the eye is greyed);
- a **drag handle** on the right. Dragging a row changes the order, which
  is saved.

Tapping a row still opens its charts. The base map is not listed. Eye and
handle are `DhruvaSizes.sheetRow` square (56 / 44 px), the height of a
row. Night uses the theme's red on black. A hidden row also
says "hidden".

## The order rule

From the top down:
1. Overlays (tides, later AIS), as today.
2. **Chart folders in the user's saved order, top row on top, across
   kinds.** Vector, scanned, imagery and CM93 folders can interleave. A
   pack file belongs to its folder, and a CM93 set to its folder too, with a
   row and a drag handle like any other. Inside one folder the most
   detailed chart stays on top, as today, but an overlay pack draws above
   every other raster chart of its folder and band.
3. The base map, always under every folder (the user's change: only the
   base map stays at the bottom).

Only the drawing order changes. Which charts draw at a zoom (the reference
chart and its coarser neighbours, packs kept or dropped by zoom in
`Quilt::select`) stays as today.

**Default order** for folders the user has never placed gives today's
picture. From the top:
- folders with `type=overlay` packs;
- folders with an ENC;
- folders with a KAP;
- other pack folders;
- CM93-only folders (today CM93 draws under every other chart).

Within each group the most detailed folder (by its best scale) comes first,
then the path.

**After the first drag the order is literal.** Top draws over bottom, and
no other rule softens it. A finer KAP in a folder below an ENC folder is
covered by that ENC folder. To see the KAP, the user drags its folder up.

## What is saved, and where

A new setting, `chart_folder_order`, sits next to `charts_off` and
`chart_folder_names` in the settings store. It holds a JSON list of
normalised folder paths, top first, written in full after each drag.
Hiding stays in `charts_off`.

The engine builds the order it uses from that list:
- paths in the list that are chart folders now, in list order;
- every other chart folder in its default place among them.

## Engine change

- **`Quilt`** gets a folder rank (folder path → position) when the order
  is saved. While no order is saved there are no ranks, and every rule is
  as it was before this change.
- **`Quilt::select`** still picks the same charts. It then sorts them by
  (folder rank, then most detailed on top within the folder) instead of by
  scale alone. CM93 sets are ranked like any chart. Only base maps stay
  first, so they draw under everything. In a band, an overlay pack has a
  tier of its own on top of its rank.
- **Bands.** Today the app draws one raster `TileLayer` (base map, KAPs,
  packs), then `VectorChartLayer`, then the overlay-pack layer. To
  interleave, the ordered folders are split into bands: runs of one
  family, raster (KAP, MBTiles) or vector (ENC and CM93). ENCs and CM93
  sets are drawn from draw lists, so both are the vector family. Each
  band's tile call draws only its band's charts. The base map goes in
  the lowest raster band, or in a band of its own when the lowest band is
  vector. A folder's overlay-pack part never shares a band with another
  folder's raster part, unless that part is overlay packs only.
- **Raster over vector.** A raster chart cuts a vector cell only if its
  folder ranks at or above that cell's folder (and it is finer, as today).
  A KAP in a folder below an ENC folder never cuts that ENC.
- **Never dragged.** While no order is saved, the drawing is exactly
  today's three layers and no rank rules apply: the overlay packs, then
  every ENC and CM93 set, then every other chart with the base map. A
  layer with no chart is left out. The Charts sheet still lists the
  folders in the default order.
- **Known limit.** The headless `render_tile_with_vectors` path ignores
  the order.

## Through `api.rs`

- `chart_folder_order() -> Vec<String>`: the order in use, top first.
- `set_chart_folder_order(folders: Vec<String>)`: saves it, rebuilds the
  quilt ranks and sends `ChartsChanged`, as `set_folder_on` does. Unknown
  paths give `InvalidInput`, and nothing changes.
- `chart_bands() -> Vec<ChartBandDto>`: each band's family, top first. The
  app builds one `TileLayer` per raster band and one `VectorChartLayer` per
  vector band, and passes the band index to `render_tile` / `vector_tile`.
  Tile keys gain the order's generation, so no old tile stays on screen.
  Caches stay bounded per layer.
- `charts_here` lists the folders in the order in use, so the sheet shows
  what the map draws. The Dart `EngineApi` and `FakeEngineApi` get the same
  calls (generated bridge code is not edited by hand).

## Safety

Order and hiding change only what is drawn. Alarms, route following, the
anchor watch, MOB and the boat never read them. There is no network, and
it works with AI off. The base map always draws, and today's "Your charts
here are switched off" message stays, so the map is never blank and
silent.

## Tests (each written first)

Rust:
- the default order gives today's stacking for KAP, ENC, overlay pack,
  pack, CM93 and base map, and an overlay pack is over a KAP when nothing
  was dragged;
- a saved order draws by folder first, then most detailed on top within a
  folder, across kinds;
- bands: raster / vector / raster from a saved order; today's three
  bands before any drag, with one vector band even for a folder that has
  both ENCs and KAPs; the base map always lowest; a CM93 folder dragged
  above a KAP folder draws over it; an overlay pack is over a KAP of its
  own folder after a drag;
- a raster clip cuts only vector cells of its own folder or below;
- **a missing folder:** the saved order names a folder that no longer
  exists. It is skipped, the others keep their order, the setting is not
  rewritten, and the folder takes its old place when it comes back;
- **a new folder:** it takes its default place, and the saved folders keep
  theirs;
- **an empty or unreadable order:** the default order, never a panic. An
  unreadable value is reported with the other settings errors;
- `set_chart_folder_order` with an unknown path is `InvalidInput`, and the
  saved order is unchanged;
- hiding or reordering every folder changes no route-following or
  anchor-watch output.

Flutter, in Comfortable and Compact, Day and Night (Linux and Android
density):
- each row has an eye and a handle at the row height (never under the tap
  floor), and a hidden row says "hidden";
- a drag calls `set_chart_folder_order` with the new order, and the list
  redraws in it;
- the locked eye is disabled, with "only chart here";
- the map builds one layer per band, in band order (`FakeEngineApi`);
- when the bands cannot be read, the map builds today's whole-stack
  layers: one raster layer and one vector layer, with no band;
- Night has no white in the sheet.

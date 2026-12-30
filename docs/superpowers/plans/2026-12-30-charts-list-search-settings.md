# Charts list, place search and small settings fixes

Items 7, 8, 20 and 25 to 28 of the full app review of 2026-12-30, picked by
Sunay for 1.0. No change to the plugin API.

## 7. A failed download says what to do

Now: "File error: CONNECT proxy failed: proxy server responded 403/403".

- `NetError::Unreachable(String)` replaces `Io` for a request that never
  reached the server for a reason `map_err` does not know. `Io` is only for
  files again (and for an answer we cannot use, `InvalidData`).
- `EngineError::Unreachable(String)` and `BridgeErrorKind::Unreachable`: from
  `NetError::Unreachable` and `Secure`. The text is the technical reason.
  An answer we cannot use stays `Server`, without "File error:".
- A failed job has a short text and, apart from it, the technical reason:
  `failed_detail` beside `failed_why` (saved in `job.json`, optional there, so
  old records load; cleared when the job leaves Failed).

| What failed | Short text |
|---|---|
| Server not reached | Can't reach OpenSeaMap. Check the internet and try again. |
| Server answered with an error, or not as asked | OpenSeaMap answered with an error. Try again later. |
| Saving the download | Could not save the download. Try again. |
| Damaged or cut short | Download damaged. Try again. |
| Unpacking | Could not unpack the charts. Try again. |
| An archive we refuse | This download can't be used. Try again later. |
| Moving into place, or reading the free space | Could not save the charts. Try again. |
| A bug (panic) | Something went wrong. Try again. |

  The publisher's name comes from the source ("OpenSeaMap", "NOAA").
  No internet, no answer, no room and mobile data stay pauses as they are.
  "Cancelled, but the old charts ..." and "Stopped while replacing ..." stay.
- The Download page shows the short text, and the technical reason under
  Details as "Reason". The size check and Refresh on Get charts use the same
  words ("Can't reach the chart list. ..."). So does Check for updates.

## 8. Search finds places

The box says "Search a place" and searched only pack names.

- `crates/dhruva-engine/data/places.tsv.z`: made by `tools/places/places.py`
  from GeoNames (CC BY 4.0) and our own list of seas, straits, bays and lakes
  (`tools/places/waters.csv`). Offline, about 1 MB. Towns of 1,000 people or
  more near a coast or a listed lake, towns of 15,000 or more elsewhere,
  countries, and their regions.
- `places::search(query, limit)` in the engine: case and accents do not
  matter; other names count ("Bombay"); "newport, wales" narrows by what is
  after the comma. Countries, waters and the 1,000 largest towns are
  "notable". Order: whole name; then start of the name and start of a later
  word of notable places; then the same of the rest. A real name before an
  other name, but an exact other name comes right after whole real names.
  Among equals: countries, large towns, waters, regions, towns. No network.
- Bridge: `search_places(query) -> Vec<PlaceDto>` (at most 6), `PlaceDto {
  name, within, area: PackBoxDto }`. A town's box is a point.
- Get charts, with a search typed: packs with that name first, as now. Then
  the best place as a heading ("Mumbai, India") with the packs that cover it,
  smallest first, without those already listed and without whole-world packs.
  Then "Other places": the other matches, one row each. A tap makes that one
  the place shown and, beside the chart, moves the chart to it.
- Nothing covers the place: "No charts to download for Mumbai."
- Neither a pack nor a place: "Nothing found. Try a town, a sea or a country."
- GeoNames is credited on the licences page.

## 20. One switch per plugin

In "On the chart", each plugin keeps its one switch. Its layers, with their
switches and opacity, go under one row "More", closed at first, at the end of
Layers. A plugin that is switched off has no layers there. A stopped plugin
says "(stopped)" at its own switch, so it is seen with More closed.

## 25. Choices never break a word

`Segments` gives each choice the width its word needs, and puts the choices
one under another when they do not fit in a row. Bearings and Variation use
`Segments` too, in place of buttons that shrink their text.

## 26. No "No charts yet" card on Get charts

The card is away while Get charts, or a page over it, is open.

## 27. One title on the phone's Charts sheet

"Charts" stays (it is what the button says). "On the chart" under it goes.

## 28. The box by the pointer

"From boat 2.38 nm · 080°T". The variation shows only when bearings are
Magnetic or Both.

## Tests

Failing test first for each item, in Compact and Comfortable. Item 7 has a
test for each row of the table, and one that an old `job.json` loads.

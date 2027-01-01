# Marks and forecast in Routing: plan

Design: `../specs/2027-01-01-marks-and-forecast-in-routing-design.md`.
Approved by Sunay 2027-01-01. Failing test first in each task. Sonnet
writes the code; Opus reviews each task.

## Part M: marks (dhruva-nav, no API change)

- **M1 Engine and bridge.** `list_marks_page` takes an optional `near`
  point: nearest first, ties by name; without it the order stays as it is.
  Tests: order across 180°, paging is stable, search with `near`, bad point.
- **M2 The list.** New `app/lib/plugins/mark_pick.dart`: search, pages,
  distance and bearing. Tests: both sizes, Linux and Android, Night, large
  text, empty, unreadable, a slow old reply is dropped.
- **M3 In the pick.** Marks button on `PlacePickBar` and the low panel;
  Back; the panel's height; the keyboard. Tests: a mark answers as a tap does;
  an alarm, MOB and a stopped plugin end the pick with the list open; no marks,
  no button.

## Part F: forecast

- **F1 API and protocol.** WIT, protocol messages and bounds, SDK default
  (an export that does nothing), host linker, test kit, guide text. Protocol
  number up by one; both plugins are rebuilt once. Tests: a plugin without the
  export loads; one that wants `forecast-asked` without it is refused.
- **F2 Engine broker.** `crates/dhruva-engine/src/plugins/forecasts.rs`.
  Tests: no supplier, two suppliers, late and oversized answers, `get` without
  a press, busy supplier, supplier crash and switch-off mid-job, cancel, the
  asker gone, a new ask in place of the old.
- **F3 Weather** (dhruva-weather): answers, and the job from an offer.
  Tests: model choice, length, size, a trip too big or too far, no network.
- **F4 Routing** (dhruva-routing, from PR 21's branch or main after it
  merges): what is missing, the ask, the block, the offers page, the Wind
  page's button. Tests: every row of §3.1, `failed` and `stopped`, motor boat,
  wind by hand, old answers ignored after a place changes.

Order: M1 to M3 and F1 to F2 are one app PR (built side by side in two
worktrees). F3 and F4 pin it, and merge after it.

## Checks before merging

Full suites in CI once per PR. On Android and on the laptop, by the emulator
thread: pick each of From, Stop and To from Marks; download with Weather on,
off and missing, with no internet, and with the panel closed half way; before
and after pictures of both.

<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Plugin panel gaps to close before 1.0: design

Date: 2026-12-28. Status: **approved by the user, 2026-12-28, display hints
included. Nothing is built yet.** Plan: `../plans/2026-12-28-plugin-panel-gaps.md`.
Prototype: `2026-12-28-plugin-panel-gaps-mocks.html`.
Extends `2026-12-21-plugin-system-design.md` (called "base" here).

## 1. The decision

The plugin API freezes at 1.0. Four things go in before that:

| # | Add | Changes the API? |
|---|---|---|
| 1 | **Pick a place** on the chart, or a mark, by tapping it | Yes, small |
| 2 | **Greyed-out controls** that say why | Yes, small |
| 3 | **Job chip** on the chart when a panel is closed | No |
| 4 | **"Forecasts changed"** (#197), for the app and for plugins | Plugins: yes, one event. App: no |

And one more: **display hints** (§6), a small open slot on
every panel item. It lets most of the other gaps be added later without a
second panel interface.

The other gaps can wait. Leaving them out breaks nothing later (§7).

Why now: after the freeze a published record, enum or variant can never
change (base §7.1). Items 1, 2, the plugin half of 4, and the hints all
change one.

**Goals:** routing's and weather's approved panels work as approved, and
later plugins are not stuck with their gaps.
**Not goals:** new looks for existing screens, plugin toasts, plugins
opening each other's panels.
**Would be a failure:** a chip that hides a safety strip, or a plugin that
learns where the boat is without the `position` permission.

## 2. Pick a place

**Today.** A panel can have a `position` field, but its only button is "Use
chart centre". It gives a bare latitude and longitude, so a picked mark
loses its name.

**What the person does.** Press **Pick**. The panel gets out of the way and
a bar at the bottom says "Tap a place or a mark", with Cancel. One tap on
the chart sets it and the panel comes back, showing "Harbour Bay" or the
position. A wrong tap is fixed by pressing Pick again.

**Rules**
- A tap within the app's normal pick radius of a mark takes the nearest
  mark, with its name and exact position. Any other tap takes that point.
- Dragging and zooming the chart work as usual while picking.
- **Pick** replaces "Use chart centre".
- One chart mode at a time: Pick is refused while a route or an area is
  being edited. Back means Cancel.
- MOB and every safety strip stay in place. An alarm or MOB screen cancels
  the pick.
- If the plugin stops or its panel changes so the field is gone, the pick
  ends and nothing is sent.
- Job chips are hidden while picking, so they don't cover the target.
- The plugin gets only what the person picked. It needs no permission, as
  with a file the person chooses. There is no "use the boat" button here:
  that would give a plugin the boat's position without `position`.

**API** (`types.wit`)

```wit
record picked-place {
    at: lat-lon,
    /// The mark's name, when the person tapped a mark.
    name: option<string>,
}

record ui-position {
    label: string,
    at: option<lat-lon>,
    /// Shown instead of the coordinates (at most 200 characters).
    name: option<string>,
}

variant ui-action {
    // the others are unchanged
    set-position(picked-place),   // was: set-position(lat-lon)
}
```

The name is a copy. Moving or renaming the mark later does not change what
the plugin holds.

## 3. Greyed-out controls

**Today.** A panel cannot grey anything out. Routing's Compute looks ready
when no destination is set, and only complains after a press.

**What the person sees.** The control is grey and does nothing. A short
reason sits under it: "Set To first".

**API:** one new field on every panel item.

```wit
record ui-flat-node {
    id: string,
    kind: ui-kind,
    child-count: u32,
    /// Set: this item and everything inside it is off. The text says why,
    /// in a few words (at most 80 characters). Empty shows no reason.
    off: option<string>,
    /// See section 6.
    hints: list<tuple<string, string>>,
}
```

**Rules**
- It works on every control: buttons, switches, choices, numbers, text,
  dates, positions, areas and files. A locked switch is an off switch, so
  that gap closes too.
- On a section, column or row it covers everything inside, and the reason
  is shown once.
- Items that only show something ignore it. So does **Cancel** on a running
  job: a plugin can never take Cancel away.
- The **engine** refuses an action on an off item, not only the app. A press
  that crosses with an update is dropped quietly, and is no fault of the
  plugin.
- Grey is not the only sign: the border is dashed too, so it reads at Night.
  Screen readers hear "off" and the reason.

## 4. Job chip

**Today.** Close the panel while a long run goes on, and nothing shows it is
still running.

**What the person sees.** A small chip at the top left of the chart: the
plugin's name, the progress text, a thin bar, and Cancel. Tap it to open the
panel.

| The job | The chip |
|---|---|
| Waiting to start | "Waiting…", Cancel |
| Running | The plugin's own progress text, Cancel |
| Being cancelled | "Stopping…", then gone |
| Finished | The job's result text ("Route ready · 13:28") or "Done", ✕ |
| Failed | Its error text, in the caution colour, ✕ |
| Plugin crashed | "Stopped", in the caution colour, ✕ |

**Rules**
- A chip shows only while that plugin's panel is closed.
- A finished chip stays until tapped or dismissed. If the job ends with the
  panel open, there is no chip: the panel shows the result.
- Finished chips are not kept over a restart, and go when the plugin is
  turned off or starts a new job.
- At most two chips, running ones first. More wait for room.
- Chips sit **below** the safety strips, SIMULATOR and the plugin strips,
  inside the chart, clear of MOB and Menu. If the chart is too small for
  both, the chips go, never the safety items. Alarm and MOB screens cover
  them.
- Tap areas are at least 48 px in Comfortable and 40 px in Compact.
- Text comes from the plugin: plain text, one line, cut to fit.

**How it fits `jobs.start`** (branch `claude/routing-part-b`, base §6.3).
Nothing in that design changes.
- `jobs.start` runs only inside `on-ui`, so the engine already knows which
  panel was pressed. The chip opens that panel. A job started from a chart
  long-press opens the plugin's first panel.
- One job per plugin, running or waiting, means one chip per plugin.
- It returns the job id at once; the chip starts there, as "Waiting…".
- The finished text is the text `run-job` already returns, and the failed
  text is its error. No new call.

**Engine and app.** The engine keeps the state, so all logic stays in Rust:
- `Engine::plugin_jobs()` lists plugin, job, panel, state, fraction and
  text. `plugin_dismiss_job(plugin, job)` removes a finished one. Cancel is
  today's `plugin_cancel_job`.
- `PluginEvent::JobsChanged`, at most 4 a second.
- The engine keeps at most one finished job per plugin.

**Not covered.** On Android a run can still stop when Dhruva leaves the
screen (routing design §7.4, G19). The chip then says it stopped.

## 5. "Forecasts changed" (#197)

There are two gaps here, and #197 names only the first.

**The app** is told nothing when a forecast arrives, goes, or is switched on
or off, so its list can be a minute late. Add `PluginEvent::FieldsChanged`,
sent when a field is published, replaced, removed or evicted, and when a
field layer's switch or look changes. The time bar and Layers sheet refresh
on it. The one-minute timer stays, because it also moves "now". This is
engine to app only, so it is not tied to the freeze.

**Plugins** hear only about fields they have already read: replaced or
dropped. Nothing tells them a **new** one exists. The weather plan gives
each forecast run a new dataset id, so a newer run is a new field, not a
replaced one. Without a fix, routing's panel stays on "No forecast" after
the person downloads one, and its planned "The forecast has been updated"
would not appear for a newer run. This part **is** tied to the freeze:

```wit
variant time-event {
    // the others are unchanged
    /// The list of fields changed. Read `list-fields` again.
    fields-changed,
}
```

- Sent to running plugins that have `fields-read` and asked for the
  `fields-changed` event kind. That kind already exists.
- It says only that something changed. Many changes become one event, at
  most one a second, and a plugin is not told of its own changes.
- `field-replaced` and `field-dropped` stay as they are.
- A plugin may update its panel on it. It cannot start a job from it
  (`jobs.start` refuses), so a new forecast never starts a run by itself.

## 6. Display hints

`hints` in §3 is a short list of name and value pairs, such as
`("folded", "yes")`. **1.0 defines none.** The app ignores a name it does
not know, so a new hint never breaks an old plugin or an old Dhruva.

- A hint changes looks only. It never carries data, a permission, an action
  or anything about safety.
- The panel must make sense with every hint ignored.
- At most 8 per item, names up to 32 bytes, values up to 64 bytes.

The cost is that hints are loose text: a misspelt one does nothing. The test
kit warns about names it does not know.

Without hints, each later addition needs a second panel interface beside
the first, kept for good. That works, but it is much more code.

## 7. The gaps that can wait

None of these breaks a plugin if added after 1.0.

| Gap | Until then | How it is added later |
|---|---|---|
| Grouped choices | Two choices, or sections | Hint |
| "Done" status | A plain status line | Hint |
| Folded sections | A plain section, last | Hint |
| Caution colour in a table cell | The word in the cell and a warning line above | Hint |
| Plain secondary button | The normal button | Hint |
| Tappable rows with arrows | A row with a button | New panel interface |
| Toasts | A status line | Not planned: easy to miss at sea |
| Open the plugin's settings | Menu, Plugins | App only: a settings button in the panel's header |
| Open another plugin's panel | The person opens it from the menu | One new call |

The settings button is a small app change and could ride along with this
work. The locked switch, the thirteenth gap, is closed by §3.

## 8. Approaches considered

| Part | Chosen | Not chosen, and why |
|---|---|---|
| Pick | One tap sets it | Move the chart under a cross and press Done: exact, but two steps every time, and a wrong tap is cheap to redo |
| Greyed out | A field on each item | A separate `set-off` call: leaves the API's records alone, but the panel and its state can disagree |
| Chip | Built by the app from the job | A chip the plugin draws: more API, and a crashed plugin would leave a stale one |
| Forecast event | "The list changed" | One event per new field: a download makes dozens, and a plugin's queue holds 64 |

## 9. Order of work, once approved

1. After PR 204 and `jobs.start` are in, one dhruva-nav PR with every API
   change together: §2, §3, the plugin half of §5, and §6. One new protocol
   version, with the SDK, test kit, samples and guide. **All plugins must be
   rebuilt once.**
2. The app parts: Pick, greyed-out controls, the chip, and #197.
3. The weather and routing plugins use them.

It is cheapest before the weather and routing panels are finished, because
after that both have to be changed.

## 10. Tests

Written first, each seen to fail.
- **Pick:** mark near and far, two marks close together, across 180°,
  Cancel, plugin stops while picking, alarm while picking, MOB reachable.
- **Off:** every control kind, a whole section, an action on an off item
  refused by the engine, Cancel on a job still working.
- **Chip:** each state in §4, panel open and closed, two plugins, crash and
  host restart, MOB and every safety strip still visible in a small window.
- **#197:** the app event on publish, replace, remove, evict and switch;
  the plugin event for a new dataset; none for a plugin's own changes;
  none without `fields-read`; a burst becomes one.
- **Hints:** unknown names ignored, over the limits refused.
- **Safety:** a plugin flooding panel and job updates never delays an
  anchor or MOB event.
- App tests run in Compact and Comfortable, in Day, Dusk and Night.

## 11. Left to the builder

Exact chip width, how updates are batched inside the engine, SDK helper
names, and the wording of the test kit's warnings.

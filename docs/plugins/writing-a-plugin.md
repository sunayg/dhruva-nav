<!-- SPDX-License-Identifier: Apache-2.0 OR MIT -->
# Writing a Dhruva plugin

A Dhruva plugin is a WebAssembly **component** plus a `plugin.toml`
manifest, packed in one `.dhruvaplugin` file. The user installs it from a
file. It runs in a separate plugin-host process, not in the engine.

This guide uses the sample plugin `plugins/range-rings` (rings of 1, 2, 3 ...
nm around a saved mark). Read its source next to this text.

## The rules

1. **Nothing is tightly coupled.** The app names no plugin and works with
   none. So must your plugin with every other:
   - read data by its quantity, never by who published it;
   - say what is missing when nothing publishes it, and keep the rest working;
   - match on the case of an error, never on its text;
   - do not rely on the order of a list (`list-fields` promises none);
   - keep working when a permission is switched off or a field goes.
2. **Safety stays in the app.** No alarm, man overboard or anchor watch
   depends on a plugin, and no plugin can cover them.
3. **Ask first.** A plugin gets only the access the person allows.
4. **The person decides.** You can suggest a route, mark or track; none is
   saved without a yes.
5. **The app owns the look.** You give words and actions; the app does size,
   colour, night and place.
6. **Two uses or it stays out.** A new part of the API must suit at least two
   different kinds of plugin.
7. **A 1.x update never breaks a plugin.** New things are only added. This is
   not in force until 1.0.
8. **Say what's wrong and leave cleanly.** A stopped plugin says why in plain
   words. Removing it takes its buttons and layers with it.

## What a plugin can and cannot do

A plugin can:

- draw **vector layers** on the chart;
- show **panels** and a **settings page** (built from a schema);
- raise **notices** (a banner with the plugin's name; never an alarm);
- read position, saved routes, marks and tracks (with permission);
- use the network, only to hosts it names (with permission);
- keep its own files in a data folder of its own (no permission);
- read a file the user picks (with permission);
- **propose** routes, marks and tracks as drafts (with permission). A person
  must say yes. A plugin never changes the active route, an alarm or a
  setting by itself.

A plugin cannot start programs, open its own sockets, read the user's files,
touch alarms or route following, or draw over a safety strip. Dhruva's safety
features work with every plugin off.

## The API and its version

The API is the WIT package `dhruva:plugin` in
`crates/dhruva-plugin-api/wit`. It is **0.x until the end of stage 5**
(today `0.2.0`). Until then it can still change: a plugin built for one 0.x
does not load on another, and needs a rebuild. After 1.0.0 a published type never
changes; new things arrive as new functions and interfaces, and older major
versions stay supported side by side.

Your manifest names the API version you built for (`api = "0.2.0"`). Dhruva
today supports API 0.2.x. It refuses a plugin built for a newer API, with
"Needs a newer Dhruva", and one built for an older one, with "This plugin was
made for an older Dhruva. Get a newer version of it." From 1.0, older minor
versions of the same major version are accepted. One already installed that
no longer fits is stopped, and says that it needs an update. Dhruva reads
`api` first, so a plugin of another API version gets these messages even if
its manifest holds things this Dhruva does not know.

A rule for later versions of Dhruva: a new top-level key in `plugin.toml`
must be safe to ignore. Anything an older Dhruva must not ignore, such as a
new permission or a limit, needs a higher `api`, which older versions refuse.

A built plugin that does not link with this Dhruva (it imports a version of
the `dhruva:plugin` interface that this Dhruva does not provide, or a
function that is not there) is **refused when it loads**, with "Rebuild this
plugin for this Dhruva". It is stopped, not counted as a crash, and it gets
no strike. Rebuild it against the WIT of the Dhruva you target.

## Build

You need Rust and the `wasm32-wasip2` target:

    rustup target add wasm32-wasip2

For looking at a built component you also want `wasm-tools` (the project's
CI uses version 1.264.0): `cargo install wasm-tools@1.264.0`.

A complete `Cargo.toml` for a plugin in your own repository. (The sample's
own `Cargo.toml` takes its version, edition and dependencies from
`plugins/Cargo.toml`, so it cannot be copied alone.) This one was built with
`cargo build --release --target wasm32-wasip2` against the sample's source:

```toml
[package]
name = "my-plugin"
version = "0.1.0"
edition = "2024"          # the SDK needs edition 2024, so Rust 1.85 or newer
license = "MIT"
publish = false

[lib]
crate-type = ["cdylib"]

[dependencies]
dhruva-plugin-sdk = { path = "../dhruva-nav/crates/dhruva-plugin-sdk" }
# Only if you use them, as the sample does for its settings:
serde = { version = "1", features = ["derive"] }
serde_json = "1"

[profile.release]
opt-level = "s"
lto = true
panic = "abort"
```

The SDK is not on crates.io. Point `path` at a checkout of Dhruva. The SDK
reads the WIT files from the checkout (`crates/dhruva-plugin-api/wit`), so
keep the whole checkout there. A git dependency was not tried.

A plugin is a type that implements `Guest`, and one macro call:

```rust
use dhruva_plugin_sdk::prelude::*;

struct MyPlugin;

impl Guest for MyPlugin {
    fn init(ctx: InitContext) -> Result<Offers, String> { Ok(empty_offers()) }
    fn on_event(e: Event) {}
    fn on_ui(panel: String, node: String, action: UiAction) {}
    fn run_command(name: String, args: Vec<Arg>) -> Result<Value, String> { Err(name) }
    fn run_job(job: u64, name: String, args: Vec<Arg>) -> Result<Value, String> { Err(name) }
}

dhruva_plugin_sdk::export_plugin!(MyPlugin);
```

Build:

    cargo build --release --target wasm32-wasip2

The component is `target/wasm32-wasip2/release/<crate_name>.wasm`
(dashes in the crate name become underscores). To build the samples in this
repository, run `scripts/build-plugins.sh`; it writes
`target/plugins/<name>.wasm`. To see which API a component uses:

    wasm-tools component wit target/plugins/range-rings.wasm

Only `.wasm` components are accepted, never compiled `.cwasm` files. The
plugin code can be at most 12 MiB.

Keep plain Rust logic (like the ring maths in `range-rings/src/geometry.rs`)
in its own module so you can unit-test it on the host:

    cargo test --manifest-path plugins/Cargo.toml -p range-rings --target x86_64-unknown-linux-gnu

## What the plugin exports

| Function | Called when | Use it for |
|---|---|---|
| `init(ctx)` | once after load | return `Offers`: layers, panels, commands, a settings schema, and the events you want |
| `on-event(e)` | an event you asked for | `Fix`, `ActiveRoute`, `Follow`, `ColourMode`, `SettingsChanged`, `Paused`, `Resumed`, `DraftResult` (`SettingsChanged` always arrives) |
| `on-ui(panel, node, action)` | the user presses, toggles or types in your panel | react |
| `run-command(name, args)` | the app or a panel runs a command you offered | short work |
| `run-job(job, name, args)` | a long job | check `jobs::is_cancelled` now and then |
| `on-time-event(e)` (optional export `time-guest`) | the chart time moved, a field you read was replaced or dropped, or the list of fields changed | `ChartTimeChanged(ms)`, `ChartTimeNow`, `FieldReplaced(id)`, `FieldDropped(id)`, `FieldsChanged` |
| `on-supply-event(e)` (optional export `supply-guest`) | another plugin asks you for fields, or news of the ones you asked for | `Asked`, `Offers`, `Progress`, `Done`, `Stopped`, `Failed` |

Calls to a plugin run one at a time. `init` and the other calls have
deadlines (see Limits).

**Starting a job from a panel.** A button in your panel is a press, and a
press reaches `on-ui`. To run a long piece of work on a press (a Compute or
Download button), call `jobs::start(name, args)` from `on-ui`. `name` is a
command you offered with `is_job: true`. It returns the job id at once, and
the job runs, as `run-job(id, name, args)`, after `on-ui` returns. Show the
id in a `Progress` node (`job: Some(id)`) to get a progress bar and a Cancel
button.

```rust
fn on_ui(_panel: String, node: String, _action: UiAction) {
    if node == "compute" {
        match jobs::start("compute", &[("legs".to_string(), Value::Int(4))]) {
            Ok(job) => show_progress(job),                       // your panel code
            Err(HostError::Busy) => show("A run is already going."),
            Err(e) => show(&format!("Could not start: {e:?}")),
        }
    }
}

fn run_job(job: u64, name: String, args: Vec<Arg>) -> Result<Value, String> {
    // ... jobs::progress(job, Some(0.5), "half way"); stop if jobs::is_cancelled(job)
    Ok(Value::Text("done".into()))
}
```

The rules, all kept by the engine:

- Only `on-ui` may start a job. From `init`, `on-event`, `run-command` or a
  job the answer is `not-allowed`.
- `name` must be an offered command with `is_job`, else `invalid-input`.
  Commands do not declare typed arguments yet, so the arguments are checked
  for what any argument must be (at most 64, distinct names, finite numbers,
  positions on the globe, text up to 16 KiB), and a command that
  `takes_position` needs exactly one position argument and any other none.
- One job per plugin, running or waiting. A second start is `busy`. (A job
  holds your one call at a time, so a press during a job waits until it
  ends, unless the job asks for it: see below. The Cancel of its progress
  bar reaches it at once.)
- It needs no permission. The job can use only what your permissions give.
- Progress, cancel (the flag, then 5 s) and a crash are as for any job.
- When the job ends with your panel closed, its chip on the chart shows the
  text `run-job` returned, or its error. Return one short line for the
  person ("Arrive Tue 06:16 UTC"), never data; keep data in your own state.

**A job that answers presses.** A download can take minutes, and the person
goes on using your panel. `jobs::wait(job, ms)` waits up to `ms` (at most
1,000) and returns the next thing: `press` (a panel or a chart button),
`fetched`, `cancelled` or `nothing`. Handle a press as `on-ui` would; until
your next `wait` it counts as one, so `open-panel` works, and `jobs.start`
is `busy`. Presses you never take reach `on-ui` when the job ends.

`net.start-fetch` starts a request and returns its number at once; `wait`
gives the answer. It is only for jobs, at most 4 wait to be read, and one
you have not read when the job ends is dropped. In the SDK, one call does
both:

```rust
let reply = jobs::fetch(job, &request, |press| handle(press.panel, press.node, press.action))?;
```

In the test kit, `press_during_job` queues presses for the next job and
`cancel_after_presses` cancels it once it has taken them.

**Chart time and fields.** Ask for the `ChartTime` or `FieldsChanged` kind in
`wants` and the engine tells you through `on-time-event`. The SDK exports a
handler that does nothing, so you only write one if you care: implement
`TimeGuest` and export with `dhruva_plugin_sdk::export_plugin_with_time!`
instead of `export_plugin!`. Chart-time changes arrive as the latest only (a
person dragging the time bar gives you one call, not fifty). `FieldReplaced`
and `FieldDropped` go to a plugin that read the field (with `read-grid` or
`sample`) and, for a field the engine had to drop for room, to its owner;
they are kept in order, within limits: the engine holds at most 1,024
waiting (the oldest go first) and your queue holds 64 (the newest are
dropped past that), and nothing is kept while you are not running. A plugin that wants these kinds without the
export does not load; the reason says so.

`FieldsChanged` says that another plugin published, replaced or removed a
field: call `list-fields` again. It is how you learn of a **new** forecast,
because `FieldReplaced` only names a field you have read before. It needs
the `fields-read` permission and `fields-changed` among your `wants`. Many changes make one
event, at most one a second, and your own changes send you none. Do not
answer it by publishing a field at once: two plugins that do so would wake
each other for ever.

### Fields from another plugin

One plugin can ask for fields over an area and a time, and another can
supply them: a weather forecast, for example. Neither learns who the other
is: the asker sees the supplier's name and offers, and the engine starts the
supplier's own job after a person's press. The fields themselves come through
the field store (`fields`), as always.

Implement `SupplyGuest` and export with
`dhruva_plugin_sdk::export_plugin_with_supply!` (or
`export_plugin_with_time_and_supply!`).

**Asking** needs `fields-read`:

```rust
let ask = supply::ask(&supply::Want {
    area,                     // west above east: across 180°
    from_ms, to_ms,
    quantities: vec![fields::FieldQuantity::WindMps],
})?;

// in on_supply_event
SupplyEvent::Offers(info) => { /* show them: title, about, ends_ms,
    size_bytes, supplier; say "mobile data" if info.metered */ }
SupplyEvent::Progress((fraction, text)) => { /* a bar, with Cancel */ }
SupplyEvent::Done => { /* read the fields */ }
SupplyEvent::Stopped => { /* cancelled */ }
SupplyEvent::Failed(why) => { /* show `why` */ }

// in on_ui, after the person pressed Download
supply::get(ask, &offer_id)?;
// and for a Cancel button
supply::cancel(ask)?;
```

Show the size before the button: the press is the person's yes. An empty
list with `info.unanswered` above 0: a supplier is busy, ask again later;
empty with 0: nobody can supply this. `offers` comes within 2 seconds of the
ask being sent.

When the network changes, `offers` comes again for the same ask, with the new
`metered`. Always show the newest.

Ask whenever what you want changes: you need no timer. Suppliers are sent at
most one ask of yours a second; one that comes sooner gets its number at once
and is sent when that second is over, unless a newer one replaced it.

**Supplying** needs `routes-read` in your manifest: the area and times of an
ask can show where a person is going. Without it your plugin loads and is
not asked. List `EventKind::SupplyAsked` in `wants` and answer each ask,
with an empty list if you have nothing:

```rust
SupplyEvent::Asked((ask, want)) => {
    supply::answer(ask, &[supply::Offer {
        title: "GFS 5 days".into(),
        about: "0.25°".into(),
        ends_ms, size_bytes,
        job: "fetch".into(),          // one of your commands with is_job
        args: vec![("days".into(), Value::Int(5))],
    }])?;
}
```

Answer from what you already know: no network call, you have 2 seconds. If
your job does not get the fields it must return an `Err` with one short
line for the person, never an `Ok`. `get` starts it like a press of your own:
the same chip and Cancel, your permissions and hosts, one job at a time. You
are not asked while you run a job.

The limits, all kept by the engine:

- A plugin has one live ask. A new one replaces it: you hear no more of the
  old one, though a job it started goes on.
- 1 to 8 quantities, `from_ms` before `to_ms`, south below north.
- At most 8 offers an answer and 64 KiB in all; a title of 60 characters, an
  `about` of 120, one line each. At most 32 offers reach the asker, the
  suppliers by name.
- `get` outside `on-ui` is `not-allowed`; a supplier with a job is `busy`; one
  that stopped is `unavailable`.
- A supplier that crashes or is switched off during your job is
  `Failed("Stopped")`.

In the test kit you play the other side: `kit.supply_asks()`,
`kit.supply_offers(metered, &offers)` (or `supply_offers_unanswered`),
`kit.supply_event(e)`,
`kit.supply_gets()` and `kit.supply_cancels()` for an asker, and
`kit.ask_supply(want)`, which gives what a supplier answered (give the kit
`Permission::RoutesRead`). The sample
is `plugins/supply-probe`.

**A place from the chart.** A `Position` control has a "Pick" button. The
person taps the chart or one of their marks, and you get
`UiAction::SetPosition(PickedPlace { at, name })`. `name` is the mark's name
when they tapped a mark. Send the control back with `at` and `name` set, and
the app shows the name in place of the coordinates. Both are a copy: moving
or renaming the mark later changes nothing in your panel.

**Greyed-out controls.** Give a node a reason and the person cannot use it:

```rust
Node::new("compute", UiKind::Button(..), vec![]).off("Set To first")
```

The app greys out the node and everything in it, shows the reason (at most 80
characters, in a few words), and the engine refuses a press that arrives
anyway, so `on-ui` is never called for it. An empty reason shows none. Two
things ignore it: what only shows (text, facts, tables, charts), and the
Cancel of a running job. `Node::off_if(Some(reason))` or `off_if(None::<&str>)`
sets it from a test. `update-node` replaces the whole node, `off` included.

**Display hints.** `Node::hint(name, value)` asks the app to show a node in
a certain way: at most 8 on a node, a name of at most 32 bytes and a value of
at most 64. The panel must make sense with every hint ignored, because an app
ignores the names it does not know. `kit.warnings()` lists the others you
sent. The app knows these:

| Hint | On | What the app does |
|------|----|-------------------|
| `on-chart` = `while-open` | the root node of a panel | Your drawing shows only while your panel is open (see below) |
| `fields` = `mine` | the root node of a panel | While your panel is open the chart draws only the fields you show, and no fields if you show none. Other plugins' lines and marks stay. Other plugins that show fields keep only their warning buttons on the chart |
| `time-from` and `time-to` = UTC milliseconds | the root node of a panel | While the panel is open the time bar runs between them (see below) |
| `time-at` = a timed layer's id | the root node of a panel | A tap near a point of that layer, or the way between two, moves the chart time to it (see below) |
| `area` = `view` | an `Area` | The chart's view chooses the box. Your fields are not drawn and the time bar steps aside while the panel is open |
| `pin` = `bottom` | any node | Keeps it under the scrolling list, for the panel's main button. The first one wins; with large text or a keyboard it goes back into the list |
| `look` = `quiet` | a normal `Button` | A lesser action: an outlined button at its own width, at the left |
| `look` = `done` | a `Button` that is off | Not a button: a tick and the label, for what has been done |
| `look` = `facts` | a `Rows` | The rows only tell: a touch or the mouse does nothing |
| `nav` = `back` | a `Button` | Marks the way back of a page other than a panel's first. The app does not draw it in the page: the header gets a back arrow, and the button's label is its title (a leading `‹ ` is left off, so the button still reads as a way back in an older app). The arrow, Escape and the system's Back press it |
| `nav` = `more` | a `Button` or `Toggle` | Behind ⋯ in the panel's header, for what is seldom pressed. A switch has a tick there, a `Danger` button red words |
| `saves` = `route` | a panel `Button` whose label's first word is "Save" | A route you propose while you hear of the press is saved at once, with Undo (see "Proposing a trip") |
| `closes` = `job` | a `Button` | When the job its press starts first gives a known fraction, the app closes the panel, and the chip on the chart follows the job from there. A job that ends before that, or another press in the panel, leaves it open, so say what went wrong beside the button |
| `opens` = `more` | a `Rows` | Ends each row with an arrow, for a list that opens something; the picked row has no tick |
| `look` = `big` | a `Rows` | Puts the rows side by side as figures: small title, large value |
| `columns` = `1`, `2` or `3` | a `Rows` | Lines up that many first detail cells in columns, the value last; the rest go on a second line |
| `heads` = words split by `\|` | a `Rows` with `columns` | Heads the columns |
| `look` = `board` | a `Rows` with `columns` | Large figures to compare. The picked row is tinted with an edge. Cells past the columns stand under the figures with " · " between; in a row with the level `Warning` only the last of them is marked, so put what is wrong there. A time on the same day as the cell before it shows no day |
| `words` = words split by `\|` | a `Rows` with `look` = `board` | What stands before each figure when the columns do not fit (large text, a narrow phone): "Leave Fri 06:00". The headings are used without it; an empty word leaves the figure alone |
| `look` = `field` | a `Rows` | Lines of a form: the title small, the cells larger under it, as a `Position` with `look` = `row`. In a row with the level `Warning` the cells after the first stand apart, marked |
| `look` = `add` | a `Position` with no place yet | A button with a + and the label, for one more place |
| `chart` = a layer's id | a `Rows` | A tap on a feature of that layer with a row's id picks the row, and opens the panel if it is closed |
| `chart` = a layer's id | a `Position` | While that layer shows, the place can be dragged on the chart |
| `fit` = a layer's id | a `Rows` with `look` = `big` or `board` | On a phone it moves the chart once so that all of that layer is in the part the panel leaves free, when a node with a new id first shows; not when the person has moved the chart since they pressed. Give each new result a new node id |
| `look` = `row` | a `Position` or `DateTime` | Draws it as a list row, its label small and its value larger under it; the whole row picks |
| `look` = `time` | a `DateTime` | Asks only the time; the day stays |
| `look` = `when` | a `DateTime` | Draws the whole choice of a time: a day, a time, any date |
| `now` = `yes` or `no` | a `DateTime` with `look` = `when` | Adds "Now" and "Pick a time" above; `yes` picks Now |
| `first` = `HH:MM` | a `DateTime` with `now` | "Pick a time" starts at this time tomorrow (06:00 without it) |
| `until` = UTC milliseconds | a `DateTime` with `look` = `when` | No day button after this moment's day |
| `look` = `chips` | a `Choice` | Nothing now: every `Choice` follows the one rule below |

A `DateTime` may have both `look` = `row` and `look` = `time`.

**Drawing that goes with your panel.** Put `on-chart` = `while-open` on the
root node of a panel when what you draw only makes sense beside it. Then all
you draw (layers, fields, chart buttons, places to drag) is on the chart
while a panel of yours is open, and none of it is while closed. A panel stays
open while a place or an area is picked for it. The app shows no "Show on
the chart" switch for your plugin, and an earlier switch-off does not apply.
The engine goes by the last tree you sent for that panel, also after you stop.
It does not keep this over a restart of the app, so send the panel when you
load if you draw then.

**The time your panel is about.** A panel about a stretch of time, such as a
trip, says so on its root node: `time-from` and `time-to`, in UTC
milliseconds. While it is open the time bar runs between them instead of over
everything there is to show. Send both, from 1970 to 9999 and the second after
the first, or neither is read. If the chart shows a time outside the range
when it opens or changes, the chart moves to `time-from`. When the panel
closes the chart goes back to now, unless the person moved the time. Where
there is no room for the time bar, and during an alarm or man overboard, the
app does not move the chart into your range. Each man overboard press brings
the chart back to now.

`time-at` = the id of one of your timed layers lets a tap on the chart move
the time: near a point of that layer, the chart goes to the start of the time
that point is shown. Where the next point's range follows on exactly (its
`from_ms` is this one's `to_ms`, or 1 ms after it), the straight way between
the two counts too, and a tap there takes the nearer point's time. Two points
are not joined across a gap in time, nor where more than one point starts at
that moment, as with several boats at the same times. Lines, areas and texts
do not count, so put a point wherever a time should be found, and let the
ranges follow on along a route. Where several are close together, as on a
route out and back, the one closest to the time on the chart wins. Where the
line or point of a row in this panel's `chart` list is more than 4 px nearer
to the tap than any of that, and does not run through the point or both ends
of the straight way, the tap picks the row instead of moving the time. So a
line may bend between two points, as on a tack. A range says nothing about
alarms or route following.

**Times are the app's job.** A plugin cannot know the user's time zone, so it
never works out "tomorrow", a day or a clock time itself. It sends a moment
(`utc_ms`) and gets a moment back (`SetDateTime`). The app shows and picks
every `DateTime` in the zone of the user's times: the device's, or UTC if they
chose that, and then it says UTC. For the same reason, write times in a panel
as typed cells, never as text.

With `look` = `when` the days are today and up to nine more. Another day keeps
the clock time, also over a change to or from summer time; a clock time that a
day does not have moves on. With `now`, a press on "Now" sends the present
moment: take a moment within 60 seconds of your own clock as Now, and send
`now` = `yes` back. "Pick a time" sends tomorrow at `first`. Without these
hints the field is still a date and time that can be picked.

**Picking a row from the chart.** Give the `Rows` the hint `chart` = the id of
one of your layers, and give each feature of that layer the id of its row. A
tap within reach of a feature is then the same `PickRow` action as a tap on the
row. The nearest feature wins; inside an area, away from its edge, a line or a
point across it wins. A layer that is off or not shown at the chart time takes
no tap, nor does a greyed-out list, nor any tap during a route edit, a pick, an
alarm or man overboard.

**Dragging a place on the chart.** Give a `Position` that has its `at` set the
hint `chart` = the id of one of your layers, and draw the place in that layer
(a `Flag` stands on its place). While the layer shows, the person can drag the
place, also with the panel closed (unless your drawing goes with your panel,
`on-chart` = `while-open`). On release you get
`UiAction::SetPosition(PickedPlace { at, name })` with no `name`, as for a
pick: draw the layer again and send the control back with the new `at`. A
greyed-out control cannot be dragged, and no place can be dragged during a
route or area edit, a pick, an alarm or man overboard.

A panel has one title: its own, or your plugin's name if it has none. A
`Choice` of 2 to 5 short options is a row of buttons, else a list with a
tick.

**Buttons.** `Primary` is filled (a thick line at Night), `Normal` is
outlined and `Danger`, for deleting, is outlined in red. A button that is off
is plain grey with its reason above it.

### Buttons on the chart

`ui::set_chart_buttons(&buttons)` puts your buttons on the chart. It replaces
your last list; an empty list takes them away. A stopped plugin's buttons go.

```rust
ui::set_chart_buttons(&[ChartButton {
    id: "list".into(),
    label: vec![
        Cell::Text("3 harbours".into()),
        Cell::Age(Age { since_ms: read_ms, old_after_ms: Some(3_600_000) }),
    ],
    level: Level::Info,          // or Warning; the app picks the colours
    opens: Some("list".into()),  // the panel it opens
    outside_only: false,
}])
```

- At most 3 buttons, 4 cells and 40 characters of text a label (`too-large`).
  Each id is different.
- With `opens`, the app opens that panel and you hear nothing. Without it,
  the press is `on_ui("chart-buttons", id, UiAction::Press)`, and like any
  press it may start a job. So no panel of yours may be named
  `chart-buttons`.
- `outside_only` shows the button only when the middle of the chart is
  outside every field you show. It is also in the menu of a held or right
  clicked place that is outside them.
- If you draw on the chart (features in your layers, or fields you show), your
  buttons are hidden while none of it touches the chart in view. A feature
  counts by the box round it, at any chart time and also while the person has
  its layer off. A plugin that draws nothing keeps its buttons. A `warning`
  button always stays, and an `outside_only` button follows its own rule only.
- The app decides where the buttons sit, and hides them while an alarm, man
  overboard, a pick or a route edit has the screen.
- When there is no room for every button, the app puts some under "More".
  A `warning` button and an `outside_only` button are never put there. On a
  chart too low for the column, they are the only buttons left.

**Ages and values in cells.** `Cell::Age` is shown as "just now", "3 min
old", "6 h old" or "2 days old". The app keeps it right, also when your
plugin is stopped. `Cell::FieldHere(ids)` (at most 8) is the value of the
first of those fields that has data at the boat, or at mid-chart, at the
chart time; you are not told the place or the value. Name your own fields, or
with `fields_read` any. Rows say where it was read, and when, above the list.

In a row, a `Cell::Time` within six days of now is written short ("Sun
09:00"). Cells are joined with commas, but with only a space after words that
come before a time or a number, and on both sides of words between two
numbers. So `Text("ends")` then `Time` reads "ends Sun 09:00", and `Number`,
`Text("from")`, `Number` reads "12.0 kn from 225°T". A `Text` that starts
with a figure ("3 h 20 min") counts as a value, not as words before a number.
A chart button joins its cells the same way, with a dot in place of the
comma. Tables and facts keep full dates.

An empty label on a date and time (`look` = `when`), rows or a choice draws
no line and no gap, and so does an empty off reason.

**Pages.** A panel with several pages sends each as its whole tree. The app
takes the first item's `id` as the page's name and shows a new page from its
top, so keep that `id` the same while the page is the same.

**Rows to pick from.** A `Rows` node is a list the person picks from: each
row has an `id`, a `title`, `detail` cells (at most 6), a `value` cell and a
`level`. At most 200 rows, each id different. A pick arrives as
`UiAction::PickRow(id)`, so you may change the order between the list and the
pick; a pick of a row that has gone is dropped.

**Panels out of the Menu, and opening them.** `PanelInfo { menu: false }`
keeps a panel out of the app's Menu: it is reached from a button or a row.
`ui::open_panel(id)` opens one of your panels and `ui::close_panel()` closes
the open one. Both work only in `on_ui` (`not-allowed` elsewhere, also in a job: to close
a form once its job is on its way, use the hint `closes` = `job`).

The sample `plugins/chart-buttons/` uses all of this.

### A button on a tapped place

Holding a place on the chart, or a right click, opens a menu for it, and a tap
on a drawn object or a saved mark opens its sheet. A command with
`takes_position` that is not a job is a button in that menu and at the top of
those sheets, named by its `title`. There is nothing else to set up:

```rust
CommandInfo {
    name: "show".into(),
    title: "Show this place".into(),
    effect: EffectClass::Reads,
    is_job: false,
    takes_position: true,
}
```

The press is `on_ui("chart-place", "show", UiAction::SetPosition(place))`.
`place.at` is where the person tapped. When they tapped a mark, it is the
mark's position and `place.name` is its name; else there is no name.

- It is a press like any other: you may open one of your panels or start a
  job. So no panel of yours may be named `chart-place`.
- The first 2 such commands are buttons, in the order you offer them. More are
  left out.
- A plugin that is not running has no button.
- With such a button the sheet also opens on empty water, where there is
  nothing else to show. A mark's own sheet has the button too.

In the test kit, `kit.press_place("show", at, Some("Old Quay"))` presses it.
The sample `plugins/place-button/` is all of this.

What the plugin calls (modules in the SDK prelude): `log`, `settings`
(`get`), `nav` (`latest_fix`, `magnetic_variation`), `routes` (read routes,
marks, tracks, the active route), `layers` (`set_layer`, `remove_layer`), `timed_layers`
(`set_timed_layer`),
`ui` (`set_panel`, `update_node`, `set_chart_buttons`, `open_panel`,
`close_panel`), `notices` (`raise`), `drafts`
(`propose`), `route_drafts` (`propose_route`), `storage` (your data folder), `files` (`pick_file`), `net` (`fetch`), `jobs`. The WIT files
in `crates/dhruva-plugin-api/wit` are the exact reference, with a comment on
each call. A call that breaks a permission or a limit returns a `HostError`;
check it.

Events need permissions. `Fix` is sent only to a plugin with `position`;
`ActiveRoute` only to one with `routes_read`; `Follow` only to one with both.
Without the permission the event is never sent, and nothing tells you.
`SettingsChanged` is always sent.

Units follow the project: `_nm`, `_kn`, `_deg` (true), `_m` in names.

**The settings form.** It opens inside your panel and has no Save button: a
switch or a choice is kept as it is picked, a box when it is left, on Enter
or with − and +. A value outside `minimum` and `maximum` is said, and the
last good one stays. A number's unit is its `x-unit`; a unit the engine does
not know goes at the end of the title, as in `"Keep up to (MB)"` (`MB`, `GB`,
`KB`, `s`, `min`, `h`, `days`, `%`, `L` and the `x-unit` ones), and the form
shows it after the number.

**Bad data.** The host refuses a call that carries bad data with
`invalid-input`; nothing else happens to your plugin (no strike), so send it
again with good data. Bad data is:

- a number that is not finite (NaN, infinity);
- a position off the globe (latitude beyond ±90, longitude beyond ±180);
- a box with its south above its north, or off the globe (a box whose west
  is above its east is fine: it crosses 180°);
- a time outside 1970 to 9999;
- a `progress` fraction outside 0 to 1, both for a job's `progress` call and
  for a panel's progress bar (one rule: a float overshoot of up to 0.000001
  is clamped to 0 or 1, more is refused);
- an id (layer, panel, node, command) that is empty, longer than 128 bytes
  or has a control character; a route, mark or track id over 128 bytes;
- a name or title over 200 characters in what the plugin offers at load,
  or a file-picker title over 200 characters (labels on chart features are
  cut, not refused); a fetch with a URL over 2048
  bytes, a header name over 256 or value over 4096 bytes, or a file name over
  255 bytes; a file-picker extension over 16 bytes.

The same applies to `magnetic-variation` and `read-marks-in-box`. A plugin
that offers a bad id or name in `init` is stopped at load (no strike). For
"no data" in a table, send a text cell.

**Times and chart axes.** Every time is **UTC milliseconds since 1970**:
`time` cells, a `time-utc` quantity, a date-time widget, and the x values of
a chart whose `x` axis is `time`. The app shows them in the user's time zone.
On a `distance-nm` axis the x values are nautical miles.

**Layers that change with time.** `set_layer` draws features all the time.
`timed_layers::set_timed_layer` takes the same layer id (offer it in `init`
as any layer) and a list of `TimedFeature { feature, from_ms, to_ms }`: the
feature is drawn from `from_ms` to `to_ms`, both included, in UTC
milliseconds. Use it for a forecast, a tide stream or a route with its
times. The chart shows the features whose time holds now. Rules:

- It is a layer like any other. Each call replaces the whole layer, at most
  once a second; it counts as one of your layers, and the same limits hold
  (200,000 features, 10,000 points in a feature, 32 MiB). The host sends a
  big layer in parts for you; the times count in its size.
- A feature whose `to_ms` is before its `from_ms`, or with a time outside
  1970 to 9999, is left out; the rest of the layer is shown, and the engine
  log says how many were left out, as it does for a bad coordinate. If more
  than half the layer is bad, the call returns `invalid-input` and the old
  layer stays.
- The distinct `from_ms` times (at most 500) are steps of the time bar. The
  layer is drawn at the chart time: the time the person chose, or the clock
  when the bar is on "now" (then the chart redraws it as the time moves past
  the start or the end of a feature, at most once a minute).
- Mixing is fine across calls: a later `set_layer` replaces a timed layer
  and the other way round.

**Proposing a trip.** `drafts::propose` can propose a route as a plain list
of positions. For a trip with stops, use `route_drafts::propose_route(name,
points, note)` (permission `propose`). It makes one draft: one route for the
whole trip, with every stop and via point kept as a route point. Each
`RoutePoint` has an `at` position and, all optional, a `name`, a `note` and
an `eta_ms`:

```rust
RoutePoint {
    at: LatLon { lat_deg: 38.53, lon_deg: -28.63 },
    name: Some("Horta".into()),
    note: Some("Horta, stop 12 h, leave Wed 07:00".into()),
    eta_ms: Some(1_800_086_400_000), // UTC milliseconds
}
```

- It is a draft like any other: it waits in the engine's queue (20 for each
  plugin, 24 hours), the engine writes the summary the person reads, and
  nothing is saved until a person taps Save. Then the route is saved with
  new ids; the names, notes and times are kept.
- At least 2 points, at most 10,000. A trip over several days needs far
  fewer: one point for each course change of more than 10 degrees, or every
  6 hours, is a few hundred for a month at sea.
- Names are plain text on one line, cut at 200 characters. A point with no
  name (a via point) is numbered by the engine ("002").
- A point's `note` is plain text, cut at 120 characters; put the stop's facts
  there. The draft's own `note` (at most 300 characters) is the place for
  the times summary ("4 days, 2 stops, in Horta Wed"). Both are shown in
  quotes, as yours.
- `eta_ms` is UTC milliseconds from 1970 to 9999. The app shows it in the
  user's time zone, the one the tide times use. A time outside that range, or
  a position that is not on the globe, makes the host return `invalid-input`
  and send nothing; it is not a strike, and your next call works.
- `drafts::propose` with a route is unchanged and still works.

**A route saved with one press.** When the person's press was on a button that
says it saves a route, they are not asked a second time. Give the panel
`Button` the hint `saves` = `route` (`Node::hint("saves", "route")`) and a
label that is "Save" or starts with "Save ", such as "Save as route". A route
you propose in that `on-ui` call is then saved at once, and the app says
"Route saved" with Undo.

- The engine checks the button as it is when the person presses it: it must be
  a `Button` in your panel, with the hint, showing the label the person saw.
  If not, the press is an ordinary one and your draft waits for Save. The
  hint does nothing on any other node, a chart button or a place button.
- One press saves one route, proposed before `on-ui` returns. A second route,
  marks and tracks wait for Save, and so does anything proposed from a job,
  an event or after `on-ui` returned. A press your job takes with `jobs.wait`
  never saves.
- You get `DraftResult` with `approved` true when it is saved. A later
  `DraftResult` for the same draft with `approved` false means the person
  undid it and the route is gone: offer Save again.
- If saving fails, the draft waits for Save like any other.
- `kit.warnings()` names the hint on anything but such a button. The test kit
  does not save anything itself.

**Fields.** `fields` is built: a plugin publishes gridded data such as wind
and waves, the engine draws on the chart those the plugin asks it to, and
other plugins with `fields_read` can read them. Read the comments on
`interface fields` in `host.wit`.

- A field lives as long as the plugin is on. It **survives the plugin's own
  fault and restart**: the app keeps showing it, marked stopped. So after a
  restart, `publish` of a field you already have answers `invalid-input`
  ("this field exists: use replace"): call `list-fields` and `replace` the
  ones that are there.
- A plugin's fields go when it is switched off, struck off, updated or
  removed. The field store is emptied when the app starts: a forecast is
  not kept across app restarts. So in `init`, call `list-fields` first:
  `replace` what is there and `publish` the rest.
- Run and valid times must be in 1970 to 9999, like every time a plugin
  sends.
- **Nothing is drawn until you ask.** `fields.show` takes your own fields,
  each with a look that fits its quantity (`numbers` fits all), at most 16.
  With `fields_read` it may name another plugin's field too; it is then
  drawn while your own switch or panel says so.
  Each call replaces the last list; an empty one takes your fields off the
  chart. Show again after you publish a new download, and remember what the
  person chose yourself (`storage`): the app keeps no choice of its own.
- Shown fields with the same `source` text, quantity and level draw as one:
  at each place the newest run (by `run_time_ms`) that has a forecast there
  at the time shown. So show both areas, or the old run and the new one.
- The person has one switch for your plugin ("Hide" with your plugin's
  name, and "Show on the chart"). Off hides your fields, layers and chart
  buttons, and stays off after a restart. It comes back on when the person
  says so, or when a job they started calls `show`. A plugin with the hint
  `on-chart` = `while-open` has no such switch: its panel decides.
- `list-fields` promises no order. To follow the chart, take the fields with
  `shown` set (drawn now, by you or another plugin, so it also follows a
  panel with `fields` = `mine`); otherwise choose
  by quantity, run time and area.
- When nothing you show has data at the chart time, Dhruva says so itself
  in a line at the time bar, under your plugin's name, also for one quantity
  alone. A tap opens your Menu panel, so put there the way to get newer data.
  An `outside-only` button counts only your fields with data at that time, if
  any has.
- Shown fields are never dropped for room. Other old runs are: remove them
  when you no longer need them, or the store drops them.
- Limits: at most 64 fields a plugin, 4,000,000 points a grid, 241 time
  steps a field, 128 MiB (Android 64 MiB) of grid data a plugin. Longitudes
  are -180 to 180 and a grid never wraps; data across the antimeridian goes
  in as two parts. The engine says who published a field, not the plugin.
  You make one call with the whole field; the host splits a big one for
  you. A big `publish` or `read-grid` can need more than the default plugin
  memory: ask for more in the manifest (`memory_mib`). `read-grid` returns
  the grids with their times, the step at or before the start time and one
  point beyond each edge.

**Seeing a result over its own data.** If your panel shows a result that
was made from certain fields, put `fields` = `mine` on its root and name
those fields in `fields.show`, whether you or another plugin published them.
While the panel is open the person sees that data and no other, even after a
newer run has arrived. If a field you used is gone, do not show another in
its place: show none, and say so in the panel.

**Coming in a later version.** `chart-query` (land and depth checks along
legs) is written down but not released. It is `@unstable`, so a plugin that
imports it is **refused at load** ("does not fit the host"; stopped, no
strike) until it is released. Its shape is fixed in `reserved.wit`; read the
comments there. The main limits:

- `chart-query`: at most 10,000 legs a `check-segments` call and 4,000,000
  cells a `safety-mask` call. Each leg is checked along the **great
  circle** (the shorter arc; exactly opposite ends are refused) between its
  two ends, the whole path, finely enough that no land between samples is
  missed. Exactly one answer per leg, in order. Worst answer wins (land,
  shallow, unknown, clear); depths are chart depths with no tide; `unknown`
  is never `clear`. Land and dangers are looked for within the clearance
  of the path, each place judged by the finest chart covering it; a place
  no vector chart with depths covers makes the answer at best `unknown`.
  Land only in the world map gets a berth of max(2 nm, your clearance). A
  path wholly through `open` mask cells checks `clear`. The cell numbers
  are `check` 0, `land` 1, `open` 2, `open-uncharted` 3: a zeroed byte is
  the cautious `check`.
- In both: a number that is NaN, infinite or out of range is
  `invalid-input`.

## The manifest, `plugin.toml`

The sample's manifest:

```toml
id = "org.example.range-rings"
name = "Range rings"
version = "0.1.0"
api = "0.2.0"
author = "Dhruva contributors"
licence = "MIT"
source = "https://github.com/sunayg/dhruva-nav"
description = "Draws rings of equal distance around a saved mark, or around the boat."

[permissions]
position = "Finds the boat when no mark is chosen, and follows it."
routes_read = "Reads the mark you name in the settings."
```

Rules the installer checks:

- `id`: reverse-DNS, lower case (`org.example.name`). `org.dhruva`, `org.dhruvanav` and
  everything under them, and the names of built-in plugins belong to the project. A package that uses
  one installs only when it is signed by one of the project's own keys
  (shipped inside Dhruva; a key can be revoked). Any other signer, or no
  signature, is refused: "This name is kept for Dhruva's own plugins."
- `name` up to 60 characters; `author` up to 100; `description` up to 1000.
- `version` and `api` are semver. A build number after a plus sign counts
  when Dhruva looks for a newer version, so `0.2.11+7` updates `0.2.11`.
- `licence` is an SPDX expression, or `LicenseRef-Proprietary`.
- `icon` is optional: one of the names below, as in `icon = "wind"`. Dhruva
  shows it by your plugin's name. It is drawn in one colour, which Dhruva
  chooses for Day, Dusk and Night. No name, or one that this Dhruva does not
  know, shows a puzzle piece; it never stops an install.
  The icon names: `wind`, `cloud`, `rain`, `sun`, `moon`, `snow`,
  `thermometer`, `fork`, `sailboat`, `compass`, `globe`, `satellite`,
  `radio`, `phone`, `people`, `camera`, `book`, `list`, `calendar`, `clock`,
  `chart`, `gauge`, `ruler`, `calculator`, `fuel`, `battery`, `tools`, `star`.
- `source` is a web address, required unless the licence is proprietary.
- Write `id`, `name`, `version` and the other top-level values as plain
  `key = "value"` lines; `scripts/pack-plugin.sh` reads `id` and `version`
  that way.
- Do **not** write a `[files]` table. The packer adds it (the sha256 of every
  file but `plugin.toml`).
- An unknown key inside `[permissions]` or `[network]` is refused, and so is
  an unknown permission name.
- Dhruva skips any other key or table it does not know, so a later version
  can add one without shutting out this one. `scripts/pack-plugin.sh` refuses
  such a key, so a misspelt `memory_mib` is caught when you pack.

### Permissions

Each permission needs a short reason (up to 200 characters). The user sees
the reasons on the install screen and can turn a permission off later; a
call then fails with "not allowed".

| Name in the manifest | Lets the plugin |
|---|---|
| `position` | read the latest fix and magnetic variation |
| `routes_read` | read saved routes, marks and tracks, and the active route |
| `notices` | raise notices |
| `propose` | propose drafts that a person approves |
| `files` | ask the user to pick a file, and read it |
| `network` | fetch from the hosts listed under `[network]` |
| `fields_read` | read data that other plugins publish, such as wind (a plugin reads its own fields with no permission) |
| `chart_query` | ask whether a line crosses land or shallow water (not built yet: calls answer "unavailable") |

Layers, panels, the settings page, logging, jobs and your data folder
(`storage`) need no permission.

A plugin with both `position` and `network` is shown with the plain line "It
can send your boat's position to: ...". Ask only for what you use.

### Network hosts

`network` needs a host list, and a host list needs `network`:

```toml
[permissions]
network = "Gets the forecast."

[network]
hosts = ["api.example.org", "*.noaa.gov"]
```

Exact host names; a `*.` wildcard only as the leftmost label of a name that
is not a public suffix (never `*.com`). HTTPS only, port 443. At most 50
hosts.

**Downloads to a file.** A `fetch` with `to-file` writes the body into your
data folder, in the engine, and counts against the folder's quota and its
10,000 entries. If the body does not fit, the call returns `too-large` and
no file is left. (A `storage` write over the same room returns `no-room`:
storage says `no-room`, a download says `too-large`.)

A request that gets no answer says one of three things, and only these:
`offline` when the name can't be looked up or the network is unreachable,
`timed-out` for any time-out, the connect one included, and `failed` for the
rest. Say to the person which it was: they can act on the first two. The text
in `failed` and `unavailable` is for logs only.

### Files: your data folder and picked files

**`std::fs` finds no folder.** A plugin has no file system. `File::open`,
`read_dir` and the rest of `std::fs` fail, whatever path you give. The
engine keeps your files and you ask for them by name, through the `storage`
interface. The engine does the file work, so the plugin host holds no file
handle.

In Rust, use `StorageFile` from the SDK. It is `Read`, `Write` and `Seek`:

```rust
use dhruva_plugin_sdk::storage::StorageFile;
use std::io::{Read, Seek, SeekFrom, Write};

let mut f = StorageFile::create("forecast/today.bin")?; // new, or cut to nothing
f.write_all(&bytes)?;
f.seek(SeekFrom::Start(0))?;
let mut back = Vec::new();
f.read_to_end(&mut back)?;
let same = StorageFile::open("forecast/today.bin")?; // must be there
```

`StorageFile::create_in` and `open_in` take the folder as an argument, so
you can test your own code on the desk with a fake. The raw calls are in
the prelude as `storage`: `read`, `write`, `set_size`, `size`, `list`,
`remove`, `rename`.

How it works:

- **Names.** 1 to 255 bytes. Parts joined by `/`, at most 8. A part is
  letters, digits, `.`, `_` or `-`; it does not start with `.`, and does
  not end in `.part`. Anything else (`..`, `/abs`, `a\b`, an empty part)
  is refused with `invalid-input`. Folders are made when you write, and
  go when their last file goes.
- **Parts.** One call moves at most 1 MiB. A read gives fewer bytes at the
  end of the file, and none past it. `StorageFile` loops for you; with the
  raw calls, read on from where the last part stopped. Never read a big file
  in one piece: the plugin's memory cap (128 MiB by default) holds the whole
  plugin, and the engine will not give more than a part at a time.
- **A write** may start anywhere up to the end of the file, not past it.
  `set_size` cuts a file or fills it with zeros.
- **Room.** The quota is `storage_mib` from the manifest. It counts the
  bytes plus 4 KiB for each file. The folder also holds at most 10,000
  files and folders together. A write that would pass the quota, or make an
  entry past that number, writes nothing and returns `no-room`
  (`ErrorKind::StorageFull` from `StorageFile`). A full disk gives the same
  answer but may leave part of the write, so to replace a file safely write a
  temporary name (`state.tmp`), then `rename` it over the old one. With
  `storage_mib = 0` every call is refused with `not-allowed`. Downloads
  (`fetch` with `to-file`) count against the same quota and the same 10,000
  entries, but they answer differently: **storage says `no-room`; a
  download over the room says `too-large`.** A download that replaces a file
  that is already there makes no new entry.
- **Busy.** If the engine's file queue is full it returns `busy`. That
  passes. `StorageFile` tries again a few times (after 10, 20, 40, 80 and
  160 ms) and then gives up with `ErrorKind::WouldBlock`. With the raw
  calls, wait a little and try again; do not loop without waiting.
- **Rate.** Storage and picked-file calls are not held to the 100 calls a
  second that other calls get. The engine bounds them in its own way: it
  works on one of your file calls at a time and keeps 8 waiting; past that
  it returns `busy`.
- **Time.** Each call goes through the engine, so it is slower than a local
  file. A 100 MB file is read in about 100 parts (a few hundred
  milliseconds on a laptop). Read a file once, keep what you need, and do
  not read a byte at a time.

**Picked files** (permission `files`). `files::pick_file(title, extensions)`
asks the person. You get a `PickedFile` with `name()`, `size_bytes()` and
`read(offset, len)`, which gives at most 1 MiB a call, like `storage`. The
engine holds the file; you may have at most 4 open, and drop one to free a
slot. A picked file is read-only. To keep a copy, read it in parts and write
the parts to your data folder.

### Memory and storage

Optional: `memory_mib` (1 to 1024, default 128) and `storage_mib` (0 to
1024, default 64, the size of the plugin's data folder). Ask for more only
when you need it. An update never gets more than the user agreed to without
asking: a **new permission, a new network host, a
higher `memory_mib` or a higher `storage_mib`** makes the user press Install
again, and the install screen lists only what is new, each item in plain
words ("Memory: 67 MB → 268 MB"). Asking for the same or less is no
change: such an update installs as before. Nothing else in the manifest
widens what a plugin may do (name, description, author, licence, `source`
and the API version grant nothing). If a different key signs the update, the
screen lists everything, as for a new plugin. On Android a plugin never gets
more than 512 MiB, whatever `memory_mib` says.

## Test without the app: the test kit

`crates/dhruva-plugin-testkit` runs your component **in your test process**.
It uses the real plugin host (the same Wasmtime, memory cap and deadlines as
the app) and puts fakes where the engine would be. Like the SDK it is not
part of the root Cargo workspace: add it to your own `[dev-dependencies]`
by path or from the repository. Licence `Apache-2.0 OR MIT`. (Inside the
Dhruva repository its `Cargo.lock` must name the same Wasmtime version as
the root `Cargo.lock`; the licence script checks it.) Build your plugin
first (`cargo build --release --target wasm32-wasip2`).

```rust
use dhruva_plugin_testkit::{Kit, Permission};

#[test]
fn draws_three_rings() {
    let wasm = Kit::read_wasm("target/wasm32-wasip2/release/my_plugin.wasm".as_ref()).unwrap();
    let mut kit = Kit::builder(wasm)
        .permissions(&[Permission::Position, Permission::RoutesRead])
        .settings_json(r#"{"rings": 3}"#)
        .fix(60.0, 5.0)          // the fake `nav`
        .start()                 // loads the plugin and runs `init`
        .expect("starts");
    kit.clock().advance_secs(10);
    kit.push_fix(60.1, 5.1).unwrap();                 // an event, if the plugin wants it
    assert_eq!(kit.layer("rings").unwrap().features.len(), 3);
    assert!(kit.problems().is_empty(), "{:?}", kit.problems());
}
```

**What the fakes are**

- **Time events.** `kit.chart_time_changed(ms)`, `kit.chart_time_now()`,
  `kit.field_dropped(id)`, `kit.field_replaced(id)`, `kit.fields_changed()` (or
  `kit.time_event(TimeEvent::..)`) call your `on-time-event` as the engine
  does, whether or not your offers `want` the kind. A plugin without the
  `time-guest` export gets `Err(CallError::Failed(..))` naming `time-guest`.

- **Permissions.** You list what the user granted; the default is none, so
  a plugin that forgets to ask for `position` is refused here as it would be
  on a boat (`not-allowed`).
- **`nav`, `routes`, `settings`.** `.fix(..)`, `.variation_deg(..)`,
  `.route(..)`, `.mark(..)`, `.track(..)`, `.active_route(..)`,
  `.settings_json(..)`. Change them later with `kit.with_world(..)`,
  `kit.push_fix(..)` and `kit.set_settings_json(..)`. Reads are bounded and
  ordered as the engine's are.
- **The clock.** A plugin has no clock import; it learns the time from the
  `utc-ms` of a fix. `kit.clock()` is a fake: it stands still until you
  `advance_secs(..)`, and stamps fixes, notices and drafts.
- **Network.** Recorded replies, from a JSON file (`.recorded_replies_file(..)`)
  or a string (`.recorded_replies(..)`): a list of request → reply pairs.

  ```json
  [ { "request": { "method": "GET", "url": "https://api.example.org/wind?lat=60" },
      "reply":   { "status": 200, "body": "{\"wind_kn\": 12}" } },
    { "request": { "url": "https://api.example.org/down" },
      "reply":   { "error": "no route to host" } } ]
  ```

  `method` is `GET` (default) or `POST`; `url` must match exactly; a request
  `body` is optional and matches when given; a reply has `status`
  (default 200), `headers`, and `body` or `body_hex`. Pairs for one request
  are used in order and the last repeats. **A request that is not recorded
  fails** with `no recorded reply for GET https://…` (the plugin sees this
  text in `host-error::failed`), and `kit.unrecorded_fetches()` lists it.
- **`fields` and `chart-query` (stage 5).** `fields` works in the real host
  and in the kit, where it is a small in-memory store. The real host still
  refuses a plugin that imports `chart-query`, a reserved interface; the kit
  does not, so you can write and test such a plugin before it ships.
  `chart-query` is answered from a GeoJSON file
  (`.charts_geojson(..)`): features of `kind` `coverage` (with `chart` and a
  whole number `finest`, larger is finer), `land`, `depth-area` (`depth_m`),
  `danger` (a point with `depth_m`; 0 or less dries and counts as land) and
  `base-land` (the base map's coast), each but the last with a `chart` name.
  It follows the rules of `reserved.wit`: worst class first, great circles,
  clearance looked for past chart edges, each place judged by the finest
  chart that covers it, a base-map berth of at least 2 nm, `unknown` never
  `clear`, and a safety mask that is never more optimistic than the checks.
  Only safe-side errors: it may call `land` a few metres early, never late.
  Its distances use a flat local map, which stays accurate below about 80°
  of latitude; nearer a pole they are still never too large, but may call a
  place near early. Charts that touch must share their exact corner
  coordinates.
  The module notes of `chart::` list the file format in full.
- **Files.** `.storage_bytes(n)` gives the plugin a data folder with that
  quota (without it the plugin has no storage, as with `storage_mib = 0`).
  The kit makes a real folder in the temp folder and removes it at the end;
  `kit.data_path()` says where it is, so a test can read what the plugin
  wrote or put files there first. `.data_dir(path)` uses your folder instead
  (64 MiB unless `.storage_bytes` says another) and leaves it alone. The
  folder has the engine's rules: the same names, parts of at most 1 MiB,
  the same quota (bytes plus 4 KiB a file), the same cap of 10,000 files and
  folders, and `no-room` for a write over either. A download's `to-file`
  name is one plain name of at most 128 bytes, as in the engine, and a
  download over the room is `too-large`, as in the engine. One difference: a
  download that replaces a file needs room only for what the file grows by
  in the kit; the engine needs room for the whole new body.
  As in the engine, a download answered with a status that is not 2xx
  (403, 429, 503, …) writes no file and keeps no body: the reply has the
  status and `file-bytes: none`.
  `.picked_file(name, bytes)` queues a file the person picks, held in
  memory; each `pick_file` of the plugin takes the next one, and when none
  is left the picker is cancelled. It needs the `files` permission and
  holds at most 4 open.
- **Starting a job from a press.** `kit.ui("main", "compute", UiAction::Press)`
  runs your `on-ui`; if it calls `jobs::start`, the kit answers as the
  engine does (same rules) and runs the job when the press has returned.
  `kit.started_jobs()` gives each one: its id, name, arguments and what
  `run-job` returned (`result`). A job that never ends ends the press with
  `CallError::TimedOut`; test cancel on the real app.

**What you can look at.** `kit.layer(id)`, `kit.panel(id)`, `kit.notices()`,
`kit.drafts()`, `kit.logs()`, `kit.progress()`. Every layer, panel, notice
and draft is also checked when it arrives for what a person would call a
bug (two features with one id, a polygon of two points, two panel nodes with
one id, an empty notice, a route of one point); `kit.problems()` is the list.
`kit.approve_draft(id)` and `kit.reject_draft(id)` play the person.

`kit.published_fields()` lists every field the plugin published, in the order
it first published them: dataset, quantity, level and part, the source, run
time and valid times, the shape of each grid and the number of values. A field
the plugin replaced shows its new data with `replaced` set; a removed one stays
in the list with `removed` set.

**Faults are results, not panics.** `Kit::start()` returns
`KitError::LoadFailed { fault, .. }` when `init` crashes. A command, event or
UI call returns `CallError::Fault { kind, text }` (a trap, a deadline, memory,
stack), and the host stops the plugin for good, as in the app (where the
engine would count a strike and restart it). `.deadlines_ms(init, quick)` and
`.memory_bytes(..)` shorten the limits for a test that expects a fault.

**What the kit does not do.** It does not apply the engine's rates (a layer
once a second, a notice a minute, 20 drafts), the network host list of your
manifest, or the opacity cap on fills. Test those on the real app.

## Pack

Put `plugin.toml` and `plugin.wasm` (the component, renamed) in a folder.
The sample, from the repository root, after `scripts/build-plugins.sh`:

    mkdir -p target/pack/range-rings
    cp plugins/range-rings/plugin.toml target/pack/range-rings/
    cp target/plugins/range-rings.wasm target/pack/range-rings/plugin.wasm
    scripts/pack-plugin.sh target/pack/range-rings -o target/pack/range-rings.dhruvaplugin

The script needs `zip` and `sha256sum`. It adds the `[files]` table and
writes the package. Without `-o` the file is `<id>-<version>.dhruvaplugin`
in the current folder. A package is a zip of at most 64 entries and 256 MiB
unpacked.

## Sign

Signing is optional but recommended. Dhruva uses Ed25519 in
[minisign](https://jedisct1.github.io/minisign/) format, over `plugin.toml`
(which holds every file's hash).

Make a key pair once, and keep the secret key safe:

    minisign -G -p my-plugins.pub -s my-plugins.key

Then pack with the key:

    scripts/pack-plugin.sh target/pack/range-rings -k my-plugins.key -o target/pack/range-rings.dhruvaplugin

`minisign` asks for the key's password. The package then also holds
`plugin.toml.minisig` and `plugin.toml.pub` (the packer takes the public key
from the secret key's name with `.pub`, or from `-p FILE`).

**Not tested here:** `minisign` is not installed on the machine where this
guide was written, so the signing commands above are taken from
`scripts/pack-plugin.sh` and the minisign documentation, and were not run.
The engine's own tests check package signatures with keys made in code.

What users see:

- **Trust on first use.** The key that signed the first install is kept for
  that plugin id. An update must be signed by the same key and have a higher
  version.
- **Unsigned** packages install after a plain warning that nobody vouches
  for the file. An unsigned plugin can only be updated by another unsigned
  file.
- A **different key** on update gets the unsigned warning, plus "This is
  signed by a different author than the version you have."

## Install and try it

In the app: Settings, Plugins, **Install a plugin**, pick the
`.dhruvaplugin`. The install screen shows name, version, author, licence,
signed or not, memory, storage and each permission with your reason. The
plugin can be started in the same step ("Turn on now").

Then, for the sample: open its settings page, name a saved mark (or leave
the name empty to use the boat), and the rings appear under the **Range
rings** layer.

The Plugins screen has a master switch and a switch for each plugin. A
plugin that keeps failing is turned off by Dhruva (see Limits).

## Limits

The engine and the plugin host enforce these. Plan for them.

| What | Limit |
|---|---|
| Plugin memory | 128 MiB default; up to 1 GiB (Linux), 512 MiB (Android). The host holds each plugin's memory to what its manifest asks, and never above that platform cap, on Android the same way as on Linux |
| Data folder | 64 MiB default, up to 1 GiB; bytes plus 4 KiB a file; at most 10,000 files and folders together; names of 1 to 255 bytes, 8 parts; no `std::fs`, files only through `storage` |
| File part | 1 MiB a `storage` or picked-file read or write |
| Picked files | 4 open at once |
| Layer | 32 MiB, 200,000 features, 10,000 points per feature; replaced at most once a second |
| Panel | 2,000 nodes, 256 KiB, 16 levels deep; an off reason 80 characters, a place name 200; 8 hints a node; updates reach the screen at most 10 times a second |
| Rows | 200 rows a `Rows` node, 6 detail cells a row |
| Chart buttons | 3 a plugin; 4 cells and 40 characters a label |
| Settings schema | 64 KiB, 200 fields |
| Events waiting | 64 per plugin |
| Drafts waiting | 20 per source and about 4 MiB of them (the longest route, 10,000 points, fits); gone after 24 hours. Over either, the proposal is refused (`invalid-input`), no strike |
| Notices | 1 a minute shown per plugin; more are folded into a count |
| Network | 4 requests at once, 30 s to connect; 30 s with no bytes ends a request; a reply kept in memory takes 2 minutes at most, a download to a file 60 minutes; downloads count against the data folder |
| Calls to the engine | 100 a second per plugin, then `rate-limited`: wait up to a second and ask again; storage and picked-file calls are exempt, the file pool bounds them |
| Plugin code | 12 MiB |

Deadlines: `init` gets 10 s the first time after an install or update, 5 s
after that. Quick calls get 2 s from the start of execution. Jobs have no
deadline, but must stop soon after the cancel flag is set (5 s). The time a
call spends waiting for the person at the file picker (`files::pick_file`)
does not count against its deadline (at most 10 minutes). Three
failures in 10 minutes turn a plugin off. Dhruva restarts a crashed host
after 1 s, 5 s, 30 s, then 5 minutes.

## What Dhruva promises authors

- The plugin API (WIT files) and the plugin SDK are `Apache-2.0 OR MIT`.
  Using them puts no GPL duty on a plugin by itself. They hold no OpenCPN
  code.
- The API is message-shaped: a plugin runs in another process from the
  engine, shares no memory with it, sees none of its internal data
  structures, and exchanges only documented, versioned messages.
- Once `dhruva:plugin@1.0.0` is out, it stays supported side by side with
  later major versions.
- Dhruva installs any plugin the user chooses, whatever its licence, and
  shows the licence the manifest declares.
- Plugins can be sold, open or closed.
- Dhruva gives no payment, licence-key or copy-protection service. A paid
  plugin can check a key against its own network host, or a key file in its
  folder. Its `.wasm` is readable by anyone who has it.
- Dhruva never bundles a closed plugin with its own builds.

## Licences and selling a plugin (not legal advice)

This is our reading, **not legal advice**. From safest to least certain:

| Shape | Example | Our reading |
|---|---|---|
| **Data, not code**, under any licence | Boat polars, colour ramps, chart data, a GRIB subscription | Very low risk: data is not a program. Data that is really a script with bindings falls into the third row. |
| **A closed program or service at arm's length**, reached over the network by a plugin that is itself open and GPL-compatible | A paid routing or weather service; the open plugin sends a request through the network broker and shows the reply | Low risk: two separate programs talking at arm's length with simple messages. OpenCPN's closed chart plugins use a *local* closed helper program in this way; a remote service is further apart still, and is not even distributed to the user. |
| **A closed WebAssembly plugin** that uses only the Apache/MIT API, in the second plugin-host process, never beside GPL plugins | A closed routing engine shipped as a `.dhruvaplugin` | **Grey area, medium risk.** The FSF's interpreter entry points toward "linked". The separate process, no shared memory, a host with no GPL code and a permissive, generic, documented API point the other way, as GIMP argues. No court has ruled. |
| A closed plugin that needs Dhruva internals or GPL code | none | Not possible: the API exposes no internals, and copying GPL code into a plugin makes it GPL. |

How OpenCPN's closed chart plugins are built: each ships a GPL-2.0-or-later
plugin that OpenCPN loads as a shared library, and a closed helper program
that the plugin starts as a separate process and talks to with small, plain
messages (a command byte, a file name and a key). No written legal reasoning
by the authors was found. It works for them partly because one author holds
the copyright in both parts and wrote the protocol for the purpose. For
Dhruva the same shape is an open plugin plus a closed service (the second
row). A closed **local** helper program is not possible on Android and is not
offered: plugins cannot start programs.

On Android, if the plugin host has to run inside the engine process (a
fallback Dhruva may need), the third row gets weaker there. Dhruva
says so here and in the app.

**The open risk.** A closed WebAssembly plugin is a legal grey area. Dhruva
does not promise it is allowed. A seller of a closed plugin should take legal
advice; the arm's-length service is the shape with precedent behind it.

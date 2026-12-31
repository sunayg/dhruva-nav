# All text in language files: design

Status: approved by Sunay 2026-12-31, to build after 1.0. Nothing is built.

## What and why
Sunay, 2026-12-31: "is it a good time to also separate all text in to l10n
file. So that we are ready for translation in future?"

Every text a person can see or hear read out moves out of the code into
language files, in English only. A later translation is then a new file, not
a code change.

**Goals**
- The running app says exactly what it said before, word for word.
- An alarm, man overboard or GPS message is never blank and never fails
  because a translation is missing. It shows in English.
- New text cannot slip back into the code unnoticed.

**Not in this work:** new wording, translations, a language setting,
right-to-left layout, local number and date styles, the user guide, chart
data (names on charts), names already saved in someone's data ("Route 3"),
logs, and messages meant for plugin authors.

## Where text comes from today
Rough counts from a search of main at b5401c6; they include some lines that
turn out not to be shown.

| Source | Size | Goes to |
|---|---|---|
| App screens (Dart) | about 1,600 lines | `app/lib/l10n/app_en.arb` |
| Android notifications and import (Kotlin) | about 75 | `res/values/strings.xml` |
| Engine (Rust): errors, download, tide and plugin messages | 100 to 200 | `en.ftl` in the engine |
| Object and attribute names (S-57) | already CSV files | stay as they are |
| Weather and Routing | about 350 and 400 | `en.ftl` in each plugin's own repo |

## Approaches
1. **Each part keeps its own language file, in its platform's usual format**
   (picked). Flutter's own ARB files, Android's `strings.xml`, and Fluent
   for Rust. Common translation tools read all three. Plugins stay
   independent.
2. **The engine sends codes and Dart holds all the words.** One file, but
   every engine error and its details would need a new shape across the
   bridge, and plugins would still need their own. More change, more risk.
3. **One shared file for app, engine and plugins.** Ties the plugins to the
   app, which the plugin rules forbid.

## How each part works

### App (Dart)
- Flutter's `gen-l10n`, with generated code in the source tree. English is
  the template, so a message missing from another language is generated in
  English.
- Text is read through one top-level getter, not through the widget tree.
  Much of the text (alarm service, notifications, MOB lines, start-up
  errors) has no `BuildContext`. The getter starts as the English object, so
  it is never null, also before the first screen.
- An unknown language resolves to English in our own function; it never
  throws.
- Sentences are whole messages with placeholders. No gluing of halves:
  another language orders words differently. Counts use plural forms.
- Each message has a short description for the translator: where it shows,
  and what a placeholder holds. Alarm, MOB, anchor and GPS messages have the
  prefix `safety` in their key.

### Android (Kotlin)
- `strings.xml`. Android itself falls back to the English file.

### Engine (Rust)
- `fluent-bundle` (Apache-2.0 OR MIT) behind a small module: English is
  compiled in, and the lookup tries the chosen language, then English.
  Fluent's invisible direction marks are switched off, because they would
  change the text.
- Only text a person sees moves. Internal errors and logs stay in code.
- Code that decides by reading English words must use a kind instead. Known:
  "busy" in `plugin_layer.dart` and `field_layer.dart`, "draft changed" in
  `draft_sheet.dart`, "No prediction" in `tide_panel.dart`.
- Safety logic does not read language files. Whether an alarm sounds never
  depends on text.

### Plugins
- Each plugin holds its own `en.ftl` and its own small lookup. Neither the
  app nor the other plugin is involved.

## Does the plugin API need anything before 1.0? No
A plugin will one day need to learn the app's language. That can be a new
`locale` interface, marked `@since` 1.1, after the freeze.

Tried on 2026-12-31 in a throwaway copy: the host was moved from API 0.2.0
to 0.2.1 with a new `locale` interface, and run against test plugins built
for 0.2.0. All 57 host tests passed, and the plugins' optional
`time-guest` export was still found.

- Old plugins keep working and stay in English.
- A plugin that uses `locale` needs that newer Dhruva. That costs nothing:
  an older Dhruva has no language to tell.
- Name, description and permission reasons in `plugin.toml` can get
  translations in a new table later: this build already skips top-level
  tables it doesn't know.
- "Save" rule: one-press saving needs a button label starting with "Save".
  In another language that fails safe: the route waits for Approve. The
  engine can learn other words later, with no API change.

## Proof that the text is the same
1. **Record and compare.** A test hook records every text and screen-reader
   label shown during the whole Flutter test suite, before and after. The
   two lists must be identical. The same is done for engine messages through
   the Rust tests, and for Android notification text.
2. **Tests keep their expected words.** No expected text in a test changes
   in these pull requests.
3. **Nothing missed.** A test-only made-up language puts brackets round
   every message. Text on screen without brackets was not moved, unless it
   is a name or a number.
4. **Safety fallback.** With a made-up language that lacks, or has blank,
   every `safety` message, the alarm, MOB, anchor and GPS screens and their
   notifications must show the English words.
5. **It stays so.** A CI check fails on new hard-coded screen text, on a
   blank message, and on a translation whose placeholders differ from
   English.

The record is limited to what the tests reach. Messages no test shows are
compared by hand in review, with the old and new text side by side.

## Order
Starts after 1.0 is out (Sunay, 2026-12-31). Recount the text and recheck the
code named above first.

1. App: language files, the getter, the recording, and one small area.
2. App: the other screens, in two or three pull requests by folder. Chart
   drawing code last, after the CM93 fix.
3. Alarm, MOB, anchor and GPS, alone in one pull request, with the fallback
   tests.
4. Engine and Android.
5. Weather, then Routing, in their own repos.

Each pull request leaves a working app. Coding by Sonnet, review on Opus.

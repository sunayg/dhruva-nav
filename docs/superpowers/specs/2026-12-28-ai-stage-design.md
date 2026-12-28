<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# AI (stage 6): design

Date: 2026-12-28. Status: **draft, waiting for the user's approval. Nothing is
built.** Builds on `2026-12-19-dhruva-nav-design.md` §7.1 and §8 ("main
design") and `2026-12-21-plugin-system-design.md` ("plugin design").
Prototype: `2026-12-28-ai-assistant-prototype.html`.
The plugin API question is settled: `2026-12-28-plugin-api-for-ai.md`.

## 1. Decisions to approve

| # | Proposal | Changes the main design? |
|---|---|---|
| 1 | **Only Dhruva takes the yes.** A person approves an AI's draft in Dhruva, on the chart. An answer given inside another AI app does not count, and no file can approve in advance. | Yes, §7.1 allowed both |
| 2 | **An AI may propose three things:** a new route, new marks, and starting to follow a saved route. Anchor watch and settings are left out. | Yes, §7.1 listed alarms and settings |
| 3 | **The boat's position stays private until the person shares it.** Off by default, for each assistant. | New |
| 4 | **Build the link for other AI apps first,** read-only and on Linux. The assistant inside Dhruva comes third. | Same order, smaller steps |
| 5 | **`dhruvad` starts as a small link to the open app.** Running without a screen comes last. Sharing one boat between devices gets its own design. | Yes, §7 put all of this in `dhruvad` |

Why 1: Dhruva can't tell whether a person or a program answered in another app.
Approving in Dhruva also shows the route on the chart first.
Why 2: setting an anchor watch takes a person a few taps. A wrong radius from an
AI is a safety risk with little gain.

## 2. What sailors get

- **Ask in Dhruva:** "When is high water at Dover tomorrow?" "Does this
  route stay in 5 m?" The answer comes from Dhruva's charts, tides and
  weather, and shows what was looked up.
- **Ask from another AI app** on the same computer, using the same data.
- **Let it draft:** "Plan a route to Harbour Bay that stays in 5 m." The AI picks
  the points, Dhruva checks every leg, and the route waits as a draft. Nothing
  changes until a person approves it.

**Goals:** any model, no vendor tie; useful with a local model and no internet;
plain about what leaves the device.

**Not goals:** voice; a model inside the app; an AI that acts on its own or on
a timer; web search; memory between chats; hosted accounts run by the project.

**Failure even if it works:** an alarm waits on AI; a sailor trusts a depth the
model made up; position leaves the device without the person knowing.

## 3. Rules that don't bend

- AI is **off** until someone turns it on. With it off, no AI code runs and no
  connection is made.
- No alarm, chart, MOB or route-following code calls AI code or waits for it.
- An AI has **no tool** for these, not even as a draft:
  - arm, move, silence or turn off the anchor watch;
  - mark, move, silence or clear a MOB;
  - stop following, or delete anything;
  - change settings, or import, download or remove charts;
  - install, change or remove plugins;
  - approve a draft, or open a web address or a file.
- An alarm or MOB screen covers the assistant. The assistant makes no sound.
- Depths, tides, distances and times come from Dhruva's tools. The assistant is
  told never to supply them itself. A model can still be wrong, so answers show
  what was looked up, and the screen says "Check it on the chart".

## 4. How it fits together

```
 Other AI app ──MCP (stdio)── dhruvad ──local socket──┐
                                                      ▼
 Dhruva app ── assistant ───────────────────────► tool desk ── engine
      │            │                                  │
      │            └─ HTTPS to the chosen model       └─ drafts queue
      └─ the person approves drafts here
```

- **The tool desk** (new crate, `dhruva-ai-tools`) is the only way in. It holds
  the list of tools, checks what each caller may use, and calls the engine.
  Both paths use it, so there is one set of AI features.
- **`dhruvad mcp`** speaks MCP and passes calls to the open app over a local
  socket. The MCP library and its async runtime stay out of the process that
  keeps the alarms.
- **The assistant** (new crate, `dhruva-assistant`) runs the chat, in Rust. Dart
  shows it through `EngineApi`.

**Never in the way.** AI work runs on its own low-priority threads and is never
waited on by the engine. At most two tool calls run at once. Each has a time
limit and a size limit.

### Does `dhruvad` share the app's data?

It asks the app and never opens the data folder. Two engines on one folder
would mean two anchor watches and two writers. If Dhruva is closed, `dhruvad`
still lists its tools, and each call answers "Open Dhruva first".

Linux lets a person open Dhruva twice today. The first one open serves AI; the
second leaves the socket alone and says so in Settings › AI.

Later, headless `dhruvad` runs its own engine. An owner lock on the folder then
allows only one engine. **The app always wins:** `dhruvad` lets go when the app
starts. The lock must never stop the app from starting, or a watch from being
restored. That needs its own failure tests.

## 5. Tools

Names are final only once they are built.

| Level | Tool | Gives | Needs |
|---|---|---|---|
| Read | `boat_status` | Position, speed, course, age of the fix, simulator or not, route progress | Position |
| | `alarm_status` | Anchor watch and MOB state. No tool changes it. | Position |
| | `find_place` | Tide stations by name, and marks if Routes is on | – |
| | `routes`, `marks` | Saved ones, by name or area | Routes |
| | `tracks` | Saved tracks, thinned | Position |
| | `chart_at` | Depths, buoys, dangers and chart names around a point | – |
| | `chart_image` | A picture of an area, for models that can see | – |
| | `tides` | Stations near a place; heights, times, currents | – |
| | `weather` | Downloaded forecast at a point or along a route, with its age | – |
| Compute | `check_route` | Land, shallow and uncharted parts of each leg | – |
| | `route_times` | Distance, bearing and arrival at each point, for a speed | – |
| | Plugin tools | Weather routing and others, from plugin API 1.1 | Per plugin |
| Change | `propose_route`, `propose_marks` | A draft | Drafts |
| | `propose_follow` | A draft to follow a saved route | Drafts, Routes |
| | `my_drafts` | Whether its own drafts are waiting, approved, dismissed or expired, and the id of what was saved | Drafts |

- `chart_image` leaves out the boat, tracks, routes and marks unless the caller
  may see them.
- A tool that takes a saved route's name or id also needs Routes. Without it,
  the caller must give the points.
- `check_route` says "unknown" where no chart has depths, never "clear".
- **Depths are chart depths. The tide is never added,** and each answer says so.
  The assistant is told not to add it either.
- `find_place` can't search names printed on charts yet. That needs an index.
  Until then the AI asks the person for a mark or a point.
- `weather` reads the forecasts Dhruva already holds. It works from part 1.
- Every answer has its units in the names, its source and its age.
- To change a saved route, the AI proposes a new one. The old one stays.
- A passage briefing is text the model writes from these tools, not a tool.

**Text from outside is marked as data.** Chart notes, mark names from imported
files and plugin text can carry hidden instructions. Marking helps but doesn't
stop every trick. The real protection is §3: the worst a tricked AI can do is
draft something for a person to refuse. The assistant doesn't load pictures or
open links found in answers, so data can't leak out that way.

### Drafts

AI drafts use the queue and strip that plugins use, with the assistant's name.
Dhruva writes the summary, not the AI. The limits stay at 20 drafts and 24
hours for each source. Removing a connection, or turning AI off, drops its
drafts.

**Dhruva checks every AI route itself,** whether or not the AI did. The draft
shows the result, leg by leg: land, shallow, no depths, or not checked yet.
Routes and follow drafts are both checked. It warns and doesn't refuse, because
the coarse base map counts water near a coast as land. A person decides.

`propose_follow` is new and touches route following, so it is stricter:

- it lasts 15 minutes;
- it is refused while a route is being followed. An AI never replaces the
  route in use; the person stops it first;
- it is dropped if the route is edited or deleted, or any route starts;
- approving is refused while a MOB is active;
- approving makes the same engine call as a person's tap, with the same checks.

## 6. Who may connect

**Another AI app (Linux).** In Settings › AI, the person taps **Connect an AI
app**, names it, and chooses what it may use. Dhruva shows a few lines to copy
into that app. They hold a secret for that connection only.

| Switch | At first |
|---|---|
| Charts, tides and weather | Always on |
| Routes and marks (can show where the boat has been) | **Off** |
| Boat position and tracks | **Off** |
| Suggest drafts | On |

- Each connection shows when it was last used, with **Remove**. Removing works
  at once.
- The socket is open only to the same computer user. A program running as that
  user could already read Dhruva's files, so the secret mainly keeps
  connections apart and lets one be removed.
- Nothing listens on the network until part 5. That needs a pairing code and
  its own review.
- ChatGPT and claude.ai on the web can't reach a boat's computer this way. That
  would need a public server, which is out of scope.

**The assistant in Dhruva** has the same switches. Its agree screen (§9) names
routes and marks, so agreeing turns those on. Position stays off.

Marks matter here: clearing a MOB saves its marks as ordinary marks, so they can
give away where the boat was.

## 7. The assistant

**Where it is.** One **Assistant** row in the Menu, shown only when AI is on. It
opens the same side panel or sheet that plugin panels use, with the chart still
in view. There is no new button on the chart.

**Setting it up.** Settings › AI: choose a service, paste its key, choose a
model, then **Test and turn on**. The services are a short list plus "Other
address". No service is recommended, and the list says which need internet.

**Which model API.** Two are needed, and Dhruva picks the right one:

- **Chat Completions**, which most services and local servers speak.
- **Responses**, because newer OpenAI models can't use tools with reasoning
  through Chat Completions (§12). Requests ask the service not to store them.

**With no internet**

| | At sea with no signal |
|---|---|
| Charts, alarms, MOB, following, drafts | Work as always |
| Assistant with an online model | Says "No internet. The rest of Dhruva still works." Keeps the question, with **Try again**. Never sends it later by itself. |
| Assistant with a local model, on this computer or the boat's Wi-Fi | Works |
| Another AI app using a local model | Works |

**Limits.** One question may use at most 20 tool calls and 3 minutes. **Stop**
always works. Chats stay in memory and are gone when Dhruva closes.

## 8. The key

| | |
|---|---|
| Android | Encrypted with a key held in the Android Keystore |
| Linux | The desktop's password store (Secret Service) |
| Linux without one | Kept until Dhruva closes, and the screen says so. Never written to a plain file. |

The key goes only to the chosen address. It is never in the database, logs,
backups, plugins or tool answers. After it is saved the screen shows only its
last four characters. Changing the address clears it.

`dhruvad` never has a model key: the other AI app brings its own model.

## 9. What leaves the device

Only when the person sends a question, and only to the service they chose:

- the question and the chat so far;
- the answers of the tools the model used.

**How they agree.** Before the first question a screen names the service and
says what is sent. They tap **Agree** or **Not now**. Changing service
starts a new chat and asks again.

**Position.** When a question needs it, the assistant asks: **Share once**,
**Always** or **No**. "Once" means that one question. The looked-up position is
not sent again with later questions, though the answer's own words are. Until
the person shares it, no tool gives the position. A question about
"here" can use the centre of the chart, which also hints at where the boat is,
so that counts as position too.

**Seeing it.** Under each answer, "Looked up" lists the tools used. Tapping one
shows exactly what was sent.

**Other AI apps** send what they read to their own service. The connect screen
says so.

**Addresses.** Web services need HTTPS. Plain HTTP is allowed only to this
device or the local network, for a model aboard, and no key is sent over it to
the network.

**Before it ships**
- `docs/privacy.md` says "Your location is never sent anywhere" and that chart
  downloads are the only network use. Both must change in the same PR.
- The Play data safety form must be updated. Only the user can do this.
- Play requires a way to report bad AI answers without leaving the app, for
  apps its AI policy covers. The policy names apps where a chatbot is a
  central feature, so Dhruva may be outside it. Settle this before the Android
  release of part 3. The project has no server to receive reports.
- Android 17 needs a new permission to reach a model on the boat's Wi-Fi, once
  Dhruva targets it. Ask for it only when someone enters such an address.

## 10. Parts

Each part is usable alone, with its own plan and PR. Stage 5 and the 1.0 release
come first.

| Part | What | Where |
|---|---|---|
| **1. Read from another AI app** | Tool desk, all Read tools, `dhruvad mcp`, connections in Settings › AI | Linux |
| **2. Check and draft** | `check_route`, `route_times`, the three drafts, `my_drafts`, Dhruva's own check on each draft | Linux |
| **3. Assistant in Dhruva** | Chat, setup, key, consent, privacy page | Linux, Android |
| **4. Plugin tools** | Plugin API 1.1; weather routing and forecast downloads as tools | Both |
| **5. Without a screen** | `dhruvad` with its own engine, owner lock, MCP on the boat's network with pairing | Linux |

**Part 1 is the smallest useful piece.** It needs no key and makes no internet
connection. It proves the tools with strong models before any chat screen is
built.

**Limits of part 5:** Dhruva's GPS comes through the app today, so headless
`dhruvad` has no position and can't run an anchor watch until it has a GPS
source. It must refuse, and say why.

**Left out:** other devices using the boat's engine and alarms ("connected to
the boat's watch"). It is mostly a safety and network design, not an AI one.

## 11. Approaches

| Question | Options | Choice |
|---|---|---|
| Where MCP runs | (a) Inside the app. (b) `dhruvad` opens the data itself. (c) `dhruvad` passes calls to the app | **c.** (a) puts the MCP library and an async runtime beside the alarms. (b) makes two engines on one folder. |
| MCP code | (a) Write our own. (b) `rmcp`, the official Rust library | **b.** Many apps still use the older handshake, and it handles old and new. It is Apache-2.0. |
| Assistant's tools | (a) Through MCP. (b) Straight to the tool desk | **b.** Same tools with less to go wrong. |
| Model API | (a) Chat Completions only. (b) Responses only. (c) Both | **c.** (a) loses tools on newer OpenAI models. (b) loses simpler servers. |
| Yes to a draft | (a) In Dhruva. (b) Also in the other AI app | **a.** See §1. |

## 12. What was checked, 2026-12-28

- **MCP** is at version 2026-07-28. It dropped the opening handshake and
  sessions, and changed how a server asks the user something
  ([changes](https://modelcontextprotocol.io/specification/2026-07-28/changelog)).
  A server can serve old and new apps together
  ([versioning](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning)).
- **Few apps are confirmed on the new version.** One list, checked
  2026-10-08, confirms Claude Code and GitHub Copilot CLI
  ([list](https://mcpstepbystep.com/learn/mcp-client-support/)). It is not an
  official source.
- **Asking inside the AI app is patchy.** One tester found it working in
  Claude Code, ChatGPT Desktop and Goose, and not in Claude Desktop
  ([matrix](https://www.elicitly.ai/docs/elicitation/support-matrix/)).
- **`rmcp`** is at 3.17.0 (2026-12-22), Apache-2.0
  ([crate](https://crates.io/crates/rmcp)). Its README says it supports
  2026-07-28 and earlier versions
  ([README](https://github.com/modelcontextprotocol/rust-sdk)).
- **OpenAI** still supports Chat Completions, but from GPT-5.4 it has no tool
  calling there with reasoning on
  ([guide](https://developers.openai.com/api/docs/guides/migrate-to-responses)).
- **Ollama** documents both APIs
  ([Chat](https://docs.ollama.com/api/openai-compatibility),
  [Responses](https://docs.ollama.com/api/openai-responses)).
- **Google Play:** [user data](https://support.google.com/googleplay/android-developer/answer/10144311),
  [AI content](https://support.google.com/googleplay/android-developer/answer/13985936),
  [who it covers](https://support.google.com/googleplay/android-developer/answer/14094294).
- **Android 17:** [local network permission](https://developer.android.com/privacy-and-security/local-network-permission).

Not checked: how well small local models use these tools. Part 1 should try a few
before part 3 promises anything. Nor how well any model picks route points. If
part 2 shows it does badly, AI routes wait for weather routing in part 4.

## 13. Tests that must exist

- The safety files never mention the AI crates (extends
  `no_network_in_safety.rs`).
- With a model or AI app that hangs, floods or sends nonsense, an anchor alarm,
  a MOB and route following still work on time.
- Every tool, called without its switch, gives nothing away. This includes the
  position inside chart pictures, alarm state and weather along a route.
- No tool reaches anything on the "no tool" list in §3.
- `propose_follow`: too old, route edited, route deleted, a route already being
  followed, a route started meanwhile, MOB active.
- An AI route across land, or one Dhruva could not check, always shows a warning
  on the draft.
- A position shared once is not in the next request.
- `dhruvad`: Dhruva closed, closed halfway through a call, an older app, a
  removed connection.
- The key never appears in logs, the database or an error message.
- No internet: a clear message, the question kept, nothing sent later.
- Every screen in both sizes and in Day, Dusk and Night. Safety strips stay in
  view above the assistant.

## 14. My calls, change any of them

The 15 minutes for a follow draft; 20 tool calls and 3 minutes a question; two
tool calls at once; chats not kept; only new routes, never edits; a route draft
over land warns and is not refused.

**What this replaces once approved:** main design §7.1 (approval in another app,
a file that approves in advance, alarms and settings as changes); plugin design
§7.3 (an AI may run `reads` and `computes` commands without asking), §9.5 and
§12 (the arm-anchor draft for AI) and §18. Those get a note pointing here, as do
the comments in `drafts.rs` when part 2 is built.

**Left to the plans:** crate names, tool schemas, the socket's messages, the
key storage library, limits on answer size.

<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# AI (stage 6): design

Date: 2026-12-28, second version. Status: **draft, waiting for the user's
approval. Nothing is built.** Builds on `2026-12-19-dhruva-nav-design.md` §7.1
and §8 ("main design") and `2026-12-21-plugin-system-design.md` ("plugin
design"). Prototype: `2026-12-28-ai-access-prototype.html`.
The plugin API question is settled: `2026-12-28-plugin-api-for-ai.md`.

**What changed.** The first version put an assistant inside Dhruva. The user
turned it around on 2026-12-28: "Instead of giving dhruva access to ai models. I
would give ai models access to dhruva engine." So Dhruva has no chat, no model
choice, no key, and never calls a model. People use the AI app they already
have, and that app uses Dhruva's engine.

## 1. Decisions to approve

| # | Proposal | Changes the main design? |
|---|---|---|
| 1 | **No assistant inside Dhruva.** AI apps connect to Dhruva through MCP, the common way for AI apps to use tools. | Yes, §7.1 had a built-in one |
| 2 | **Reading works with Dhruva closed,** from the first part. The live position, weather and drafts need Dhruva open. | Yes, it was one large headless engine |
| 3 | **Only Dhruva takes the yes.** A person approves an AI's draft in Dhruva, on the chart. A yes in the AI app does not count, and no file can approve in advance. | Yes, §7.1 allowed both |
| 4 | **An AI may propose three things:** a new route, new marks, and starting to follow a saved route. Never the anchor watch or settings. | Yes, §7.1 listed alarms and settings |
| 5 | **Position is private until the person shares it,** for each AI app. So are routes and marks. | New |
| 6 | **Linux first. Phones and tablets after,** and nothing listens on the internet. | New |

Why 3: Dhruva can't tell whether a person or a program answered in another app.
Approving in Dhruva also shows the route on the chart first.
Why 4: setting an anchor watch takes a person a few taps. A wrong radius from an
AI is a safety risk with little gain.

## 2. What sailors get

In the AI app they already use, on the same computer:

- **Ask:** "When is high water at Dover tomorrow?" "Does my route to Harbour
  Bay stay in 5 m?" The answer uses Dhruva's own charts and tides.
- **Draft:** "Plan a route to Harbour Bay that stays in 5 m." The AI picks the
  points, Dhruva checks every leg, and the draft waits in Dhruva.

**Goals:** any AI app that speaks MCP, no vendor tie; works with no internet when
the AI app runs a local model; plain about what each AI app can see.

**Not goals:** a chat in Dhruva; an AI that acts by itself; a public server or
accounts run by the project.

**Failure even if it works:** an alarm waits on AI; a sailor trusts a depth the
model made up; position leaves the device without the person knowing.

## 3. Rules that don't bend

- **Off until someone connects an AI app.** With none connected, no AI code runs.
- No alarm, chart, MOB or route-following code calls AI code or waits for it.
- An AI has **no tool** for these, not even as a draft:
  - arm, move, silence or turn off the anchor watch;
  - mark, move, silence or clear a MOB;
  - stop following, or delete anything;
  - change settings, or import, download or remove charts;
  - install, change or remove plugins;
  - approve a draft, or open a web address or a file.
- Dhruva itself never contacts an AI service.

## 4. How it fits together

```
 AI app ──MCP (stdio)── dhruvad ──┬─ Dhruva open:   local socket ─► tool desk ─► engine
                                  │                                    └─► drafts, approved
                                  │                                        by a person
                                  └─ Dhruva closed: reads the saved charts, tides,
                                                    routes and marks. Writes nothing there.
```

- **`dhruvad`** is a small program the AI app starts. It speaks MCP.
- **The tool desk** (new crate, `dhruva-ai-tools`) is the only way in. It holds
  the tools and checks what each connection may use. The app and `dhruvad` share
  it, so the rules are the same with Dhruva open or closed.

**With Dhruva open,** `dhruvad` passes each call to the app. The MCP library and
its async runtime stay out of the process that keeps the alarms. AI work runs on
low-priority threads, two calls at once, each with a time and a size limit.
The engine never waits for it.

**With Dhruva closed,** `dhruvad` reads the files itself. This is a reader, not a
second engine:

- it opens the main data file read-only, and never opens the safety file;
- it uses the saved chart list and the prepared charts. A chart not prepared yet
  is prepared in a temporary folder;
- it has no GPS, no anchor watch, no plugins and no route following, and says so;
- before every call it looks for the app again. Once Dhruva is open, calls go
  there;
- it must never delay Dhruva's start or the return of an anchor watch. That gets
  its own test.

| | Dhruva open | Dhruva closed |
|---|---|---|
| Charts, tides, saved routes, marks and tracks | Yes | Yes |
| Checking a route | Yes | Yes |
| Live position, alarm state | Yes | "Open Dhruva to see this" |
| Weather | Yes | No. Forecasts are cleared when Dhruva starts and come back through the weather plugin. |
| Drafts | Yes | "Open Dhruva first": a person has to approve there |

**A full engine without a screen is left for later.** Today GPS reaches the
engine only through the app, so a headless engine has no position and can't keep
an anchor watch. It would also need a lock so two engines never share one
folder. It belongs with a fixed GPS source and "connected to the boat's watch".

Linux lets a person open Dhruva twice today. The first one open serves AI; the
second leaves the socket alone and says so in Settings.

## 5. Tools

Names are final only once they are built.

| Level | Tool | Gives | Needs |
|---|---|---|---|
| Read | `boat_status` | Position, speed, course, age of the fix, simulator or not, route progress | Position |
| | `alarm_status` | Anchor watch and MOB state. Dhruva closed: "can't tell", never "all well". | Position |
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

- `chart_image` leaves out the boat, tracks, routes and marks unless the
  connection may see them.
- A tool that takes a saved route's name or id also needs Routes. Without it,
  the caller must give the points.
- `check_route` says "unknown" where no chart has depths, never "clear".
- **Depths are chart depths. The tide is never added,** and each answer says so.
- `find_place` can't search names printed on charts yet. That needs an index.
  Until then the AI asks the person for a mark or a point.
- Every answer has its units in the names, its source and its age, and the line
  "Check it on the chart. Not for primary navigation."
- To change a saved route, the AI proposes a new one. The old one stays.
- The server's instructions tell the model to use the tools for depths, tides,
  distances and times, and never to supply its own. **Dhruva can't enforce
  that:** the words the person reads are written and shown by the AI app.

**Text from outside is marked as data.** Chart notes, mark names from imported
files and plugin text can carry hidden instructions. Marking helps but doesn't
stop every trick. A tricked AI can only draft something for a person to refuse,
or pass on what its switches let it read. That is why the switches start off.

### Drafts

AI drafts use the queue and strip that plugins use, with the connection's name.
Dhruva writes the summary, not the AI. The limits stay at 20 drafts and 24
hours for each source. Removing a connection drops its drafts.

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

In Settings › AI apps, the person taps **Connect an AI app**, names it, and
chooses what it may use. Dhruva shows a few lines to copy into that app. They
hold a secret for that connection only; Dhruva keeps only its hash.

| Switch | At first |
|---|---|
| Charts, tides and weather | Always on |
| Routes and marks (can show where the boat has been) | **Off** |
| Boat position and tracks | **Off** |
| Suggest drafts | On |

Marks matter here: clearing a MOB saves its marks as ordinary marks, so they can
give away where the boat was.

- **What the connect screen says:** "This AI app may send what it reads to its
  own service." Dhruva can't see or limit what happens after that.
- **Seeing it.** Each connection lists its last 50 look-ups. Tapping one shows
  what was given. The list is kept on the device, also for calls made while
  Dhruva was closed. Removing the connection deletes it.
- **Remove** works at once.
- The socket is open only to the same computer user. A program running as that
  user could already read Dhruva's files, so the secret mainly keeps
  connections apart and lets one be removed.

## 7. Phones and tablets

A phone's AI app can't start `dhruvad`, so the Linux way does not work there.
**The Claude and ChatGPT phone apps can't reach Dhruva** without putting it on
the internet: Claude connects from its maker's servers, and ChatGPT's custom
connections work on the web only (§11).

| Way | Works with | What it exposes | Proposal |
|---|---|---|---|
| **A. Same phone.** Dhruva answers on an address only that phone can reach. | AI apps that speak MCP themselves, such as Rikka and Kelivo | Other apps on the phone can reach the address too, so every call needs the secret. Nothing is on the network. | **Part 3**, after a short trial |
| **B. Laptop to tablet.** The AI app runs on a laptop aboard. `dhruvad` there talks to Dhruva on the tablet over the boat's Wi-Fi. | Every AI app that works in part 1 | Dhruva is reachable from that Wi-Fi while this is on. Needs pairing by code and an encrypted link, or others on a marina's Wi-Fi could read it or knock. | **Part 4**, with its own security review |
| **C. Gemini through Android** (AppFunctions) | Gemini, Android 16 or newer | What Gemini reads goes to Google | Not now: only system assistants may call, and access to Gemini is a preview you apply for |
| **D. A public address or tunnel** | Claude and ChatGPT, on phones or the web | A way to the boat's data from the internet, through someone else's servers | **Not offered** |

- A and B are off until turned on, with the same switches and secrets. While on,
  a strip in Settings and an Android notification say so.
- B is Dhruva's own link between `dhruvad` and the app, so the AI app needs no
  certificate and sees no difference.
- On Android the MCP part runs in its own process, as the plugin host does.
- **Not proven yet for A:** that these apps accept a plain local address, and that
  Android keeps Dhruva awake behind another app. Part 3 starts with a one-day
  trial. If it fails, skip to part 4.
- Android 17 asks for a permission before an app takes connections from the
  local network, once Dhruva targets it. B needs it. The page read does not say
  whether A does.

## 8. With no internet

| | At sea with no signal |
|---|---|
| Charts, alarms, MOB, following, drafts | Work as always |
| `dhruvad` and all tools | Work |
| An AI app with a local model | Works |
| An AI app with an online model | Can't answer. Dhruva is not affected. |

## 9. Parts

Each part is usable alone, with its own plan and PR. Stage 5 and the 1.0 release
come first.

| Part | What | Where |
|---|---|---|
| **1. Read** | Tool desk, all Read tools, `dhruvad` with Dhruva open or closed, Settings › AI apps | Linux |
| **2. Check and draft** | `check_route`, `route_times`, the three drafts, `my_drafts`, Dhruva's own check on each draft | Linux |
| **3. Same phone** | Trial first, then way A | Android |
| **4. Laptop to tablet** | Way B: pairing, encrypted link, security review | Linux, Android |
| **5. Plugin tools** | Plugin API 1.1; weather routing and forecast downloads as tools | Both |

**Recommended order:** as listed. Reading with Dhruva closed moves from last to
part 1, because it needs no second engine and lets people plan at home. If part 1
proves too large for one PR, "Dhruva open" goes in first.

**Before it ships**
- `docs/privacy.md` says "Your location is never sent anywhere". Dhruva still
  sends nothing itself, but a connected AI app may. The page must say so in the
  same PR as part 1.
- Before part 3, the user checks the Play data safety form and, if Dhruva keeps a
  service running, Play's form for that. Only the user can do this.

## 10. Approaches

| Question | Options | Choice |
|---|---|---|
| Who has the chat | (a) Dhruva. (b) The person's own AI app | **b.** The user's decision. It also drops keys, model choice and calls to AI services. |
| Dhruva closed | (a) Refuse. (b) Read the saved files. (c) Run a full engine | **b.** (a) means opening Dhruva for a tide time. (c) risks two engines and has no GPS. |
| Where MCP runs | (a) Inside the app. (b) In `dhruvad` | **b.** (a) puts the MCP library and an async runtime beside the alarms. |
| MCP code | (a) Write our own. (b) `rmcp`, the official Rust library | **b.** Many apps still use the older handshake, and it handles old and new. It is Apache-2.0. |
| Yes to a draft | (a) In Dhruva. (b) Also in the AI app | **a.** See §1. |

## 11. What was checked, 2026-12-28

- **MCP** is at version 2026-07-28, which dropped the opening handshake
  ([changes](https://modelcontextprotocol.io/specification/2026-07-28/changelog)).
  A server can serve old and new apps together
  ([versioning](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning)).
- **Few apps are confirmed on the new version**
  ([list](https://mcpstepbystep.com/learn/mcp-client-support/), not official).
- **`rmcp`** is at 3.17.0, Apache-2.0
  ([crate](https://crates.io/crates/rmcp)), and says it supports both
  ([README](https://github.com/modelcontextprotocol/rust-sdk)).
- **Claude** connects to custom servers "from Anthropic's cloud infrastructure,
  rather than from your local device", so they must be on the public internet.
  Claude Desktop can also start local ones
  ([help](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp)).
- **ChatGPT** connects only to remote servers or through OpenAI's tunnel, and
  custom ones are web only
  ([help](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt)).
- **Rikka** on Android reaches servers "on the same local network" and can send
  a secret with each call ([docs](https://docs.rikka-ai.com/extensions/mcp)).
  **Kelivo** runs on Android and speaks MCP over HTTP
  ([README](https://github.com/Chevey339/kelivo)). Neither was tried.
- **Android AppFunctions:** needs Android 16; only authorised system assistants
  may call other apps; Gemini access is by application
  ([overview](https://developer.android.com/ai/appfunctions)).
- **Android 17:** [local network permission](https://developer.android.com/privacy-and-security/local-network-permission).
- **In our code:** the main data file is in WAL mode, which allows readers beside
  a writer. The saved chart list can be opened without a scan
  (`Catalog::from_saved_list`). The forecast store is emptied when the engine
  starts. Reading beside a running app was not tried.

Not checked: how well any model uses these tools or picks route points. Part 1
should try a few, including a small local one. If part 2 shows AI routes are
poor, they wait for weather routing in part 5.

## 12. Tests that must exist

- The safety files never mention the AI crates (extends
  `no_network_in_safety.rs`).
- With an AI app that hangs, floods or sends nonsense, an anchor alarm, a MOB and
  route following still work on time.
- `dhruvad` reading while Dhruva starts: no delay to the start, the alarms or a
  restored anchor watch. Killed halfway through a read: nothing is damaged.
- `dhruvad` with Dhruva closed changes no file in the data folder except its own
  look-up list, and never opens the safety file.
- Dhruva opening or closing halfway through a call; an older app; a removed
  connection, with Dhruva open and closed.
- Every tool, called without its switch, gives nothing away. This includes the
  position inside chart pictures, alarm state and weather along a route.
- No tool reaches anything on the "no tool" list in §3.
- `propose_follow`: too old, route edited, route deleted, a route already being
  followed, a route started meanwhile, MOB active.
- An AI route across land, or one Dhruva could not check, always shows a warning
  on the draft.
- Parts 3 and 4: a call with no secret or a wrong one, a web page trying the
  address, and for part 4 a device that was never paired.
- Every screen in both sizes and in Day, Dusk and Night. Safety strips stay in
  view.

## 13. My calls, change any of them

The 15 minutes for a follow draft; 50 look-ups kept; two tool calls at once; only
new routes, never edits; a route draft over land warns and is not refused.

**What this replaces once approved:** `CLAUDE.md`, where it says the assistant
speaks the OpenAI-compatible API (MCP alone keeps Dhruva free of one vendor);
main design goal 5 (the built-in assistant), §7.1 and §8 stage 6, where goal 6
(no screen) moves later; plugin design §7.3 (an AI may run
`reads` and `computes` commands without asking), §9.5 and §12 (the arm-anchor
draft for AI) and §18. Those get a note pointing here, as do the comments in
`drafts.rs` when part 2 is built.

**Left to the plans:** crate names, tool schemas, the socket's messages, limits on
answer size, how `dhruvad` is packaged.

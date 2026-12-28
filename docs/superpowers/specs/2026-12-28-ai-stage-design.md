<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# AI (stage 6): design

Date: 2026-12-28, fourth version. Status: **approved by the user, 2026-12-28.
Built on its branch, not merged, not tried with real AI apps or phones.** Builds on `2026-12-19-dhruva-nav-design.md` §7.1
and §8 ("main design") and `2026-12-21-plugin-system-design.md` ("plugin
design"). The plugin API question is settled: `2026-12-28-plugin-api-for-ai.md`.

**How it got here.** The first version put an assistant inside Dhruva. The user
turned it around on 2026-12-28: "Instead of giving dhruva access to ai models. I
would give ai models access to dhruva engine", and then: "from dhruva end it will
be headless", and: "how can the ai app connect. So some sort of gatekeeping will
be needed". Asked whether that included the phone, the user said yes, that "over
tailscale or vpn should be fine", and that public access "would be problematic".
So Dhruva has no chat and no model choice, never calls a model, and is never on
the public internet. People use the AI app they already have. **The gate in §4 is
the centre of this design.**

## 1. Decisions to approve

| # | Proposal | Changes the main design? |
|---|---|---|
| 1 | **No assistant in Dhruva.** AI apps connect to **Dhruva's MCP server**, a program without a screen. MCP is the common way for AI apps to use tools. Its command is `dhruvad`. | Yes, §7.1 had a built-in assistant |
| 2 | **A person lets each AI app in, once, in Dhruva.** The gate is shut until they open it. Position, routes and marks stay private unless they allow them. | New |
| 3 | **One small place in Dhruva:** Settings › Connected apps, to let an app in, see which are connected and remove one. | New |
| 4 | **Only a person in Dhruva takes the yes,** in the drafts strip the app already has. A yes in the AI app does not count, and no file can approve in advance. | Yes, §7.1 allowed both |
| 5 | **An AI may propose three things:** a new route, new marks, and starting to follow a saved route. Never the anchor watch or settings. | Yes, §7.1 listed alarms and settings |
| 6 | **The full engine without a screen comes in part 4,** for weather and weather routing. It keeps no anchor watch. | Smaller than §7 |
| 7 | **Phones reach it two ways:** through an AI app that runs on the computer, or over a private network (VPN). **Never over the public internet.** | §7 had HTTP on the network with a pairing code |
| 8 | **The server runs on Linux.** A phone or tablet can use it but not be it. | New |

Why 4: Dhruva can't tell whether a person or a program answered in another app.
Approving in Dhruva also shows the route on the chart first.
Why 5: setting an anchor watch takes a person a few taps. A wrong radius from an
AI is a safety risk with little gain.

## 2. What sailors get

In the AI app they already use, on the same computer or from a phone (§7):

- **Ask:** "When is high water at Dover tomorrow?" "Does my route to Harbour
  Bay stay in 5 m?" The answer uses Dhruva's own charts and tides.
- **See:** the AI can ask for a picture of the chart.
- **Draft:** "Plan a route to Harbour Bay that stays in 5 m." The AI picks the
  points, Dhruva's engine checks every leg, and the draft waits in Dhruva.

**Goals:** any AI app that speaks MCP, no vendor tie; works with no internet when
the AI app runs a local model; plain about what each AI app can see.

**Not goals:** a chat in Dhruva; an AI that acts by itself; a public server or
accounts run by the project.

**Failure even if it works:** an alarm waits on AI; a sailor trusts a depth the
model made up; position leaves the device without the person knowing.

## 3. Rules that don't bend

- **Shut until a person lets an AI app in.** An app that was not let in gets no
  answers, and Dhruva does no work for it.
- No alarm, chart, MOB or route-following code calls AI code or waits for it.
- An AI has **no tool** for these, not even as a draft:
  - arm, move, silence or turn off the anchor watch;
  - mark, move, silence or clear a MOB;
  - stop following, or delete anything;
  - change settings, or import, download or remove charts;
  - install, change or remove plugins;
  - approve a draft, or open a web address or a file.
- Dhruva itself never contacts an AI service.

## 4. The gate

### Letting an app in, the first time

1. The person adds `dhruvad mcp --name "My AI app"` to the AI app's own MCP
   settings. That line gives no access.
2. In Dhruva they open Settings › Connected apps and tap **Connect an AI app**.
   The gate now takes new requests for 10 minutes.
3. The AI app makes its first call. The MCP server answers with a short code: "Check
   that Dhruva shows 4827."
4. Dhruva shows the request. The person checks the code, picks what the app may
   use, and taps **Allow** or **Refuse**.

```
 Connect an AI app
 "My AI app" wants to connect.      Code 4827
 Charts, tides, weather             Always
 Routes and marks                   Off
 Boat position and tracks           Off
 It may send what it reads to its own service.
 [ Allow ]   [ Refuse ]
```

**The person says yes in Dhruva,** never in the AI app. After that the app works
without asking again, also while Dhruva is closed. The MCP server holds a key made
for that app. Dhruva keeps only the key's hash and what was allowed.

As built: connecting closes before the 10 minutes are up when the page is left,
when something covers it, or when an alarm or man overboard screen comes up.

On a computer where Dhruva was never set up, such as a server, there is no screen
to say yes on. There, and only there, `dhruvad allow` in a terminal does it.

### What an app may do

| | At first |
|---|---|
| Charts, tides and weather; suggesting drafts | Yes, once let in |
| Routes and marks. They can show where the boat has been: clearing a MOB saves its marks as ordinary marks. | **No** |
| Boat position, tracks and alarm state | **No** |
| Anything on the "no tool" list in §3 | **Never.** There is no choice for it. |

### Seeing and removing

Settings › Connected apps lists each app with what it may use and when it was last
used. The person can change what it may use, or tap **Remove**.

Removing works on the next call, with Dhruva open or closed. The key stops working
and the app's waiting drafts are dropped. `dhruvad log` prints the last 50
look-ups of each app.

If the list can't be read, nobody is let in.

### An unknown program that tries to connect

- **Gate shut:** it gets "Not connected. In Dhruva, open Settings › Connected
  apps." It learns nothing else. Nothing pops up over the chart, so it can't nag
  the crew.
- **Gate open:** it appears as a request, with its name and code. If the code is
  not the one in the person's AI app, they refuse it. One request shows at a time.
- **Another person's account on the computer:** can't reach the socket or the key.

### What this gate can and can't stop

| It stops | It can't stop |
|---|---|
| An AI app nobody let in | A harmful program already running as the same computer user. It can read Dhruva's files without asking, copy an app's key, or change the list itself. |
| A let-in app asking for more than it was allowed | An AI app that may run commands or edit files on the computer, if it chooses to go around the gate the same way |
| Other users of the computer | An AI app that controls the mouse and screen. It could tap **Allow** or **Approve** itself. |
| Any AI app changing the anchor watch, MOB or settings through its tools | What an AI app does with data after it was allowed to read it |

So on one computer the gate keeps honest apps to what was agreed. It is **not**
protection from a hostile program, and Dhruva must not claim that. The manual says
this, and says not to let an AI app both control the screen and use Dhruva.

### Why options in the AI app are not enough

The settings line sits in the AI app's own files. An AI app that can edit files
could give itself the position, and no person would be asked. There would also be
no list of who is connected and no way to cut one off from Dhruva. That is worth
one small page.

### The same gate over a VPN

Being on the VPN is **not** enough to get in. The page, the yes, the choices, the
list and **Remove** stay the same. Added:

- **Off until turned on.** Settings › Connected apps has **Allow over a VPN**, off
  at first. Turning it off cuts every such app at once.
- **A key per app, made by Dhruva.** After **Connect an AI app** and **On another
  device**, Dhruva shows the address and a key once, to enter in the phone's AI
  app. The key is random and long enough that it can't be guessed.
- **Still a yes.** The app's first call shows as a request with its name and the
  device it comes from. The key works only after the person taps **Allow**.
- **Only on the VPN.** The server answers on the VPN's own address. It refuses to
  start on a Wi-Fi, wired or public address, so a marina's Wi-Fi never sees it.
- **Encryption** between the devices is the VPN's.
- **Repeated tries.** After 20 wrong keys in a minute a device is ignored for 10
  minutes. Everyone else keeps working. A caller without a key learns only that it
  was refused.
- **Web pages** that try to call the address are refused.

A lost phone: tap **Remove** in Dhruva, and take the phone off the VPN. The VPN
part gets its own security review before it ships.

## 5. How it fits together

```
 AI app ──MCP (stdio)── dhruvad ── tool desk ──┬─ reads charts, tides, routes, marks
                                               └─ Dhruva open: local socket to the app,
                                                  for position, weather and drafts
```

- **Dhruva's MCP server** is a small program the AI app starts, with the command
  `dhruvad`. It has no screen.
- **The tool desk** (new crate, `dhruva-ai-tools`) is the only way in. It holds
  the tools and checks the gate on every call.
- **It reads the files itself.** It opens Dhruva's main data file read-only and
  never opens Dhruva's safety file. To read charts and tides it runs its own copy
  of the engine on **its own folder**, with no plugins and no GPS, and nothing
  that can arm an alarm. (Reworded while planning part 1, 2026-12-28.)
- **It writes only in its own folder:** keys, prepared charts, waiting drafts and
  the list of look-ups. In Dhruva's data folder it changes nothing. SQLite itself
  may leave two helper files beside the main data file (`-wal`, `-shm`), the same
  ones Dhruva uses.
- **Dhruva need not be set up on that computer.** `--charts` and `--tides` can
  name the folders.
- **When Dhruva is open,** calls for the position, alarm state, weather and drafts
  go to the app over a socket only the same computer user can open. That work runs
  on low-priority threads, two calls at once, each with a time and a size limit.
  The engine never waits for it.
- The MCP library and its async runtime stay out of the process that keeps the
  alarms.
- Reading must never delay Dhruva's start or the return of an anchor watch. That
  gets its own test.

> **Built differently, 2026-12-28.** Calls made while building, for Sunay to
> look at.
>
> - With Dhruva closed the server runs a copy of the plugins that are on, in
>   its own folder. It never opens an engine on Dhruva's folder.
> - "In Dhruva's data folder it changes nothing": SQLite's two helper files
>   may also appear beside `plugins.sqlite`.

### With no Dhruva screen anywhere

This is also what an AI app gets with Dhruva closed.

| | Part 1 | Part 4: full engine |
|---|---|---|
| Chart depths, dangers, chart pictures | Yes | Yes |
| Tides and currents | Yes | Yes |
| Saved routes, marks and tracks, if allowed | Yes | Yes |
| Checking a route, times along it | Yes | Yes |
| Weather already downloaded, weather routing | No | Yes |
| New weather downloads | No | Only after a person's yes in Dhruva, as today |
| **Live position** | No | No |
| **Anchor watch and alarms** | No | No |
| **Approving a draft** | No | No. It waits. |

**What is lost, plainly:**

- **Position and alarms.** GPS reaches the engine only through the app today. An
  engine with no GPS can't watch an anchor, and one with no screen or speaker
  can't wake anyone. So the headless engine never keeps an anchor watch, and
  `alarm_status` answers "can't tell", never "all well".
- **The yes.** With nobody at a screen there is nobody to approve. A route or
  marks draft waits in the MCP server's folder and shows in the strip when Dhruva
  next opens.

### Should the full headless engine move earlier?

**It is in this stage, but goes last.** Most of
what an AI needs is charts, tides and route checks, and those work in part 1 with
no engine running. What the full engine adds is plugins: weather and weather
routing.

It also brings a real risk, two engines on one data folder. So an owner lock comes
with it, and **the app always wins:** the server lets go when Dhruva starts.
The lock must never stop Dhruva from starting or a watch from being restored.
Position and alarms without a screen wait for a fixed GPS source the engine can
read itself.

Linux lets a person open Dhruva twice today. The first one open answers
the MCP server; the second leaves the socket alone.

## 6. Tools

Names are final only once they are built.

| Level | Tool | Gives | Needs |
|---|---|---|---|
| Read | `boat_status` | Position, speed, course, age of the fix, simulator or not, route progress. Dhruva must be open. | Position |
| | `alarm_status` | Anchor watch and MOB state. Dhruva must be open. | Position |
| | `find_place` | Tide stations by name, and marks if Routes is allowed | – |
| | `routes`, `marks` | Saved ones, by name or area | Routes |
| | `tracks` | Saved tracks, thinned | Position |
| | `chart_at` | Depths, buoys, dangers and chart names around a point | – |
| | `chart_image` | A picture of an area, for models that can see | – |
| | `tides` | Stations near a place; heights, times, currents | – |
| | `weather` | Downloaded forecast at a point or along a route, with its age | – |
| Compute | `check_route` | Land, shallow and uncharted parts of each leg | – |
| | `route_times` | Distance, bearing and arrival at each point, for a speed | – |
| | Plugin tools | Weather routing and others, from plugin API 1.1 | Per plugin |
| Change | `propose_route`, `propose_marks` | A draft | – |
| | `propose_follow` | A draft to follow a saved route | Routes |
| | `my_drafts` | Whether its own drafts are waiting, approved, dismissed or expired, and the id of what was saved | – |

- `chart_image` leaves out the boat, tracks, routes and marks unless the app was
  allowed them.
  As built: the picture never shows the boat, routes or marks.
- A tool that takes a saved route's name or id also needs Routes allowed. Without
  it, the caller must give the points.
- `check_route` says "unknown" where no chart has depths, never "clear".
- **Depths are chart depths. The tide is never added,** and each answer says so.
- `find_place` can't search names printed on charts yet. That needs an index.
  Until then the AI asks the person for a mark or a point.
- Every answer has its units in the names, its source and its age, and the line
  "Check it on the chart. Not for primary navigation."
- To change a saved route, the AI proposes a new one. The old one stays.
- The server's instructions tell the model to use the tools for depths, tides,
  distances and times, and never to supply its own. **Dhruva can't enforce that:**
  the words the person reads are written and shown by the AI app.

**Text from outside is marked as data.** Chart notes, mark names from imported
files and plugin text can carry hidden instructions. Marking helps but doesn't
stop every trick. A tricked AI can only draft something for a person to refuse,
or pass on what it was allowed to read. That is why the private things start off.

### Drafts

AI drafts use the strip and the sheet that plugins use, with the AI app's name. The
sheet already draws the draft on the chart, dashed. Dhruva writes the summary, not
the AI. The limits stay at 20 drafts and 24 hours for each source.

A draft made while Dhruva is closed waits in the MCP server's folder. When Dhruva
opens it reads the draft as untrusted text, checks it like any plugin's, and shows
it in the strip. The 24 hours count from when it was made.

**Dhruva checks every AI route itself,** whether or not the AI did. The summary
then says what is wrong and on which legs: land, shallow, no depths, or not checked
yet. This is one more line of text, not a new screen.
Routes and follow drafts are both checked. It warns and doesn't refuse, because
the coarse base map counts water near a coast as land. A person decides.

`propose_follow` is new and touches route following, so it is stricter:

- Dhruva must be open, and the draft lasts 15 minutes;
- it is refused while a route is being followed. An AI never replaces the
  route in use; the person stops it first;
- it is dropped if the route is edited or deleted, or any route starts;
- approving is refused while a MOB is active;
- approving makes the same engine call as a person's tap, with the same checks.

## 7. From a phone

**The Claude and ChatGPT apps can't use a VPN address.** They don't call an MCP
server from the phone. Claude calls it "from Anthropic's cloud infrastructure,
rather than from your local device", and its help page says that holds for the
mobile apps too. ChatGPT takes custom servers on the web only (§11). Their
companies' computers are not on the person's VPN. The only fix would be a public
address, which is ruled out.

**What does work:**

| Way | How | Needs | Who sees the answers | Part |
|---|---|---|---|---|
| **A. The Claude app, through Claude Code on the computer** | Claude Code runs on the computer and uses Dhruva's MCP server there. The Claude app on the phone drives that session (Remote Control). | The computer on, with internet and Claude Code running. No VPN. A paid Claude plan. | Anthropic, which also stores the chat | **1**, nothing extra to build |
| **B. A phone AI app that calls servers itself,** such as Rikka or Kelivo | Over Tailscale or another VPN, straight to Dhruva's MCP server | The computer on, the VPN on both, a key from Dhruva | The model service that app uses | **3** |
| **C. Any AI app in a terminal** | Log in to the computer over the VPN with SSH | The computer on | That app's service | **1**, nothing extra to build |

A and C reach a server that never leaves the computer, so they use the gate as it
is. With A, note that Claude Code can run commands on the computer, so its own
permission questions matter as much as the gate (§4).

**B is not proven.** Rikka's guide says it reaches servers on the local network or
over a VPN, and can send a key. Whether these apps accept a plain address inside a
VPN is not known. Part 3 starts with a short trial of two apps. If they insist on
HTTPS, Tailscale can give an address that only the person's own devices reach.
**Tailscale Funnel is a different thing:** it is public, and it is not used.

**Where the server runs**

| Computer | Gives | With no signal |
|---|---|---|
| Always on, aboard (Linux laptop or small computer) | Everything in §5 for that boat | A phone ashore can't reach it. Aboard, Dhruva and local AI apps go on working. |
| Always on, at home | Charts, tides, routes saved **there**. Not the boat's position. | The boat being offline doesn't matter |
| The tablet or the phone itself | Not offered: Android has no place for the server, and stops apps in the background | – |

- **Nothing moves between devices.** Dhruva doesn't share routes between a tablet
  and a computer. A draft made from a phone waits on the computer that runs the
  server, and is approved there, not on the phone.
- Someone who has Dhruva only on a tablet gets no AI in this stage.
- The project runs no server, no relay and no accounts. Tailscale or the VPN is
  the person's own, under its own terms.

## 8. With no internet

| | At sea with no signal |
|---|---|
| Charts, alarms, MOB, following, drafts | Work as always |
| Dhruva's MCP server and all tools, on the same computer | Work |
| An AI app with a local model | Works |
| An AI app with an online model, or a phone ashore | Can't answer. Dhruva is not affected. |

## 9. Parts

Each part is usable alone, with its own plan and PR. Stage 5 and the 1.0 release
come first. The server runs on Linux in every part.

| Part | What |
|---|---|
| **1. The gate, reading and checking** | The gate and Settings › Connected apps, the MCP server, the socket (for letting an app in), the tool desk, charts, pictures, tides, saved routes and marks, `check_route`, `route_times`. Works with Dhruva closed once an app is let in. Phones through ways A and C |
| **2. With Dhruva open** | Over the socket: position, alarm state, weather. The three drafts, `my_drafts`, drafts that wait for Dhruva, the check on every AI route |
| **3. Over a VPN** | Trial, `dhruvad serve`, keys for other devices, security review |
| **4. Full engine without a screen** | Owner lock, plugins in the MCP server, plugin API 1.1, weather and weather routing as tools |

Parts 1 and 2 don't wait for the VPN part.

**Before it ships:** `docs/privacy.md` says "Your location is never sent anywhere".
Dhruva still sends nothing itself, but an AI app allowed to read may. The page must
say so in the same PR as part 1, which can already give out saved routes and
tracks.

> **Built differently, 2026-12-28.** Calls made while building, for Sunay to
> look at.
>
> - No owner lock in part 4. The copy meets its aim, that Dhruva always starts
>   and restores its watch, with nothing to lock.
> - Plugin tools come through three fixed MCP tools, not one each (§6), so the
>   AI needs one more call to find them.
> - A plugin that can read the position or routes needs the app to have that
>   too (§6 says only "Per plugin").
> - The interface loses `output-schema` and gains `ask-person`, so a person
>   reads the plugin's words about a download, not the AI's.
> - A fourth kind of draft, a plugin's download, such as weather.

## 10. Approaches

| Question | Options | Choice |
|---|---|---|
| Who has the chat | (a) Dhruva. (b) The person's own AI app | **b.** The user's decision. It also drops keys, model choice and calls to AI services. |
| Who is let in | (a) A page in Dhruva. (b) Options where the AI app is connected | **a,** kept to one small page. (b) has no person's yes, no list and no way to cut an app off. |
| No screen | (a) Refuse. (b) Read the saved files. (c) Run a full engine | **b, then c in part 4.** (a) is not headless. (c) first would bring the two-engine risk before anything is useful. |
| Where MCP runs | (a) Inside the app. (b) In the MCP server | **b.** (a) puts the MCP library and an async runtime beside the alarms. |
| MCP code | (a) Write our own. (b) `rmcp`, the official Rust library | **b.** Many apps still use the older handshake, and it handles old and new. It is Apache-2.0. |
| From a phone | (a) A public address. (b) A VPN. (c) Through an AI app on the computer | **c, then b.** The user ruled out (a), though it is the only way the Claude app could call Dhruva by itself. |
| Yes to a draft | (a) In Dhruva. (b) Also in the AI app | **a.** See §1. |

## 11. What was checked, 2026-12-28

- **MCP** is at version 2026-07-28, which dropped the opening handshake
  ([changes](https://modelcontextprotocol.io/specification/2026-07-28/changelog)).
  A server can serve old and new apps together
  ([versioning](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning)).
- **Few apps are confirmed on the new version**
  ([list](https://mcpstepbystep.com/learn/mcp-client-support/), not official).
- **`rmcp`** is at 3.17.0, Apache-2.0 ([crate](https://crates.io/crates/rmcp)),
  and says it supports both
  ([README](https://github.com/modelcontextprotocol/rust-sdk)).
- **Claude** connects to custom servers "from Anthropic's cloud infrastructure,
  rather than from your local device", and this is "true across every Claude
  client, including claude.ai, Claude Desktop, Cowork, and the mobile apps". The
  server must be "reachable over the public internet". Claude Desktop can also
  start local ones
  ([help](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp)).
  Anthropic's private tunnels are for Enterprise plans
  ([docs](https://claude.com/docs/connectors/mcp-tunnels/overview)).
- **Claude Code Remote Control** keeps the session on the computer, with its MCP
  servers available, opens no ports, and stores the chat on Anthropic's servers
  ([docs](https://code.claude.com/docs/en/remote-control)). Not tried with Dhruva.
- **ChatGPT** connects only to remote servers or through OpenAI's tunnel, and
  custom ones are web only
  ([help](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt)).
- **Rikka** on Android reaches servers "on the same local network" or through a
  VPN on the phone, and can send a key with each call
  ([docs](https://docs.rikka-ai.com/extensions/mcp)). **Kelivo** runs on Android
  and speaks MCP over HTTP ([README](https://github.com/Chevey339/kelivo)).
  Neither was tried.
- **Tailscale Funnel** makes an address public
  ([docs](https://tailscale.com/docs/features/tailscale-funnel)).
- **In our code:** the main data file is in WAL mode, which allows readers beside
  a writer. The saved chart list can be opened without a scan
  (`Catalog::from_saved_list`). The forecast store is emptied when the engine
  starts, and the weather plugin publishes its forecasts again. Reading beside a
  running app was not tried.

Not checked: how well any model uses these tools or picks route points. Part 1
should try a few, including a small local one. If part 2 shows AI routes are
poor, they wait for weather routing in part 4.

## 12. Tests that must exist

- The safety files never mention the AI crates (extends
  `no_network_in_safety.rs`).
- With an AI app that hangs, floods or sends nonsense, an anchor alarm, a MOB and
  route following still work on time.
- The MCP server reading while Dhruva starts: no delay to the start, the alarms or
  a restored anchor watch. Killed halfway through a read: nothing is damaged.
- The MCP server changes no file in Dhruva's data folder (SQLite's two helper
  files aside, §5) and never opens the safety file.
- Dhruva opening or closing halfway through a call; an older app.
- The gate: shut, open, timed out, refused, wrong code, a key from a removed app,
  a made-up key, a flood of requests, and the list missing or damaged. Each gives
  nothing.
- Over a VPN: no key, a wrong key, a key not yet allowed, many wrong keys, a web
  page calling the address, the VPN dropping, and a Wi-Fi or public address, which
  the server must refuse to use.
- Removing an app halfway through a call, with Dhruva open and closed.
- Every tool, called by an app not allowed it, gives nothing away. This includes
  the position inside chart pictures, alarm state and weather along a route.
- No tool reaches anything on the "no tool" list in §3.
- A waiting draft that is damaged, huge, too old or changed by hand: refused by
  name, and Dhruva still starts.
- `propose_follow`: Dhruva closed, too old, route edited, route deleted, a route
  already being followed, a route started meanwhile, MOB active.
- An AI route across land, or one Dhruva could not check, always shows a warning
  on the draft, in both sizes and in Day, Dusk and Night.
- Part 4: the app starts while the MCP server holds the lock, or after the MCP
  server was killed. Dhruva starts and restores its anchor watch every time. The
  MCP server never arms or restores one.

> **Built differently, 2026-12-28.** Calls made while building, for Sunay to
> look at.
>
> - Part 4 has no lock to test. `crates/dhruvad/tests/beside_dhruva.rs` starts
>   Dhruva with a watch armed while the server copies and runs, and after it was
>   killed while copying, compiling and running.

## 13. My calls, change any of them

The 15 minutes for a follow draft; drafts wait for Dhruva to open; 50 look-ups
kept; two tool calls at once; the gate stays open 10 minutes; 20 wrong keys a
minute; only new routes, never edits; a route draft over land warns and is not
refused.

**What this replaces:** `CLAUDE.md`, where it says the assistant
speaks the OpenAI-compatible API (MCP alone keeps Dhruva free of one vendor);
main design goal 5 (the built-in assistant), §7.1 and §8 stage 6, where goal 6
(no screen) loses its alarms for now; plugin design §7.3 (an AI may run
`reads` and `computes` commands without asking), §9.5 and §12 (the arm-anchor
draft for AI) and §18. Those get a note pointing here, as do the comments in
`drafts.rs` when part 2 is built.

**Left to the plans:** crate names, tool schemas, the socket's messages, limits on
answer size, how the MCP server is packaged.

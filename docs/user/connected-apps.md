<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Connected apps: letting an AI app in

On a Linux computer, an AI app can ask Dhruva about your charts, tides,
weather and routes, and propose routes and marks. It does this through Dhruva's MCP server, a small program
called `dhruvad` that comes with Dhruva (`lib/dhruvad` in the Dhruva
folder). The AI app has to support MCP. Android has no such thing.

No AI app gets anything until you say yes in Dhruva. Nothing in Dhruva
needs an AI app: alarms, the chart and route following work without one.

## Let an app in

1. In Dhruva, open **Menu › Settings › Connected apps** and tap **Connect
   an AI app**.
2. Give the app a name. **Use one name for each AI app.** The name is how
   Dhruva tells them apart.
3. Tap **Copy**, and add the line to the AI app's own MCP settings. The
   line gives no access by itself.
4. Ask the AI app something about your charts. It answers with a code:
   "Check that Dhruva shows 4827".
5. In Dhruva, check that the code is the same. Choose what the app may
   use, then tap **Allow** or **Refuse**. If the code is different, refuse.
6. Ask again in the AI app.

Keep the page open while you do this. Connecting closes after 10 minutes,
and also when you leave the page, when something covers it, or when an
alarm or man overboard screen comes up. Tap **Connect an AI app** again.

After one yes the app works without asking again, also while Dhruva is
closed. The same app open twice (two terminals with the same name) needs
only one yes.

If the AI app answers "Not connected. In Dhruva, open Settings › Connected
apps.", it has not been let in. Do the steps above.

### Adding the line in the AI app

In Claude Code, put `claude mcp add dhruva -- ` in front of the line
Dhruva shows. For example:

```
claude mcp add dhruva -- <path>/dhruvad mcp --name "Claude Code"
```

Many other apps take a settings file like this:

```json
{
  "mcpServers": {
    "dhruva": {
      "command": "<path>/dhruvad",
      "args": ["mcp", "--name", "My AI app"]
    }
  }
}
```

`<path>` is the folder in the line Dhruva shows. See your AI app's help
for where its settings are.

## What each switch gives

| | The app can read | At first |
|---|---|---|
| Charts and tides | Depths and dangers around a point, pictures of the chart, tide stations, tides and currents, route checks, distances and times, downloaded weather. It can also propose a route or marks. | On for every let-in app |
| **Routes and marks** | Your saved routes and marks. They can show where the boat has been. It can also propose following a saved route. | Off |
| **Boat position and tracks** | Your saved tracks, which are past positions, and the one being recorded: its last point is about where the boat is now. While Dhruva is open, also the live position, progress along a followed route, the anchor watch and man overboard. | Off |

No app can arm, move, silence or turn off the anchor watch, mark or clear a
man overboard, stop following, delete anything, change settings or approve
its own proposal. There is no switch for these.

## When Dhruva is closed

The live position, the alarm state, downloaded weather and proposals to
follow a route need Dhruva open on this computer. With Dhruva closed, the
answer about alarms is "can't tell". That never means all is well.

**An AI app is no anchor watch.** Asking it gives one look at one moment. It
wakes nobody. Use the [anchor watch](anchor-watch.md) and look at Dhruva.

## Proposals

An AI app can only propose. What it proposes is a draft, and nothing is
saved or started until a person approves it in Dhruva.

- A draft shows in a strip over the chart: "AI app “name” proposes: …". Tap
  it to see it drawn on the chart, then tap **Approve** or **Dismiss**.
- Read the warning. Dhruva checks every proposed route against its charts
  and says what is wrong: land, shallow water, no depths, or not checked
  yet. It warns and does not refuse, so you decide.
- A route or marks proposed while Dhruva is closed waits and shows when
  Dhruva next opens. It lasts **24 hours** from when it was made.
- A proposal to follow a saved route lasts **15 minutes** and needs Dhruva
  open. It is refused while a route is being followed: stop following
  yourself first. It can't be approved while a man overboard is active. The
  way from the boat to the first point is not checked.
- Each app can have 20 proposals waiting.
- Removing the app drops its proposals.
- If Dhruva is open twice, only the first window answers AI apps and shows
  their proposals.

Depths are chart depths. The tide is not added. A part of a route with no
chart depths is "unknown", not "clear". Check what the AI app tells you on
the chart. Dhruva is not for primary navigation.

## The first question

The first question on a large chart set takes a while: Dhruva's MCP server
prepares the charts for itself. It says "Still preparing the charts. Ask
again in a minute." and carries on. It needs disk space like Dhruva's own
prepared charts, and some to spare, in `~/.local/share/dhruvad`. It can
prepare charts for two AI apps at the same time, not more.

After an update of Dhruva, you may be told "Open Dhruva once, then ask
again."

## Change or remove

Settings › Connected apps lists each app, what it may use and when it was
last used. Change the switches there, or tap **Remove**. Both work from the
app's next question.

If Dhruva's list of connected apps is damaged, nobody is let in.

## See what was looked up

```
<path>/dhruvad log
```

It lists each app with its last 50 look-ups: the tool, the time and
whether it was allowed. No position and no question is kept.

## What this can't stop

This keeps honest apps to what you allowed. It is **not** protection from
a harmful program.

| It stops | It can't stop |
|---|---|
| An AI app nobody let in | A harmful program running as the same computer user. It can read Dhruva's files without asking, copy an app's key, or change the list itself. |
| A let-in app asking for more than you allowed | An AI app that may run commands or edit files on the computer, if it goes around the gate the same way |
| Other users of the computer | An AI app that controls the mouse and screen. It could tap **Allow** itself. |
| An AI app changing anything in Dhruva through these tools without a person's yes | What an AI app does with data after it was allowed to read it |

**Don't let an AI app both control the screen and use Dhruva.**

An AI app may send what it reads to its own service. Text in chart notes
and imported files can try to trick an AI app, which is one more reason to
leave the switches off unless you need them.

## From a phone

The Claude and ChatGPT phone apps can't reach Dhruva's MCP server by
themselves. These two ways work, with the computer on:

- **Claude Code on the computer, driven from the Claude app** (Remote
  Control). Claude Code uses Dhruva's MCP server on the computer. The
  computer needs internet and Claude Code running, and you need a paid
  Claude plan. Anthropic sees the answers and stores the chat. Claude Code
  can run commands on the computer, so its own permission questions matter
  as much as this gate.
- **An AI app in a terminal.** Log in to the computer from the phone with
  SSH over your own VPN, and use an AI app there.

Either way you get what is saved on that computer only, not what is on
your phone. Neither opens Dhruva's MCP server to the internet.

## A computer without Dhruva

On a computer where Dhruva was never set up, such as a server, there is no
screen to say yes on. Unpack Dhruva there and use `lib/dhruvad`.

1. Add the line to the AI app, and name your chart and tide folders:

   ```
   <path>/dhruvad mcp --name "My AI app" --charts <chart folder> --tides <tide folder>
   ```

2. In a terminal, as the same user, say yes with the same name:

   ```
   <path>/dhruvad allow --name "My AI app"
   ```

   It shows a code and asks. Type `y`.

To take access away, delete `~/.local/share/dhruvad/connected_apps.json`.
This removes every app. Where Dhruva is set up, `dhruvad allow` is refused:
use the Connected apps page.

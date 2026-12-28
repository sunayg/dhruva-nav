<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Does the plugin API need a change for AI before 1.0?

Date: 2026-12-28. Status: **approved by the user, 2026-12-28:
1.0 is frozen without a change for AI.** The interface in §3 A is a sketch for
1.1, not approved in detail.
Extends `2026-12-21-plugin-system-design.md` ("base" here).

## 1. The answer

**No. Freeze 1.0 as it is.** Stage 6 can add what it needs in 1.1, as a new
optional interface. Plugins made for 1.0 keep working.

The first look said the opposite: add two fields to `command-info` now. A
closer look found that those fields would not be enough, and that the 1.1
way does the job better.

## 2. What is missing

Base §18 says an AI can use plugin commands "with their typed arguments,
descriptions and effect class". The API as built falls short:

| Gap | Example |
|---|---|
| A command has no description and no list of arguments | Routing's `compute` takes one text argument, `spec`. Nothing says what goes in it. |
| A job's answer is made for the app, not for an AI | Weather's jobs answer with one short line for the job chip. |
| A plugin can't tell who started a job | Routing's `compute` clears the person's last route from the chart and panel. An AI run would do that too. |
| The effect class is not a safe filter | Weather's `delete-dataset` is marked `computes`. Base §7.3 lets an AI run `computes` without asking, so it could delete a saved forecast. |

Adding fields to `command-info` fixes only the first.

None of this matters in 1.0. Nothing reads the effect class today, and no AI
can reach a command until stage 6 is built.

## 3. The two ways

**A. Leave 1.0 alone and add an interface in 1.1 (recommended).** A plugin
that wants to serve an AI exports it. A sketch, to be settled by building it:

```wit
/// Optional. Found by name when the plugin loads, as `time-guest` is.
interface assistant-guest {
    record tool {
        name: string,
        /// What it does and when to use it, for the AI.
        description: string,
        /// JSON Schema of the arguments.
        input-schema: string,
        /// JSON Schema of the answer, if it has a fixed shape.
        output-schema: option<string>,
        is-job: bool,
        /// It uses the network, so a person is asked first.
        uses-network: bool,
    }
    tools: func() -> list<tool>;
    /// `args` and the answer are JSON. The person's own panel, result and
    /// layers are left alone.
    run-tool: func(job: u64, name: string, args: string) -> result<string, string>;
}
```

- It closes all four gaps. A separate way in means the plugin knows an AI is
  asking.
- Only plugins that export it are open to an AI. No command of a 1.0 plugin
  ever is, whatever its effect class says. This replaces the rule in base §7.3.
- It is built and tried with a real AI before its shape is fixed.

**B. Add to `command-info` now.**

```wit
record command-info {
    name: string,
    title: string,
    effect: effect-class,
    is-job: bool,
    takes-position: bool,
    /// None: never offered to an AI.
    assistant: option<command-help>,
}
record command-help {
    description: string,
    /// JSON Schema of the arguments.
    args-schema: string,
}
```

- One list of commands instead of two.
- It leaves the other three gaps, so 1.1 would need an interface anyway.
- It freezes a shape nobody has used.
- It needs a protocol bump, and both plugins checked again, before 1.0.

## 4. What each plugin would fill in

| | A, in stage 6 | B, before 1.0 |
|---|---|---|
| **Routing** | `plan_route`: start, end, departure, via points and depth limit in; route points with times, distance and warnings out. The boat defaults to the one chosen in the panel. | `compute`: a schema for `spec`. `status`: none. |
| **Weather** | `list_forecasts`, and `download_forecast` (asks a person first). No delete, no file picking. | `download`: model, area, days. `open-file` and `delete-dataset`: none. |

## 5. If we leave it until after 1.0

- **Old plugins keep working.** A test with the Wasmtime version Dhruva uses
  (48.0.12) loaded a component built for `@1.0.0` into a host offering
  `@1.1.0`. Its imports and exports were both found, and a function the host
  had added did no harm. A host at `@2.0.0` refused it, as it should. The test
  used a small hand-written component, not a real Dhruva plugin.
- The two plugins need a new build to serve an AI. They need new code for that
  either way.
- `time-guest` is already an optional interface of this kind.
- **What we give up:** a plugin's jobs and its AI tools are two lists.

## 6. The rest of the frozen API, checked for stage 6

Every interface was read for anything stage 6 needs that could not be added
later. Nothing was found.

| Part | Stage 6 need | Change before 1.0? |
|---|---|---|
| `run-command`, `run-job` | Arguments, answer, who asked | No, §3 A |
| `jobs` | Progress and cancel for an AI's job | No, they work by job id |
| `drafts`, `route-drafts` | AI drafts in the same queue | No, the engine makes them |
| `drafts-later` | Activate a route, arm the anchor | No, marked unstable and not in the plugin world |
| `fields` | "Wind along this route" | No, the engine reads its own store |
| `ui` | Panels read as text | No, the engine holds the tree |
| `chart-query` | Depth and land checks | No, the engine runs it |
| Events | Tell a plugin about AI use | No, not needed |
| Permissions | One for AI | No, a plugin never calls an AI |
| Settings | An AI proposing a change | No, it goes through the engine |

# How long will a sailor wait for a weather route?

Research notes for routing design §7.2. Written 2026-12-23. Read only:
no repo file was changed.

## Short answer

- The 0.1 s / 1 s / 10 s rules are about keeping attention on a dialogue.
  They do not say how long people wait for a planning job. Nielsen himself
  says that past 10 s users turn to other tasks, so a long job must show
  progress, an estimate and a way to stop.
- With visible progress, people in studies wait several times longer than
  without it: about 3× in the study Nielsen cites, and about 38 s against a
  few seconds in Nah 2004. When a partial result appears and keeps growing,
  ratings stay "good" up to about 39 s.
- No study measures minute-long waits for a high-value planning task. For
  that range the best evidence is what sailors put up with today: "never
  more than a minute" (qtVlm) and "a few minutes, not unusable"
  (Expedition, on a weak laptop).
- The sailor complaints we found are about runs that **look stuck or will
  not stop**, not about runs that are slow. So live feedback and a Cancel
  that works matter more than the total seconds. This agrees with the
  user's view.
- Proposed targets (below) are set by route class. Each class has four
  numbers: time to first sign of work, time to first isochrone, longest
  gap between visible changes, and total time.

## 1. Waiting research

| Finding | Source |
|---|---|
| 10 s is about the limit for keeping attention on the dialogue. Past 10 s users want to do other things, so the system should show when it expects to finish. Waits over 10 s need a percent-done indicator and a clear way to interrupt. | [Nielsen, Response times: the 3 important limits](https://www.nngroup.com/articles/response-times-3-important-limits/) |
| A percent-done indicator reassures the user that the system has not crashed, shows how long the wait may be, and gives them something to look at. Feedback matters most when times vary widely. | same |
| Use a looping indicator for about 2–10 s and percent-done from 10 s. Give a time estimate past 10 s; an overestimate is safer than an underestimate. People shown a progress indicator were willing to wait about 3× longer than those shown none. | [Nielsen, Progress indicators make a slow system less insufferable](https://www.nngroup.com/articles/progress-indicators/) |
| Past about 10 s, attention runs out. Simple tasks should take about a minute. (This is about website visits, not compute jobs.) | [Nielsen, Powers of 10](https://www.nngroup.com/articles/powers-of-10-time-scales-in-ux/) |
| Myers 1985 (CHI): in a study of 48 people, about 86% preferred the system with a percent-done indicator, especially for long tasks. An inaccurate indicator was still better than none. The study found no significant effect on task performance. | [Myers 1985 (PDF)](https://www.cs.cmu.edu/~bam/papers/percentdoneCHI85.pdf); [CMU HCII news](https://hcii.cmu.edu/news/nyt-highlights-myers-role-popularizing-progress-bars) |
| Harrison et al. 2007 (UIST): **pauses near the end** make a wait feel longest. Progress that speeds up toward the end feels fastest. Users put up with stalls most easily at the start, so slow or uncertain stages should run first. The bars they tested ran only 5.5 s, and the authors leave longer jobs to future work. | [Harrison, Amento, Kuznetsov, Bell 2007 (PDF)](https://www.chrisharrison.net/projects/progressbars/ProgBarHarrison.pdf) |
| Nah 2004: without feedback, tolerance on a link that does not load peaks at a few seconds. Secondary summaries disagree on the figure, 5–8 s or 2–4 s. With a progress-style indicator the average rises to about **38 s**, and tolerance falls on repeat attempts. I read secondary summaries only, because the full text did not download. | [Nah 2004, Behaviour & IT 23(3)](https://ink.library.smu.edu.sg/sis_research/9983); [summary](https://websiteoptimization.com/?p=2605) |
| Willingness to wait depends on how complex the user thinks the request is. If users believe the task is quick and easy for the computer, they accept only short waits. Bouch et al.: with **incremental display** (part of the result first, then more), waits up to 39 s were rated good and waits over 56 s poor. Galletta 2004 found that complex tasks allowed longer waits. | [Human Factors Intl., response times](https://www.humanfactors.com/newsletters/response_times.asp); [Galletta et al. 2004](https://d-scholarship.pitt.edu/13919/) |
| A partial result that keeps growing beats a blank wait: in analysis tasks, progressive display came close to an instant result, while blocking display (nothing until done, at 6 s or 12 s delays) did worst. | [Zgraggen et al. 2017, IEEE TVCG](https://hal.archives-ouvertes.fr/hal-01377896) |
| Analysts working with incremental displays explored large data faster. | [Fisher et al. 2012, CHI](https://www.microsoft.com/en-us/research/publication/trust-me-im-partially-right-incremental-visualization-lets-analysts-explore-large-datasets-faster/) |
| On Android, a UI thread that does not respond to input for **5 s** raises the "App isn't responding" dialog. This is where an app looks frozen to the system, and so to the user. | [Android ANR docs](https://developer.android.com/topic/performance/vitals/anr) |

**How far the evidence reaches:** the lab data stops at about 40–60 s and
mostly comes from web page loads. A route is something the user asked for
and values, so the waits it earns should be longer (HFI, Galletta). How
much longer is not measured anywhere I found. Every minute-scale number
below is a guess, anchored on today's sailing tools.

## 2. What sailors meet today

| Tool | What we know | Source |
|---|---|---|
| OpenCPN weather_routing_pi | It draws isochrones as it computes, and the state reads Complete or Fail. Users report runs that **freeze and cannot be stopped**: "Stop" and "Reset All" do not work and OpenCPN has to be killed from Task Manager. The maintainer quotes a user who stopped using WR because of this. Other reports: freezes and hang-ups with short time steps; a window showing "Not Responding" for minutes; Atlantic routes that fail on memory. | [manual](https://opencpn-manuals.github.io/main/weather_routing/index.html); [#483](https://github.com/rgleason/weather_routing_pi/issues/483); [#506](https://github.com/rgleason/weather_routing_pi/issues/506); [#608](https://github.com/rgleason/weather_routing_pi/issues/608); [#666](https://github.com/rgleason/weather_routing_pi/issues/666); [Cruisers Forum](https://www.cruisersforum.com/forums/f134/weather-routing-100060-140.html) |
| qtVlm | On 2017 i7 laptops, users report "I haven't seen any (routing) calculation that takes more than a minute"; normal accuracy takes seconds and "best accuracy" a few minutes. The developer says to lower accuracy on a small phone to save time and battery. | [SailOnline qtVlm thread p.14](https://sailonline.org/board/thread/14339/qtvlm-thread/?page=14) |
| Expedition | High-resolution isochrone routing on a quad-core Atom with 4 GB: "a few minutes and no where near so slow to be unusable". The developer says 16 GB and "the faster the better". | [Expedition forum](https://expedition.boardhost.com/viewtopic.php?id=1760) |
| PredictWind | Routes are computed on their servers, which sends the expectation of "seconds". It returns 8 routes, one per weather model. I found no measured times. | [PredictWind weather routing](https://www.predictwind.com/weather-routing) |
| LuckGrib, Squid | No published compute times found. LuckGrib says ocean passages need 150–200 isochrone steps. | [LuckGrib deep dive](https://routing.luckgrib.com/intro/isochrones/deep.html) |

What this means for Dhruva: sailors already accept seconds to a minute on a
laptop for a passage, and minutes for "best" settings. What makes them give
up on a tool is a run that looks hung or cannot be stopped. Sailors also
run a route several times, with other departure times, models and
settings, and Nah found that patience drops on repeat attempts. So short
and day routes should be quick.

## 3. Proposed §7.2 targets

### What "size" means

Distance alone does not predict run time. Close to the coast the land and
depth checks cost the most (§6.2, §7.3): the 40 nm coastal laptop run
(2.1 s) is slower than the 1,500 nm ocean run (1.9 s). The classes below
are named by trip type, and the spike must measure each one **with ENCs
loaded**, in water with islands and a busy coast.

### Rules for every class (feedback first)

| Rule | Number | Why | Source | Kind |
|---|---|---|---|---|
| The panel shows a stage line ("Loading weather…", "Checking coast…") after Start | ≤ 1 s | It counts as an answer only within 1 s. Weather loading and the land mask run before any isochrone exists. | Nielsen 1 s limit | sourced |
| The UI thread never blocks | always < 5 s, aim < 0.1 s | At 5 s Android raises the "not responding" dialog | Android ANR | sourced |
| Something visibly changes (isochrone, progress text or step counter) | at least every 2 s | 2 s is where Nielsen moves from "busy" to "show progress". Nah's tolerance without feedback is a few seconds. | Nielsen; Nah | guess, anchored |
| A step that can run longer than 2 s reports progress **inside the step** (for example "Checking coast 3/8") | — | Coastal arrivals are the slowest steps, and they come at the end, where Harrison finds stalls hurt most | Harrison 2007 | sourced direction |
| Show an estimate of the time left once a run is expected to pass 10 s, from the rate after the first few steps. Pad it, never promise short. | from 10 s | Nielsen: give an estimate past 10 s and overestimate. Myers: a rough estimate beats none. | Nielsen; Myers | sourced |
| Cancel acts | ≤ 1 s | Already in §7.4; the OpenCPN reports show a Stop that does not work is what drives users away | WR #483/#506 | sourced |

### Per class, on the reference tablet

"Target" is what the spike should meet. "Review" means the design comes
back if the spike misses it, in place of today's "2× over" rule. The
extrapolation is laptop time × 6–12 (§7.1).

| Class | Example | First isochrone | Longest gap | Total: target | Total: review | Today's code, extrapolated | Kind |
|---|---|---|---|---|---|---|---|
| Short hop | < 20 nm, a few hours | ≤ 2 s | 2 s | ≤ 10 s | 20 s | not measured; likely under coastal | guess, anchored |
| Coastal day | 20–80 nm, one day, coast and islands | ≤ 3 s | 2 s | ≤ 30 s | 60 s | 40 nm: 13–25 s, likely passes | guess, anchored |
| Passage | 80–500 nm, 1–4 days | ≤ 5 s | 2 s | ≤ 60 s | 2 min | 300 nm: up to 48 s, likely passes | guess |
| Ocean | > 500 nm, up to 2 weeks | ≤ 5 s | 2 s | ≤ 90 s | 3 min | 1,500 nm: 11–23 s, passes | guess |

Reasons, row by row:

- **Short hop, 10 s.** A short trip looks like an easy request, so users
  accept only a short wait (HFI on perceived complexity). It sits at
  Nielsen's 10 s attention limit, and the user will run it again and again
  (Nah on repeats). Guess, anchored.
- **Coastal day, 30 s, review at 60 s.** Nah: about 38 s with feedback.
  Bouch: incremental display rated good up to 39 s and poor past 56 s.
  The isochrones on the chart are exactly that kind of growing partial
  result. Guess, anchored on lab numbers.
- **Passage, 60 s, review at 2 min.** Laptop users of qtVlm report that
  routing never takes over a minute, and that sets what sailors expect. A
  planning job like this earns more patience than a web page (Galletta,
  HFI). Guess.
- **Ocean, 90 s, review at 3 min.** Expedition users call "a few minutes"
  usable on weak hardware, and an ocean plan is rare and valuable. The
  limit is tighter than today's 5 min for one reason: Nielsen says users
  turn to other tasks past 10 s, and on Android 14+ leaving the app
  freezes the run about 10 s later (§7.4, R2 §5). Until G19 (background
  notification), the longer a run takes, the more likely it is lost, not
  merely slow. Guess.
- **First isochrone.** Before it appears, the user sees only a spinner and
  stage text, which is the no-feedback case where Nah finds patience runs
  out after a few seconds. Ocean and passage runs load more weather, so
  they get up to 5 s. Guess, anchored on Nah and Nielsen.
- **Longest gap, 2 s in every class.** The gap is about looking alive, and
  that does not depend on route size. Guess, anchored.

### Notes for whoever edits §7.2–7.4

- §7.4 already streams isochrones (at most once a second), shows "Wed
  14:00, 182 nm to go" and has Cancel. It has **no time estimate** and no
  stage text before the first isochrone. Both are recommended above.
- Harrison suggests running uncertain work first: build the land mask and
  load the weather before step 1, rather than meeting the coast as a slow
  final step.
- Memory targets in §7.2 are unchanged by this research.
- All the lab evidence stops near one minute. The passage and ocean totals
  rest on tool anecdotes and the Android background limit. Revisit them
  after real use, for example by logging how often users cancel and at
  what elapsed time.

// SPDX-License-Identifier: GPL-3.0-or-later

/// The two plugin panels of stage 5, weather and weather routing, played in
/// Dart and shown by the app's real plugin panel code. Their specs are the
/// HTML prototypes of 2026-12-28 (weather part C, routing part B).
library;

import 'package:dhruva/engine/engine_api.dart';
import 'package:material_ui/material_ui.dart';
import 'package:widgetbook/widgetbook.dart';

import 'routing_sim.dart';
import 'script.dart';
import 'use_cases.dart';
import 'weather_sim.dart';
import 'world.dart';

typedef _Step = ScriptStep Function(World w);

const _wx = 'org.dhruvanav.weather';
const _wr = 'org.dhruvanav.routing';

Future<void> _wait(int ms) => Future<void>.delayed(Duration(milliseconds: ms));

/// Menu, then the plugin's row: the panel opens beside the chart on a
/// laptop, as a sheet on a phone.
_Step _open(int s, String plugin, String what) =>
    (w) => ScriptStep(Duration(seconds: s), 'Crew opens Menu, then $what.', (
      d,
    ) async {
      await d.press(const Key('menuButton'));
      await _wait(700);
      await d.scrollAndPress(Key('menuExtra_$plugin/main'));
    });

/// The person acts on a panel node (a choice, a slider, a position): sent
/// as the app sends it.
Future<void> _ui(World w, String plugin, String node, UiActionDto a) =>
    w.api.pluginUi(plugin, 'main', node, a);

_Step _say(int s, String label) =>
    (w) => ScriptStep(Duration(seconds: s), label, (_) {});

_Step _tap(int s, String label, String button) =>
    (w) => ScriptStep(Duration(seconds: s), label, (d) => d.pressText(button));

// ---- weather ----

final _wxDownload = <_Step>[
  _say(1, 'A route is active, so the area is already around it.'),
  _open(2, _wx, 'Weather'),
  _tap(5, 'GFS, 3 days, about 6.6 MB: crew taps Download.', 'Download'),
  _say(8, 'NOAA counts the steps; Cancel works all the time.'),
  _say(12, 'Done: the new forecast is on the chart and in the list.'),
  (w) => ScriptStep(
    const Duration(seconds: 15),
    'Crew taps Open GRIB file… (a club file with bad messages).',
    (d) {
      w.weather?.file = GribFile.mixed;
      return d.pressText('Open GRIB file…');
    },
  ),
  _say(18, 'What could not be read is named; the rest is shown.'),
];

final _wxServerFails = <_Step>[
  (w) => ScriptStep(
    const Duration(seconds: 1),
    'grib.bosun.io will not answer this time.',
    (_) => w.weather?.server = ServerAnswer.down,
  ),
  _open(2, _wx, 'Weather'),
  (w) => ScriptStep(
    const Duration(seconds: 5),
    'Crew picks DWD ICON 0.25° (community server).',
    (_) => _ui(
      w,
      _wx,
      'model',
      const UiActionDto(kind: UiActionKind.setChoice, index: 2),
    ),
  ),
  _tap(7, 'Crew taps Download.', 'Download'),
  _say(9, 'No answer: the forecast on the chart stays; GFS is one tap away.'),
  (w) => ScriptStep(
    const Duration(seconds: 12),
    'Crew taps Get GFS from NOAA instead, then Download.',
    (d) async {
      w.weather?.server = ServerAnswer.works;
      await d.pressText('Get GFS from NOAA instead');
      await _wait(800);
      await d.pressText('Download');
    },
  ),
  _say(18, 'GFS downloads from NOAA.'),
];

final _wxBigCancel = <_Step>[
  _open(1, _wx, 'Weather'),
  (w) => ScriptStep(
    const Duration(seconds: 4),
    'Crew sets 7 days: about 15 MB.',
    (_) => _ui(
      w,
      _wx,
      'days',
      const UiActionDto(kind: UiActionKind.setNumber, number: 7),
    ),
  ),
  _tap(
    6,
    'Download: over 10 MB, so it asks once more, in the panel.',
    'Download',
  ),
  _tap(9, 'Crew taps Download 15.4 MB.', 'Download 15.4 MB'),
  _tap(12, 'Crew taps Cancel halfway: the steps so far are kept.', 'Cancel'),
  _tap(15, 'Crew taps Resume: it goes on from there.', 'Resume'),
  _say(20, 'Done.'),
];

final _wxProblems = <_Step>[
  (w) => ScriptStep(
    const Duration(seconds: 1),
    'NOAA will ask us to slow down (429).',
    (_) => w.weather?.server = ServerAnswer.slowDown,
  ),
  _open(2, _wx, 'Weather'),
  _tap(5, 'Crew taps Download.', 'Download'),
  _say(9, '429: it stops, names the source, and does not retry.'),
  (w) => ScriptStep(
    const Duration(seconds: 12),
    'Now the storage is full. Crew taps Download again.',
    (d) {
      w.weather?.server = ServerAnswer.noRoom;
      return d.pressText('Download');
    },
  ),
  _say(16, 'No room: it says to delete a saved forecast.'),
  _tap(19, 'Crew taps Delete on a saved forecast: asked in place.', 'Delete'),
  _tap(22, 'Crew taps Delete again to confirm.', 'Delete'),
];

// ---- routing ----

LatLonDto _harbour(World w) =>
    LatLonDto(lat: w.boat.lat + 0.478, lon: w.boat.lon + 0.66);

final _wrSave = <_Step>[
  (w) => ScriptStep(
    const Duration(seconds: 1),
    'A short run (8 s) for the demo.',
    (_) => w.routing?.runTakes = const Duration(seconds: 8),
  ),
  _open(2, _wr, 'Weather routing'),
  _say(5, 'Compute waits for a destination; the reason is under it.'),
  (w) => ScriptStep(
    const Duration(seconds: 7),
    'Crew sets To: Harbour Bay.',
    (_) => _ui(
      w,
      _wr,
      'to',
      UiActionDto(kind: UiActionKind.setPosition, at: _harbour(w)),
    ),
  ),
  _tap(9, 'Crew taps Compute.', 'Compute'),
  _say(11, 'Loading weather, checking charts, then isochrones.'),
  _say(19, 'Arrive Wed 13:28. The legs table is below.'),
  _tap(
    21,
    'Crew taps Save as route: a draft, not a route yet.',
    'Save as route',
  ),
  _say(23, 'The app\'s drafts strip shows it; approve there to keep it.'),
];

final _wrCancel = <_Step>[
  _open(1, _wr, 'Weather routing'),
  (w) => ScriptStep(
    const Duration(seconds: 4),
    'Crew sets To: Harbour Bay and taps Compute.',
    (d) async {
      await _ui(
        w,
        _wr,
        'to',
        UiActionDto(kind: UiActionKind.setPosition, at: _harbour(w)),
      );
      await _wait(600);
      await d.pressText('Compute');
    },
  ),
  _say(9, 'It says the time left once the run passes 10 s.'),
  _tap(12, 'Crew taps Cancel.', 'Cancel'),
  _say(14, 'Cancelled: Compute again or Clear.'),
];

final _wrBlocked = <_Step>[
  (w) => ScriptStep(
    const Duration(seconds: 1),
    'Case: no way through (8 s run).',
    (_) => w.routing
      ?..kase = RouteCase.blocked
      ..runTakes = const Duration(seconds: 8),
  ),
  _open(2, _wr, 'Weather routing'),
  (w) => ScriptStep(
    const Duration(seconds: 5),
    'Crew sets To: Harbour Bay and taps Compute.',
    (d) async {
      await _ui(
        w,
        _wr,
        'to',
        UiActionDto(kind: UiActionKind.setPosition, at: _harbour(w)),
      );
      await _wait(600);
      await d.pressText('Compute');
    },
  ),
  _say(12, 'Stopped: land or shoal blocks every heading; what to try next.'),
];

final pluginDirectories = <WidgetbookNode>[
  WidgetbookFolder(
    name: 'Plugins',
    children: [
      WidgetbookComponent(
        name: 'Weather panel',
        useCases: [
          WidgetbookUseCase(
            name: 'Download, then open a file (play)',
            builder: (_) =>
                WorldStage(setUp: (w) => w.addWeather(), steps: _wxDownload),
          ),
          WidgetbookUseCase(
            name: 'Community server fails (play)',
            builder: (_) =>
                WorldStage(setUp: (w) => w.addWeather(), steps: _wxServerFails),
          ),
          WidgetbookUseCase(
            name: 'Big download, cancel, resume (play)',
            builder: (_) =>
                WorldStage(setUp: (w) => w.addWeather(), steps: _wxBigCancel),
          ),
          WidgetbookUseCase(
            name: '429 and storage full (play)',
            builder: (_) =>
                WorldStage(setUp: (w) => w.addWeather(), steps: _wxProblems),
          ),
          WidgetbookUseCase(
            name: 'With knobs',
            builder: (_) => WorldStage(
              setUp: (w) => w.addWeather(),
              knobs: (context, w) {
                final route = context.knobs.boolean(
                  label: 'A route is active',
                  initialValue: true,
                );
                final server = context.knobs.object.dropdown<ServerAnswer>(
                  label: 'Server answer',
                  options: ServerAnswer.values,
                  labelBuilder: (s) => s.label,
                );
                final file = context.knobs.object.dropdown<GribFile>(
                  label: 'File to open',
                  options: GribFile.values,
                  labelBuilder: (f) => f.label,
                );
                final wx = w.weather;
                if (wx == null) return;
                wx
                  ..server = server
                  ..file = file;
                // Not during this build: the panel reads the change after it.
                if (wx.routeActive != route) {
                  Future.microtask(() => wx.reset(routeActive: route));
                }
              },
            ),
          ),
        ],
      ),
      WidgetbookComponent(
        name: 'Weather routing panel',
        useCases: [
          WidgetbookUseCase(
            name: 'Plan, run, save as route (play)',
            builder: (_) =>
                WorldStage(setUp: (w) => w.addRouting(), steps: _wrSave),
          ),
          WidgetbookUseCase(
            name: 'Cancel a run (play)',
            builder: (_) =>
                WorldStage(setUp: (w) => w.addRouting(), steps: _wrCancel),
          ),
          WidgetbookUseCase(
            name: 'No way through (play)',
            builder: (_) =>
                WorldStage(setUp: (w) => w.addRouting(), steps: _wrBlocked),
          ),
          WidgetbookUseCase(
            name: 'With knobs',
            builder: (_) => WorldStage(
              setUp: (w) => w.addRouting(),
              knobs: (context, w) {
                final kase = context.knobs.object.dropdown<RouteCase>(
                  label: 'Case',
                  options: RouteCase.values,
                  labelBuilder: (c) => c.label,
                );
                final takes = context.knobs.object.dropdown<int>(
                  label: 'Run takes',
                  options: const [25, 8, 90],
                  labelBuilder: (s) => switch (s) {
                    25 => '25 s (tablet coastal)',
                    90 => '90 s (passage)',
                    _ => '$s s',
                  },
                );
                final wr = w.routing;
                if (wr == null) return;
                wr.runTakes = Duration(seconds: takes);
                if (wr.kase != kase) {
                  wr.kase = kase;
                  Future.microtask(wr.reset);
                }
              },
            ),
          ),
        ],
      ),
    ],
  ),
];

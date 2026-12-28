// SPDX-License-Identifier: GPL-3.0-or-later

/// The prototype use cases: real Dhruva screens, the whole app, fed by the
/// fake engine.
library;

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/marks/marks_screen.dart';
import 'package:material_ui/material_ui.dart';
import 'package:widgetbook/widgetbook.dart';

import 'script.dart';
import 'world.dart';

/// Owns a [World] for as long as the use case is open; Reset makes a new
/// one. [setUp] runs on each new world before the app reads it.
class WorldStage extends StatefulWidget {
  const WorldStage({super.key, this.steps = const [], this.setUp, this.knobs});

  final List<ScriptStep Function(World w)> steps;
  final void Function(World w)? setUp;

  /// Applies the use case's knobs to the world, on every build.
  final void Function(BuildContext context, World w)? knobs;

  @override
  State<WorldStage> createState() => _WorldStageState();
}

class _WorldStageState extends State<WorldStage> {
  late World _world = _make();

  World _make() {
    final w = World();
    widget.setUp?.call(w);
    return w;
  }

  @override
  void dispose() {
    _world.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    widget.knobs?.call(context, _world);
    return ScriptStage(
      steps: [for (final s in widget.steps) s(_world)],
      onReset: () => setState(() {
        _world.dispose();
        _world = _make();
      }),
      child: WorldApp(world: _world),
    );
  }
}

// MOB: the alarm fires, the crew silences it, back to the chart; the strip
// stays while the MOB is active.
final _mobSequence = <ScriptStep Function(World w)>[
  (w) => const ScriptStep(
    Duration(seconds: 1),
    'Sailing at 5 kn. Next: someone goes over.',
    _noop,
  ),
  (w) => ScriptStep(
    const Duration(seconds: 3),
    'Crew holds the MOB button (1 s).',
    (d) async {
      final pressed = await d.press(
        const Key('mobButton'),
        hold: const Duration(milliseconds: 1200),
      );
      if (!pressed) w.api.markMob();
      w.markedMob();
    },
  ),
  (w) => const ScriptStep(
    Duration(seconds: 6),
    'Alarm sounds. The boat sails on; distance grows.',
    _noop,
  ),
  (w) => ScriptStep(
    const Duration(seconds: 10),
    'Crew taps Silence.',
    (d) => d.press(const Key('mobSilenceButton')),
  ),
  (w) => ScriptStep(
    const Duration(seconds: 12),
    'Helm turns back (COG 260°).',
    (d) => w.cogDeg = 260,
  ),
  (w) => ScriptStep(
    const Duration(seconds: 15),
    'Crew taps Chart: the MOB strip stays on top.',
    (d) => d.press(const Key('mobChartButton')),
  ),
];

// Safety strips: an armed anchor watch, a page opened over the chart, then
// the device GPS goes off, then the anchor drags.
final _stripsSequence = <ScriptStep Function(World w)>[
  (w) => const ScriptStep(
    Duration(seconds: 1),
    'At anchor: the anchor strip is on the chart.',
    _noop,
  ),
  (w) => ScriptStep(const Duration(seconds: 3), 'Crew opens Marks.', (d) {
    final under = d.findType<Scaffold>();
    if (under == null) return;
    openPlace<void>(under, (_) => MarksScreen(api: w.api));
  }),
  (w) => ScriptStep(
    const Duration(seconds: 6),
    'The GPS goes off: its strip comes up over the page.',
    (d) => w.gpsOff.value = 'Location is turned off on this device',
  ),
  (w) => ScriptStep(
    const Duration(seconds: 10),
    'GPS back.',
    (d) => w.gpsOff.value = null,
  ),
  (w) => ScriptStep(
    const Duration(seconds: 13),
    'The anchor drags: the alarm covers everything.',
    (d) => w.api.emitAnchor(
      const AnchorStateDto(
        kind: AnchorStateKind.dragging,
        isAlarm: true,
        distanceM: 62,
        bearingDeg: 40,
      ),
    ),
  ),
  (w) => ScriptStep(
    const Duration(seconds: 17),
    'Crew taps Stop alarm: the app asks what next.',
    (d) => d.press(const Key('stopAlarmButton')),
  ),
];

void _noop(ScriptDriver d) {}

final directories = <WidgetbookNode>[
  WidgetbookFolder(
    name: 'Safety',
    children: [
      WidgetbookComponent(
        name: 'Man overboard',
        useCases: [
          WidgetbookUseCase(
            name: 'Alarm, silence, strip (play)',
            builder: (_) => WorldStage(steps: _mobSequence),
          ),
          WidgetbookUseCase(
            name: 'Alarm sounding',
            builder: (_) => WorldStage(
              setUp: (w) {
                w.api.markMob();
                w.markedMob();
              },
            ),
          ),
        ],
      ),
      WidgetbookComponent(
        name: 'Safety strips',
        useCases: [
          WidgetbookUseCase(
            name: 'Strips over a page (play)',
            builder: (_) =>
                WorldStage(setUp: (w) => w.armAnchor(), steps: _stripsSequence),
          ),
          WidgetbookUseCase(
            name: 'At anchor, with knobs',
            builder: (_) => WorldStage(
              setUp: (w) => w.armAnchor(),
              knobs: (context, w) {
                final off = context.knobs.boolean(label: 'GPS off');
                final drag = context.knobs.boolean(label: 'Anchor drags');
                final gps = off
                    ? 'Location is turned off on this device'
                    : null;
                if (w.gpsOff.value != gps) w.gpsOff.value = gps;
                if (drag != w.api.anchor.isAlarm) {
                  w.api.emitAnchor(
                    AnchorStateDto(
                      kind: drag
                          ? AnchorStateKind.dragging
                          : AnchorStateKind.watching,
                      isAlarm: drag,
                      distanceM: drag ? 62 : 6,
                      bearingDeg: 40,
                    ),
                  );
                }
              },
            ),
          ),
        ],
      ),
    ],
  ),
];

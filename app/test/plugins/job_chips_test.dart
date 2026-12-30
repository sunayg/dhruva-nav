// SPDX-License-Identifier: GPL-3.0-or-later

/// The chips on the chart for plugins' long jobs.
library;

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/job_chips.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import '../plugin_ui_support.dart';

const _panel = 'main';
const _wide = Size(1400, 800);
const _narrow = Size(500, 900);
const _row = Key('menuExtra_$ringsId/$_panel');
const _chip = Key('jobChip_$ringsId');

PluginJobDto _job({
  String plugin = ringsId,
  int job = 7,
  String? panel = _panel,
  PluginJobState state = PluginJobState.running,
  double? fraction = 0.4,
  String text = 'Working on it',
}) => PluginJobDto(
  plugin: plugin,
  job: job,
  panel: panel,
  state: state,
  fraction: fraction,
  text: text,
  showed: false,
);

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  String? text,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  text: text,
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: const [],
  pickRows: const [],
);

void main() {
  group('the chips', () {
    final log = <String>[];
    setUp(log.clear);

    Widget chips(
      List<PluginJobDto> jobs, {
      String? openPanel,
      double height = 600,
      double width = 500,
    }) => Scaffold(
      body: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(
          width: width,
          height: height,
          child: JobChips(
            jobs: jobs,
            names: const {ringsId: 'Range rings'},
            openPanel: openPanel,
            onOpen: (j) => log.add('open ${j.job}'),
            onCancel: (j) => log.add('cancel ${j.job}'),
            onDismiss: (j) => log.add('dismiss ${j.job}'),
          ),
        ),
      ),
    );

    final states = [
      (_job(state: PluginJobState.waiting, text: 'Waiting…'), 'Cancel', false),
      (_job(), 'Cancel', false),
      (_job(state: PluginJobState.stopping, text: 'Stopping…'), null, false),
      (
        _job(state: PluginJobState.done, text: 'Route ready · 13:28'),
        'Dismiss',
        false,
      ),
      (
        _job(state: PluginJobState.failed, text: 'No wind data'),
        'Dismiss',
        true,
      ),
    ];
    eachVariant('each state shows its text, colour and button', (
      tester,
      v,
    ) async {
      for (final (job, button, caution) in states) {
        log.clear();
        await pumpPage(tester, v, chips([job]));
        final why = '${job.state}';
        expect(find.text('Range rings'), findsOneWidget, reason: why);
        final text = tester.widget<Text>(find.text(job.text));
        final colors = DhruvaTheme.of(
          v.mode,
          density: v.density,
        ).extension<DhruvaColors>()!;
        expect(text.style!.color == colors.warning, caution, reason: why);
        final cancel = find.byKey(const Key('jobChipCancel_$ringsId'));
        final dismiss = find.byKey(const Key('jobChipDismiss_$ringsId'));
        expect(cancel, button == 'Cancel' ? findsOneWidget : findsNothing);
        expect(dismiss, button == 'Dismiss' ? findsOneWidget : findsNothing);
        if (button != null) {
          await tester.tap(button == 'Cancel' ? cancel : dismiss);
        }
        await tester.tap(find.text(job.text));
        expect(log, [
          if (button != null) '${button.toLowerCase()} 7',
          'open 7',
        ], reason: why);
        expectFloor(tester, v.floor, '$why ${v.name}');
        await expectNoWhite(tester, v);
      }
    });

    testWidgets('no fraction: the bar moves without a value', (tester) async {
      await pumpPage(tester, variants.first, chips([_job(fraction: null)]));
      expect(
        tester
            .widget<LinearProgressIndicator>(
              find.byType(LinearProgressIndicator),
            )
            .value,
        isNull,
      );
    });

    testWidgets('no panel: the chip opens nothing', (tester) async {
      await pumpPage(tester, variants.first, chips([_job(panel: null)]));
      await tester.tap(find.text('Working on it'));
      expect(log, isEmpty);
    });

    testWidgets('the open panel shows its own job: no chip', (tester) async {
      await pumpPage(
        tester,
        variants.first,
        chips([_job(), _job(plugin: 'b', job: 8)], openPanel: ringsId),
      );
      expect(find.byKey(_chip), findsNothing);
      expect(find.byKey(const Key('jobChip_b')), findsOneWidget);
    });

    testWidgets('of three jobs two show, running first', (tester) async {
      final jobs = [
        _job(plugin: 'a', job: 1, state: PluginJobState.done, text: 'Done'),
        _job(plugin: 'b', job: 2),
        _job(plugin: 'c', job: 3),
      ];
      await pumpPage(tester, variants.first, chips(jobs));
      expect(find.byKey(const Key('jobChip_a')), findsNothing);
      final b = tester.getTopLeft(find.byKey(const Key('jobChip_b')));
      final c = tester.getTopLeft(find.byKey(const Key('jobChip_c')));
      expect(b.dy, lessThan(c.dy));
      await pumpPage(tester, variants.first, chips([jobs[0], jobs[2]]));
      expect(find.byKey(const Key('jobChip_a')), findsOneWidget);
    });

    eachVariant('long text is one line, also with large type', (
      tester,
      v,
    ) async {
      final long = _job(text: 'Looking at the wind for hour ' * 6);
      await pumpPage(tester, v, chips([long]));
      final one = tester.getSize(find.text(long.text)).height;
      await pumpPage(tester, v, chips([_job()]));
      expect(tester.getSize(find.text('Working on it')).height, one);
      await pumpPage(
        tester,
        v,
        MediaQuery(
          data: const MediaQueryData(
            size: phone,
            textScaler: TextScaler.linear(2),
          ),
          child: chips([long]),
        ),
      );
      expect(tester.takeException(), isNull);
      expect(find.byKey(_chip), findsOneWidget);
    });

    eachVariant('too little room: one chip, then none', (tester, v) async {
      final jobs = [_job(), _job(plugin: 'b', job: 8)];
      await pumpPage(tester, v, chips(jobs));
      final h = tester.getSize(find.byKey(_chip)).height;
      await pumpPage(tester, v, chips(jobs, height: 2 * h + 2));
      expect(find.byType(LinearProgressIndicator), findsOneWidget);
      await pumpPage(tester, v, chips(jobs, height: 2 * h - 2));
      expect(find.byType(LinearProgressIndicator), findsNothing);
      await pumpPage(tester, v, chips(jobs, width: 100));
      expect(find.byType(LinearProgressIndicator), findsNothing);
      expect(tester.takeException(), isNull);
    });
  });

  group('on the chart', () {
    late FakeEngineApi api;

    setUp(() async {
      api = FakeEngineApi();
      await installInto(api, offerOf());
      api.pluginPanelList = const [
        PluginPanelInfoDto(
          menu: true,
          plugin: ringsId,
          panel: _panel,
          title: 'Rings panel',
        ),
      ];
      api.panels[(ringsId, _panel)] = _node(
        'root',
        UiKindDto.column,
        children: [
          _node('t', UiKindDto.text, text: 'Panel body'),
          _node('to', UiKindDto.position, label: 'To'),
          _node('a', UiKindDto.area, label: 'Area'),
        ],
      );
    });
    tearDown(() => api.close());

    Future<void> pumpChart(
      WidgetTester tester,
      Size size, {
      UiSize ui = UiSize.compact,
      ValueNotifier<GpsOff?>? gpsOff,
    }) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(api: api, gpsOff: gpsOff, initialSize: ui),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 100));
    }

    Future<void> openPanel(WidgetTester tester) async {
      final menu = find.byKey(const Key('menuButton')).hitTestable();
      if (menu.evaluate().isNotEmpty) {
        await tester.tap(menu);
        await tester.pumpAndSettle();
      }
      await tester.ensureVisible(find.byKey(_row));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(_row));
      await tester.pumpAndSettle();
      expect(find.text('Panel body'), findsOneWidget);
    }

    for (final size in [_wide, _narrow]) {
      testWidgets(
        'the chip opens the panel, goes, and comes back, ${size.width}',
        (tester) async {
          await pumpChart(tester, size);
          api.emitPluginJobs([_job()]);
          await tester.pumpAndSettle();
          expect(find.byKey(_chip), findsOneWidget);
          await tester.tap(find.text('Working on it'));
          await tester.pumpAndSettle();
          expect(find.text('Panel body'), findsOneWidget);
          expect(find.byKey(_chip), findsNothing);
          await tester.tap(find.byKey(const Key('pluginPanelClose')));
          await tester.pumpAndSettle();
          expect(find.byKey(_chip), findsOneWidget);
          await tester.tap(find.byKey(const Key('jobChipCancel_$ringsId')));
          expect(api.cancelledJobs, [(ringsId, 7)]);
        },
      );

      testWidgets(
        'a job that ends with the panel open never becomes a chip, ${size.width}',
        (tester) async {
          await pumpChart(tester, size);
          api.emitPluginJobs([_job()]);
          await openPanel(tester);
          api.emitPluginJobs([_job(state: PluginJobState.done, text: 'Done')]);
          await tester.pumpAndSettle();
          expect(api.dismissedJobs, [(ringsId, 7)]);
          await tester.tap(find.byKey(const Key('pluginPanelClose')));
          await tester.pumpAndSettle();
          expect(find.byKey(_chip), findsNothing);
        },
      );

      testWidgets(
        'a job that ends while the panel closes shows its result, ${size.width}',
        (tester) async {
          await pumpChart(tester, size);
          api.emitPluginJobs([_job()]);
          await openPanel(tester);
          await tester.tap(find.byKey(const Key('pluginPanelClose')));
          await tester.pump();
          api.emitPluginJobs([_job(state: PluginJobState.done, text: 'Ready')]);
          await tester.pumpAndSettle();
          expect(api.dismissedJobs, isEmpty);
          expect(find.text('Ready'), findsOneWidget);
        },
      );
    }

    testWidgets('a finished chip that is tapped opens the panel and is gone', (
      tester,
    ) async {
      api.jobsOfPlugins = [_job(state: PluginJobState.done, text: 'Ready')];
      await pumpChart(tester, _wide);
      await tester.tap(find.text('Ready'));
      await tester.pumpAndSettle();
      expect(find.text('Panel body'), findsOneWidget);
      expect(api.dismissedJobs, [(ringsId, 7)]);
    });

    for (final size in [_wide, _narrow]) {
      testWidgets(
        'a crash with the panel open leaves a "Stopped" chip, ${size.width}',
        (tester) async {
          await pumpChart(tester, size);
          api.emitPluginJobs([_job()]);
          await openPanel(tester);
          // The engine's order: the panel is off the list, the jobs changed,
          // then the plugin's state.
          api.pluginPanelList = const [];
          api.emitPluginJobs([
            _job(state: PluginJobState.failed, text: 'Stopped'),
          ]);
          api.emitPluginEvent(
            const PluginEventDto(
              kind: PluginEventKind.stateChanged,
              plugin: ringsId,
              extensions: [],
              names: [],
            ),
          );
          await tester.pumpAndSettle();
          if (size == _narrow) {
            await tester.tap(find.byKey(const Key('pluginPanelClose')));
            await tester.pumpAndSettle();
          }
          expect(api.dismissedJobs, isEmpty);
          expect(find.text('Stopped'), findsOneWidget);
          // Its panel is not there: nothing to tap.
          expect(find.byKey(const Key('jobChipOpen_$ringsId')), findsNothing);
        },
      );
    }

    testWidgets('a finished chip opened over another panel is gone for good', (
      tester,
    ) async {
      api.pluginPanelList = const [
        PluginPanelInfoDto(menu: true, plugin: 'b', panel: 'p', title: 'B'),
        PluginPanelInfoDto(
          menu: true,
          plugin: ringsId,
          panel: _panel,
          title: 'Rings',
        ),
      ];
      api.panels[('b', 'p')] = _node('root', UiKindDto.column);
      await pumpChart(tester, _wide);
      await openPanel(tester);
      api.emitPluginJobs([
        _job(plugin: 'b', panel: 'p', state: PluginJobState.done, text: 'B ok'),
      ]);
      await tester.pumpAndSettle();
      await tester.tap(find.text('B ok'));
      await tester.pumpAndSettle();
      expect(api.dismissedJobs, [('b', 7)]);
    });

    testWidgets('hidden while a place is picked or an area drawn', (
      tester,
    ) async {
      await pumpChart(tester, _narrow);
      api.emitPluginJobs([_job()]);
      await openPanel(tester);
      await tester.tap(find.byKey(const Key('panelPosition_to')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('placePickBar')), findsOneWidget);
      expect(find.byKey(_chip), findsNothing);
      await tester.tap(find.byKey(const Key('placePickCancel')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('areaDraw_a')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('areaCorner0')), findsOneWidget);
      expect(find.byKey(_chip), findsNothing);
    });

    for (final ui in [UiSize.compact, UiSize.comfortable]) {
      testWidgets('the chip is clear of the map buttons, ${ui.name}', (
        tester,
      ) async {
        for (final size in const [
          Size(360, 640),
          Size(412, 915),
          Size(640, 360),
        ]) {
          await pumpChart(tester, size, ui: ui);
          api.emitPluginJobs([_job(), _job(plugin: 'b', job: 8)]);
          await tester.pumpAndSettle();
          for (final key in const [_chip, Key('jobChip_b')]) {
            final chip = find.byKey(key);
            if (chip.evaluate().isEmpty) continue;
            for (final b in const ['mobButton', 'menuButton', 'groupButton']) {
              expect(
                tester
                    .getRect(chip)
                    .overlaps(tester.getRect(find.byKey(Key(b)))),
                isFalse,
                reason: '$size $b',
              );
            }
          }
        }
        expect(tester.takeException(), isNull);
      });

      testWidgets(
        'a small screen full of strips: the strips and MOB stay, chips go, ${ui.name}',
        (tester) async {
          final gps = ValueNotifier<GpsOff?>(GpsOff.locationOff);
          addTearDown(gps.dispose);
          api.simulating.value = true;
          await pumpChart(tester, const Size(360, 480), ui: ui, gpsOff: gps);
          // A MOB going on, its screen shrunk to the strip.
          final hold = await tester.startGesture(
            tester.getCenter(find.byKey(const Key('mobButton'))),
          );
          await tester.pump(const Duration(seconds: 3));
          await hold.up();
          await tester.pump(const Duration(milliseconds: 500));
          // It sounds: Silence first, then Chart.
          await tester.tap(find.byKey(const Key('mobSilenceButton')));
          await tester.pump(const Duration(milliseconds: 100));
          await tester.tap(find.byKey(const Key('mobChartButton')));
          await tester.pump(const Duration(milliseconds: 500));
          api.emitPluginJobs([_job()]);
          await tester.pump(const Duration(milliseconds: 500));
          expect(find.byKey(const Key('mobStrip')), findsOneWidget);
          expect(find.text('GPS is off'), findsOneWidget);
          expect(find.textContaining('SIMULATOR'), findsOneWidget);
          expect(find.byKey(_chip), findsNothing);
          // A taller screen: once there is room for a chip, the MOB button
          // was there first and is whole.
          var chips = 0;
          for (var h = 480.0; h <= 1300; h += 20) {
            tester.view.physicalSize = Size(360, h);
            await tester.pump();
            await tester.pump();
            expect(find.byKey(const Key('mobStrip')), findsOneWidget);
            if (find.byKey(_chip).evaluate().isEmpty) continue;
            chips++;
            final mob = find.byKey(const Key('mobButton'));
            expect(mob.hitTestable(), findsOneWidget, reason: 'height $h');
            expect(
              tester.getRect(mob).overlaps(tester.getRect(find.byKey(_chip))),
              isFalse,
              reason: 'height $h',
            );
          }
          expect(chips, greaterThan(0));
        },
      );
    }
  });
}

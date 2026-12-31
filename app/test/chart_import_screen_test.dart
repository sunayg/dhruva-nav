// SPDX-License-Identifier: GPL-3.0-or-later

// Screens B (import check) and C (progress), in Compact and Comfortable,
// Day and Night, and once with Linux density.

import 'dart:async';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_import_controller.dart';
import 'package:dhruva/settings/chart_import_platform.dart';
import 'package:dhruva/settings/chart_import_screen.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_chart_import_platform.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

const _gb = 1000000000;

ImportPlanDto _plan({
  int files = 3,
  int bytes = 14 * _gb ~/ 10,
  int free = 5 * _gb,
  bool fits = true,
  int needs = 0,
}) => ImportPlanDto(
  id: 'imp1',
  dest: '/data/Charts/Maps',
  files: [
    for (var i = 0; i < files; i++)
      SourceEntryDto(
        relPath: 'f$i.kap',
        size: bytes ~/ files,
        modifiedMs: 1,
        docUri: 'doc://x',
      ),
  ],
  sources: Uint32List.fromList([for (var i = 0; i < files; i++) i]),
  skipped: 0,
  bytes: BigInt.from(bytes),
  totalBytes: BigInt.from(bytes),
  doneFiles: 0,
  freeBytes: BigInt.from(free),
  needsBytes: BigInt.from(needs),
  fits: fits,
  update: false,
);

ImportStateDto _stopped() => ImportStateDto(
  id: 'imp1',
  name: 'Maps',
  running: false,
  bytesDone: BigInt.from(13 * _gb ~/ 10),
  bytesTotal: BigInt.from(3 * _gb),
  filesDone: 1,
  filesTotal: 3,
  source: 'content://tree/maps',
  update: false,
);

void main() {
  late FakeEngineApi api;
  late FakeChartImportPlatform platform;
  late ChartImportController controller;
  var clock = DateTime(2026, 12, 23);

  setUp(() {
    api = FakeEngineApi();
    platform = FakeChartImportPlatform();
    clock = DateTime(2026, 12, 23);
    controller = ChartImportController(
      api: api,
      platform: platform,
      now: () => clock,
    );
    platform.listing = [
      for (var i = 0; i < 3; i++)
        PickedFile(
          relPath: 'f$i.kap',
          docUri: 'doc://f$i',
          size: 1,
          modifiedMs: 1,
        ),
    ];
    api.nextPlan = _plan();
  });
  tearDown(() async {
    controller.dispose();
    await api.close();
  });

  final variants = [
    for (final d in UiDensity.values)
      for (final m in ColourModeDto.values) (d, m),
  ];

  Future<void> pumpHome(
    WidgetTester tester,
    UiDensity density,
    ColourModeDto mode,
    Widget Function(BuildContext) page, {
    bool settle = true,
  }) async {
    tester.view.physicalSize = const Size(800, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      RepaintBoundary(
        key: const Key('screen'),
        child: MaterialApp(
          // The debug banner is not the app's own.
          debugShowCheckedModeBanner: false,
          theme: DhruvaTheme.of(mode, density: density),
          home: Builder(
            builder: (context) => Scaffold(
              body: TextButton(
                key: const Key('open'),
                onPressed: () =>
                    Navigator.of(context)
                        .push(MaterialPageRoute<void>(builder: page)),
                child: const Text('open'),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.byKey(const Key('open')));
    if (settle) {
      await tester.pumpAndSettle();
    } else {
      await tester.pump(const Duration(milliseconds: 400));
    }
  }

  Future<void> pumpCheck(
    WidgetTester tester,
    UiDensity d,
    ColourModeDto m, {
    bool settle = true,
  }) => pumpHome(
    tester,
    d,
    m,
    (_) => ChartImportCheckScreen(
      api: api,
      controller: controller,
      request: const ImportFolder(),
    ),
    settle: settle,
  );

  Future<void> pumpProgress(
    WidgetTester tester,
    UiDensity d,
    ColourModeDto m,
  ) => pumpHome(
    tester,
    d,
    m,
    (_) => ChartImportProgressScreen(api: api, controller: controller),
  );

  /// No pixel on screen is white or near white (never in Night): text,
  /// icons, bars, lines and backgrounds alike. Reads the drawn frame.
  Future<void> expectNoWhite(WidgetTester tester) async {
    await tester.pump();
    final boundary = tester.renderObject<RenderRepaintBoundary>(
      find.byKey(const Key('screen')),
    );
    final px = await tester.runAsync(() async {
      final img = await boundary.toImage();
      final data = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
      img.dispose();
      return data!;
    });
    var white = 0;
    for (var i = 0; i + 3 < px!.lengthInBytes; i += 4) {
      final (r, g, b) = (
        px.getUint8(i),
        px.getUint8(i + 1),
        px.getUint8(i + 2),
      );
      if (r > 240 && g > 240 && b > 240) {
        white++;
      }
    }
    expect(white, 0, reason: '$white white pixels in Night');
  }

  for (final (density, mode) in variants) {
    group('${density.name} ${mode.name}', () {
      testWidgets('check_shows_files_size_and_free_after', (tester) async {
        await pumpCheck(tester, density, mode);
        expect(find.text('Maps'), findsOneWidget);
        expect(find.text('3 files'), findsOneWidget);
        expect(find.text('1.4 GB'), findsOneWidget);
        // 5 GB free, 1.4 GB used: 3.6 GB left after.
        expect(find.text('3.6 GB'), findsOneWidget);
        expect(find.widgetWithText(FilledButton, 'Import'), findsOneWidget);
        if (mode == ColourModeDto.night) await expectNoWhite(tester);
      });

      testWidgets('check_says_originals_stay', (tester) async {
        await pumpCheck(tester, density, mode);
        expect(
          find.text('Your original files stay where they are.'),
          findsOneWidget,
        );
      });

      testWidgets('short_space_button_reads_needs_more_and_is_disabled', (
        tester,
      ) async {
        api.nextPlan = _plan(
          free: 1 * _gb,
          fits: false,
          needs: 600 * 1000 * 1000,
        );
        await pumpCheck(tester, density, mode);
        final button = find.byKey(const Key('importButton'));
        expect(
          find.descendant(of: button, matching: find.text('Needs 600 MB more')),
          findsOneWidget,
        );
        expect(tester.widget<FilledButton>(button).onPressed, isNull);
        await tester.tap(button, warnIfMissed: false);
        await tester.pump();
        expect(api.importCalls, isNot(contains('importStart imp1')));
        expect(controller.state, ChartImportState.checking);
      });

      testWidgets('progress_shows_bar_file_time_left_and_cancel', (
        tester,
      ) async {
        await controller.prepare(const ImportFolder());
        unawaited(controller.begin());
        await pumpProgress(tester, density, mode);
        for (var s = 0; s <= 4; s++) {
          clock = DateTime(2026, 12, 23, 0, 0, s);
          api.emitImportProgress('imp1', s * 100000000, 1400000000);
          await tester.pump();
        }
        await tester.pump();
        final bar = tester.widget<LinearProgressIndicator>(
          find.byKey(const Key('importProgressBar')),
        );
        expect(bar.value, closeTo(400 / 1400, 1e-6));
        // 100 MB/s, 1000 MB left: 10 s.
        expect(find.text('Less than a minute left'), findsOneWidget);
        expect(find.byKey(const Key('importCancelButton')), findsOneWidget);
        if (mode == ColourModeDto.night) await expectNoWhite(tester);
        api.emitImportEnded('imp1', done: true);
        await tester.pumpAndSettle();
      });

      testWidgets('cancel_calls_cancel_and_says_nothing_added', (tester) async {
        await controller.prepare(const ImportFolder());
        unawaited(controller.begin());
        await pumpProgress(tester, density, mode);
        await tester.tap(find.byKey(const Key('importCancelButton')));
        await tester.pump();
        expect(api.importCalls, contains('importCancel'));
        api.emitImportEnded('imp1', cancelled: true);
        await tester.pumpAndSettle();
        expect(find.text('Import cancelled'), findsOneWidget);
        expect(
          find.text('Nothing from this import was added.'),
          findsOneWidget,
        );
        if (mode == ColourModeDto.night) await expectNoWhite(tester);
      });

      testWidgets('leaving_progress_keeps_import_running', (tester) async {
        await controller.prepare(const ImportFolder());
        unawaited(controller.begin());
        await pumpProgress(tester, density, mode);
        await tester.tap(find.byKey(const Key('backButton')));
        await tester.pumpAndSettle();
        expect(find.byType(ChartImportProgressScreen), findsNothing);
        expect(controller.state, ChartImportState.copying);
        expect(api.importCalls, isNot(contains('importCancel')));
        expect(api.importCalls, isNot(contains('importAbort')));
        api.emitImportEnded('imp1', done: true);
        await tester.pumpAndSettle();
        expect(controller.state, ChartImportState.done);
      });

      testWidgets('stoppedScreenShowsResumeAndDiscard', (tester) async {
        await controller.prepare(const ImportFolder());
        await controller.begin();
        api.emitImportProgress('imp1', 13 * _gb ~/ 10, 14 * _gb ~/ 10);
        await tester.pump();
        api.emitImportEnded('imp1', why: 'f1.kap: read failed');
        await pumpProgress(tester, density, mode);
        expect(find.text('Import stopped'), findsOneWidget);
        expect(find.text('1.3 GB of 1.4 GB copied.'), findsOneWidget);
        expect(find.text('f1.kap: read failed'), findsOneWidget);
        expect(find.byKey(const Key('importResumeButton')), findsOneWidget);
        expect(find.byKey(const Key('importDiscardButton')), findsOneWidget);
        expect(find.widgetWithText(OutlinedButton, 'Remove'), findsOneWidget);
        expect(find.text('Discard'), findsNothing);
        expect(
          find.text('Your original files stay where they are.'),
          findsOneWidget,
        );
        expect(find.text('Nothing from this import was added.'), findsNothing);
        expect(find.byKey(const Key('importDoneButton')), findsNothing);
        if (mode == ColourModeDto.night) await expectNoWhite(tester);
      });

      testWidgets('discardAsksFirst', (tester) async {
        api.state = _stopped();
        await controller.load();
        await pumpProgress(tester, density, mode);
        await tester.tap(find.byKey(const Key('importDiscardButton')));
        await tester.pumpAndSettle();
        expect(find.text('Remove the 1.3 GB copied so far?'), findsOneWidget);
        expect(
          find.text('Your original files stay where they are.'),
          findsNWidgets(2),
        );
        if (mode == ColourModeDto.night) await expectNoWhite(tester);
        // Keep leaves everything as it was.
        await tester.tap(find.byKey(const Key('discardKeep')));
        await tester.pumpAndSettle();
        expect(api.importCalls, isNot(contains('importDiscard imp1')));
        expect(controller.state, ChartImportState.stopped);
        // Discard deletes it and leaves the screen.
        await tester.tap(find.byKey(const Key('importDiscardButton')));
        await tester.pumpAndSettle();
        expect(
          find.descendant(
            of: find.byKey(const Key('discardConfirm')),
            matching: find.text('Remove'),
          ),
          findsOneWidget,
        );
        await tester.tap(find.byKey(const Key('discardConfirm')));
        await tester.pumpAndSettle();
        expect(api.importCalls, contains('importDiscard imp1'));
        expect(controller.state, ChartImportState.idle);
        expect(find.byType(ChartImportProgressScreen), findsNothing);
      });

      testWidgets('copyingLineSaysImportGoesOn', (tester) async {
        await controller.prepare(const ImportFolder());
        unawaited(controller.begin());
        await pumpProgress(tester, density, mode);
        expect(
          find.text('Goes on if you leave Dhruva or lock the phone.'),
          findsOneWidget,
        );
        api.emitImportEnded('imp1', done: true);
        await tester.pumpAndSettle();
      });
    });
  }

  testWidgets('a check left by Back is not thrown away by another screen', (
    tester,
  ) async {
    await controller.prepare(const ImportFolder());
    await pumpHome(
      tester,
      UiDensity.comfortable,
      ColourModeDto.day,
      (_) => ChartImportProgressScreen(api: api, controller: controller),
    );
    await tester.tap(find.byKey(const Key('backButton')));
    await tester.pumpAndSettle();
    expect(controller.state, ChartImportState.checking);
    expect(controller.plan, isNotNull);
  });

  testWidgets('Back while planning drops the plan when it arrives', (
    tester,
  ) async {
    final gate = Completer<void>();
    api.planGate = gate.future;
    await pumpCheck(
      tester,
      UiDensity.comfortable,
      ColourModeDto.day,
      settle: false,
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    await tester.tap(find.byKey(const Key('backButton')));
    await tester.pump(const Duration(milliseconds: 400));
    gate.complete();
    await tester.pumpAndSettle();
    expect(controller.state, ChartImportState.idle);
    expect(controller.plan, isNull);
    expect(api.importCalls, contains('importAbort'));
    api.planGate = null;
    expect(
      await controller.prepare(const ImportFolder()),
      ChartImportPrepare.ready,
    );
  });

  testWidgets('done shows count and size', (tester) async {
    await controller.prepare(const ImportFolder());
    await controller.begin();
    api.emitImportEnded('imp1', done: true);
    await pumpProgress(tester, UiDensity.comfortable, ColourModeDto.day);
    expect(find.text('Import done'), findsOneWidget);
    expect(find.text('3 files, 1.4 GB added'), findsOneWidget);
  });

  testWidgets('the check says why when planning failed', (tester) async {
    api.planError = const BridgeError(
      kind: BridgeErrorKind.importBadFile,
      message: 'Size unknown: f0.kap',
    );
    await pumpCheck(tester, UiDensity.comfortable, ColourModeDto.day);
    expect(find.text('Size unknown: f0.kap'), findsOneWidget);
    expect(find.byKey(const Key('importButton')), findsNothing);
  });

  testWidgets('backing out of the picker closes the check', (tester) async {
    platform.tree = null;
    await pumpCheck(tester, UiDensity.comfortable, ColourModeDto.day);
    expect(find.byType(ChartImportCheckScreen), findsNothing);
  });

  testWidgets('leaving the check throws the plan away', (tester) async {
    await pumpCheck(tester, UiDensity.comfortable, ColourModeDto.day);
    await tester.tap(find.byKey(const Key('backButton')));
    await tester.pumpAndSettle();
    expect(controller.state, ChartImportState.idle);
    expect(api.importCalls, contains('importAbort'));
  });

  testWidgets('Import starts the copy and shows the progress', (tester) async {
    await pumpCheck(tester, UiDensity.comfortable, ColourModeDto.day);
    await tester.tap(find.byKey(const Key('importButton')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.byType(ChartImportProgressScreen), findsOneWidget);
    expect(controller.state, ChartImportState.copying);
    api.emitImportEnded('imp1', done: true);
    await tester.pumpAndSettle();
    expect(find.text('Import done'), findsOneWidget);
  });

  testWidgets(
    'Resume short of space shows the check; Back returns to stopped',
    (tester) async {
      api.state = _stopped();
      await controller.load();
      api.resumePlan = _plan(
        free: 1 * _gb,
        fits: false,
        needs: 600 * 1000 * 1000,
      );
      await pumpProgress(tester, UiDensity.comfortable, ColourModeDto.day);
      await tester.tap(find.byKey(const Key('importResumeButton')));
      await tester.pumpAndSettle();
      expect(controller.state, ChartImportState.checking);
      expect(find.text('Needs 600 MB more'), findsOneWidget);
      expect(api.importCalls, isNot(contains('importStart imp1')));
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      expect(controller.state, ChartImportState.stopped);
      expect(find.byType(ChartImportProgressScreen), findsOneWidget);
      expect(find.text('Import stopped'), findsOneWidget);
      expect(find.byKey(const Key('importResumeButton')), findsOneWidget);
      expect(api.importCalls, isNot(contains('importDiscard imp1')));
    },
  );

  group('the end says what the import gave', () {
    var opened = 0;
    setUp(() => opened = 0);

    Future<void> done(
      WidgetTester tester, {
      required ImportReportDto? report,
      int files = 3,
      UiDensity density = UiDensity.comfortable,
      ColourModeDto mode = ColourModeDto.day,
      bool withButton = true,
    }) async {
      api.nextPlan = _plan(files: files, bytes: files * 20000000);
      api.report = report;
      await controller.prepare(const ImportFolder());
      await controller.begin();
      api.emitImportEnded('imp1', done: true);
      await pumpHome(
        tester,
        density,
        mode,
        (_) => ChartImportProgressScreen(
          api: api,
          controller: controller,
          onProblemFiles: withButton ? () => opened++ : null,
        ),
      );
    }

    ImportReportDto report({
      int charts = 0,
      int unreadable = 0,
      String? first,
      int cancelled = 0,
    }) => ImportReportDto(
      charts: charts,
      unreadable: unreadable,
      firstUnreadable: first,
      cancelled: cancelled,
    );

    String? textOf(String key) {
      final f = find.byKey(Key(key));
      return f.evaluate().isEmpty
          ? null
          : (f.evaluate().single.widget as Text).data;
    }

    void expectPage(
      String heading, {
      String? result,
      String? noCharts,
      String? unreadable,
      String? cancelled,
    }) {
      expect(find.text(heading), findsOneWidget);
      expect(textOf('importResult'), result);
      expect(textOf('importNoCharts'), noCharts);
      expect(textOf('importUnreadable'), unreadable);
      expect(textOf('importCancelledCharts'), cancelled);
      expect(
        find.byKey(const Key('importProblemsButton')),
        unreadable == null && cancelled == null ? findsNothing : findsOneWidget,
      );
      expect(find.byKey(const Key('importDoneButton')), findsOneWidget);
    }

    for (final density in UiDensity.values) {
      group(density.name, () {
        testWidgets('charts added', (tester) async {
          await done(tester, density: density, report: report(charts: 12));
          expectPage('Import done', result: '12 charts, 60 MB added');
        });

        testWidgets('one chart added', (tester) async {
          await done(tester, density: density, report: report(charts: 1));
          expectPage('Import done', result: '1 chart, 60 MB added');
        });

        testWidgets('one damaged file', (tester) async {
          await done(
            tester,
            density: density,
            files: 1,
            report: report(unreadable: 1, first: 'broken.kap'),
          );
          expectPage(
            'No charts added',
            unreadable: 'broken.kap can’t be read.',
          );
        });

        testWidgets('some added, some unreadable', (tester) async {
          await done(
            tester,
            density: density,
            report: report(charts: 2, unreadable: 3, first: 'a.kap'),
          );
          expectPage(
            'Import done',
            result: '2 charts, 60 MB added',
            unreadable: '3 files can’t be read.',
          );
        });

        testWidgets('files with no chart', (tester) async {
          await done(tester, density: density, report: report());
          expectPage(
            'No charts added',
            noCharts: 'There are no charts in these files.',
          );
        });

        testWidgets('one file with no chart', (tester) async {
          await done(tester, density: density, files: 1, report: report());
          expectPage(
            'No charts added',
            noCharts: 'There is no chart in this file.',
          );
        });

        testWidgets('one withdrawn chart', (tester) async {
          await done(
            tester,
            density: density,
            report: report(charts: 1, cancelled: 1),
          );
          expectPage(
            'Import done',
            result: '1 chart, 60 MB added',
            cancelled: '1 chart is withdrawn by its maker.',
          );
        });

        testWidgets('two withdrawn charts', (tester) async {
          await done(
            tester,
            density: density,
            report: report(charts: 2, cancelled: 2),
          );
          expectPage(
            'Import done',
            result: '2 charts, 60 MB added',
            cancelled: '2 charts are withdrawn by their makers.',
          );
        });

        testWidgets('no report', (tester) async {
          await done(tester, density: density, report: null);
          expectPage('Import done', result: '3 files, 60 MB added');
        });

        testWidgets('Problem files opens and keeps the result', (tester) async {
          await done(
            tester,
            density: density,
            report: report(unreadable: 2, first: 'a.kap'),
          );
          await tester.tap(find.byKey(const Key('importProblemsButton')));
          await tester.pumpAndSettle();
          expect(opened, 1);
          expect(controller.state, ChartImportState.done);
        });

        testWidgets('no way to Problem files, no button', (tester) async {
          await done(
            tester,
            density: density,
            report: report(unreadable: 2, first: 'a.kap'),
            withButton: false,
          );
          expect(find.byKey(const Key('importProblemsButton')), findsNothing);
          expect(find.text('2 files can’t be read.'), findsOneWidget);
        });

        testWidgets('a long name fits a narrow phone with large text', (
          tester,
        ) async {
          tester.platformDispatcher.textScaleFactorTestValue = 2;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          final name = '${'A_very_long_chart_name_' * 6}.kap';
          await done(
            tester,
            density: density,
            report: report(unreadable: 1, first: name),
          );
          tester.view.physicalSize = const Size(360, 640);
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          final line = find.byKey(const Key('importUnreadable'));
          expect(tester.getRect(line).right, lessThanOrEqualTo(360));
          await tester.ensureVisible(find.byKey(const Key('importDoneButton')));
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
        });

        testWidgets('tap targets as Linux', (tester) async {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          final semantics = tester.ensureSemantics();
          await done(
            tester,
            density: density,
            report: report(unreadable: 2, first: 'a.kap'),
          );
          final floor = density == UiDensity.comfortable ? 48.0 : 40.0;
          await expectLater(
            tester,
            meetsGuideline(
              MinimumTapTargetGuideline(
                size: Size(floor, floor),
                link: 'CLAUDE.md: tap targets',
              ),
            ),
          );
          for (final k in const ['importProblemsButton', 'importDoneButton']) {
            expect(
              tester.getSize(find.byKey(Key(k))).height,
              greaterThanOrEqualTo(floor),
            );
          }
          semantics.dispose();
        });

        testWidgets('no white at night', (tester) async {
          await done(
            tester,
            density: density,
            mode: ColourModeDto.night,
            report: report(charts: 1, unreadable: 1, first: 'a.kap'),
          );
          await expectNoWhite(tester);
        });
      });
    }

    testWidgets('the check screen hands the way on to the progress', (
      tester,
    ) async {
      api.report = report(unreadable: 1, first: 'f0.kap');
      await pumpHome(
        tester,
        UiDensity.comfortable,
        ColourModeDto.day,
        (_) => ChartImportCheckScreen(
          api: api,
          controller: controller,
          request: const ImportFolder(),
          onProblemFiles: () => opened++,
        ),
      );
      await tester.tap(find.byKey(const Key('importButton')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      api.emitImportEnded('imp1', done: true);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('importProblemsButton')));
      expect(opened, 1);
    });
  });

  for (final (density, floor) in const [
    (UiDensity.comfortable, 48.0),
    (UiDensity.compact, 40.0),
  ]) {
    testWidgets('${density.name} as Linux: stopped screen tap targets', (
      tester,
    ) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
      final semantics = tester.ensureSemantics();
      api.state = _stopped();
      await controller.load();
      await pumpProgress(tester, density, ColourModeDto.day);
      final g = MinimumTapTargetGuideline(
        size: Size(floor, floor),
        link: 'CLAUDE.md: tap targets',
      );
      await expectLater(tester, meetsGuideline(g), reason: 'stopped');
      for (final k in const ['importResumeButton', 'importDiscardButton']) {
        expect(
          tester.getSize(find.byKey(Key(k))).height,
          greaterThanOrEqualTo(floor),
        );
      }
      await tester.tap(find.byKey(const Key('importDiscardButton')));
      await tester.pumpAndSettle();
      await expectLater(tester, meetsGuideline(g), reason: 'confirm');
      for (final k in const ['discardKeep', 'discardConfirm']) {
        expect(
          tester.getSize(find.byKey(Key(k))).height,
          greaterThanOrEqualTo(floor),
        );
      }
      semantics.dispose();
    });
  }

  for (final (density, floor) in const [
    (UiDensity.comfortable, 48.0),
    (UiDensity.compact, 40.0),
  ]) {
    testWidgets('${density.name} as Linux: tap targets are $floor px', (
      tester,
    ) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
      final semantics = tester.ensureSemantics();
      await pumpCheck(tester, density, ColourModeDto.day);
      final g = MinimumTapTargetGuideline(
        size: Size(floor, floor),
        link: 'CLAUDE.md: tap targets',
      );
      await expectLater(tester, meetsGuideline(g), reason: 'check');
      expect(
        tester.getSize(find.byKey(const Key('importButton'))).height,
        greaterThanOrEqualTo(floor),
      );
      await tester.tap(find.byKey(const Key('importButton')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      await expectLater(tester, meetsGuideline(g), reason: 'progress');
      expect(
        tester.getSize(find.byKey(const Key('importCancelButton'))).height,
        greaterThanOrEqualTo(floor),
      );
      api.emitImportEnded('imp1', done: true);
      await tester.pumpAndSettle();
      await expectLater(tester, meetsGuideline(g), reason: 'result');
      semantics.dispose();
    });
  }
}

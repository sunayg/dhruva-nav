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

import 'fakes/fake_chart_import_platform.dart';
import 'fakes/fake_engine_api.dart';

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

  Future<void> pumpProgressLater(WidgetTester tester) =>
      pumpProgress(tester, UiDensity.comfortable, ColourModeDto.day);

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
        expect(api.importCalls, isNot(contains('importFile 0')));
        expect(controller.state, ChartImportState.checking);
      });

      testWidgets('progress_shows_bar_file_time_left_and_cancel', (
        tester,
      ) async {
        final gate = Completer<void>();
        api.onImportFile = (id, i, fd) => gate.future;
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
        expect(find.byKey(const Key('importFile')), findsOneWidget);
        expect(find.text('f0.kap'), findsOneWidget);
        // 100 MB/s, 1000 MB left: 10 s.
        expect(find.text('Less than a minute left'), findsOneWidget);
        expect(find.byKey(const Key('importCancelButton')), findsOneWidget);
        if (mode == ColourModeDto.night) await expectNoWhite(tester);
        gate.complete();
        await tester.pumpAndSettle();
      });

      testWidgets('cancel_calls_abort_and_says_nothing_added', (tester) async {
        final gate = Completer<void>();
        api.onImportFile = (id, i, fd) async {
          await gate.future;
          throw const BridgeError(
            kind: BridgeErrorKind.importCancelled,
            message: 'cancelled',
          );
        };
        await controller.prepare(const ImportFolder());
        unawaited(controller.begin());
        await pumpProgress(tester, density, mode);
        await tester.tap(find.byKey(const Key('importCancelButton')));
        await tester.pump();
        expect(api.importCalls, contains('importCancel'));
        gate.complete();
        await tester.pumpAndSettle();
        expect(api.importCalls, contains('importAbort'));
        expect(find.text('Import cancelled'), findsOneWidget);
        expect(
          find.text('Nothing from this import was added.'),
          findsOneWidget,
        );
        if (mode == ColourModeDto.night) await expectNoWhite(tester);
      });

      testWidgets('leaving_progress_keeps_import_running', (tester) async {
        final gate = Completer<void>();
        api.onImportFile = (id, i, fd) => gate.future;
        await controller.prepare(const ImportFolder());
        unawaited(controller.begin());
        await pumpProgress(tester, density, mode);
        await tester.tap(find.byKey(const Key('backButton')));
        await tester.pumpAndSettle();
        expect(find.byType(ChartImportProgressScreen), findsNothing);
        expect(controller.state, ChartImportState.copying);
        expect(api.importCalls, isNot(contains('importCancel')));
        expect(api.importCalls, isNot(contains('importAbort')));
        gate.complete();
        await tester.pumpAndSettle();
        expect(controller.state, ChartImportState.done);
      });

      testWidgets('failed_files_named_in_result', (tester) async {
        api.importFileErrors[1] = const BridgeError(
          kind: BridgeErrorKind.importBadFile,
          message: 'f1.kap: read failed',
        );
        await controller.prepare(const ImportFolder());
        await controller.begin();
        await pumpProgress(tester, density, mode);
        expect(find.text('Import stopped'), findsOneWidget);
        expect(find.textContaining('f1.kap'), findsWidgets);
        expect(
          find.text('Nothing from this import was added.'),
          findsOneWidget,
        );
        if (mode == ColourModeDto.night) await expectNoWhite(tester);
      });
    });
  }

  /// Copy runs out of room: screen C shows the check for the new plan.
  Future<void> noRoomOnScreenC(WidgetTester tester, ImportPlanDto next) async {
    await controller.prepare(const ImportFolder());
    await pumpProgressLater(tester);
    api.importFileErrors[0] = const BridgeError(
      kind: BridgeErrorKind.importNoRoom,
      message: 'not enough free space',
    );
    api.nextPlan = next;
    unawaited(controller.begin());
    await tester.pumpAndSettle();
  }

  testWidgets('no room mid-copy shows Needs X more on the check', (
    tester,
  ) async {
    await noRoomOnScreenC(
      tester,
      _plan(free: 1 * _gb, fits: false, needs: 600 * 1000 * 1000),
    );
    expect(controller.state, ChartImportState.checking);
    expect(find.byType(ChartImportProgressScreen), findsOneWidget);
    expect(find.text('Needs 600 MB more'), findsOneWidget);
    expect(find.text('Free space now'), findsOneWidget);
    expect(
      tester
          .widget<FilledButton>(find.byKey(const Key('importButton')))
          .onPressed,
      isNull,
    );
    expect(find.text('Not enough free space any more.'), findsNothing);
  });

  testWidgets('no room, but the new plan fits: Import is enabled', (
    tester,
  ) async {
    await noRoomOnScreenC(tester, _plan());
    expect(find.text('Import'), findsOneWidget);
    expect(
      tester
          .widget<FilledButton>(find.byKey(const Key('importButton')))
          .onPressed,
      isNotNull,
    );
  });

  testWidgets('Back from the no-room check clears the controller', (
    tester,
  ) async {
    await noRoomOnScreenC(
      tester,
      _plan(free: 1 * _gb, fits: false, needs: 600 * 1000 * 1000),
    );
    await tester.tap(find.byKey(const Key('backButton')));
    await tester.pumpAndSettle();
    expect(controller.state, ChartImportState.idle);
    expect(api.importCalls.last, 'importAbort');
    api.importFileErrors.clear();
    api.nextPlan = _plan();
    expect(
      await controller.prepare(const ImportFolder()),
      ChartImportPrepare.ready,
    );
  });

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
    final gate = Completer<void>();
    api.onImportFile = (id, i, fd) => gate.future;
    await pumpCheck(tester, UiDensity.comfortable, ColourModeDto.day);
    await tester.tap(find.byKey(const Key('importButton')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.byType(ChartImportProgressScreen), findsOneWidget);
    expect(controller.state, ChartImportState.copying);
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('Import done'), findsOneWidget);
  });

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
      final gate = Completer<void>();
      api.onImportFile = (id, i, fd) => gate.future;
      await tester.tap(find.byKey(const Key('importButton')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      await expectLater(tester, meetsGuideline(g), reason: 'progress');
      expect(
        tester.getSize(find.byKey(const Key('importCancelButton'))).height,
        greaterThanOrEqualTo(floor),
      );
      gate.complete();
      await tester.pumpAndSettle();
      await expectLater(tester, meetsGuideline(g), reason: 'result');
      semantics.dispose();
    });
  }
}

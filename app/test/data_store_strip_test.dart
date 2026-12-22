// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/data_store_strip.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';

const _broken = DataStoreErrorDto(
  message:
      'Marks, routes and tracks could not be opened: file is not a database. '
      'The file has not been changed.',
  canStartNew: true,
);
const _locked = DataStoreErrorDto(
  message:
      'Marks, routes and tracks could not be opened: database is locked. '
      'The file has not been changed.',
  canStartNew: false,
);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pumpStrip(
    WidgetTester tester,
    DataStoreErrorDto error,
    VoidCallback onStartNew, {
    UiDensity density = UiDensity.comfortable,
    ColourModeDto mode = ColourModeDto.day,
    Size size = const Size(800, 1600),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: Scaffold(
          body: Column(
            children: [DataStoreStrip(error: error, onStartNew: onStartNew)],
          ),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  testWidgets('strip_shows_message_and_button_when_can_start_new', (
    tester,
  ) async {
    await pumpStrip(tester, _broken, () {});
    expect(find.text(_broken.message), findsOneWidget);
    expect(find.text('Start a new data file'), findsOneWidget);
  });

  testWidgets('no_button_when_locked', (tester) async {
    await pumpStrip(tester, _locked, () {});
    expect(find.text(_locked.message), findsOneWidget);
    expect(find.text('Start a new data file'), findsNothing);
  });

  testWidgets('button_asks_before_starting', (tester) async {
    var calls = 0;
    await pumpStrip(tester, _broken, () => calls++);
    await tester.tap(find.text('Start a new data file'));
    await tester.pumpAndSettle();
    expect(
      find.text('Start a new data file? The old one is kept as a .bad copy.'),
      findsOneWidget,
    );
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(calls, 0);

    await tester.tap(find.text('Start a new data file'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Yes'));
    await tester.pumpAndSettle();
    expect(calls, 1);
  });

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      testWidgets('strip_in_${density.name}${linux ? '_as_linux' : ''}', (
        tester,
      ) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        // A narrow, short screen with a long message: no overflow.
        await pumpStrip(
          tester,
          _broken,
          () {},
          density: density,
          size: const Size(360, 640),
        );
        expect(tester.takeException(), isNull);
        final size = tester.getSize(find.byKey(const Key('dataStoreStartNew')));
        final floor = density == UiDensity.comfortable ? 48.0 : 40.0;
        expect(size.height, greaterThanOrEqualTo(floor));
        expect(size.width, greaterThanOrEqualTo(floor));
        expect(tester.getSize(find.byType(DataStoreStrip)).width, 360);
      });
    }
  }

  testWidgets('night_mode_has_no_white', (tester) async {
    await pumpStrip(tester, _broken, () {}, mode: ColourModeDto.night);
    bool white(Color c) => c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5;
    final strip = find.byType(DataStoreStrip);
    for (final w in tester.widgetList<Material>(
      find.descendant(of: strip, matching: find.byType(Material)),
    )) {
      expect(white(w.color ?? const Color(0xFF000000)), isFalse);
    }
    for (final t in tester.widgetList<Text>(
      find.descendant(of: strip, matching: find.byType(Text)),
    )) {
      final c = DefaultTextStyle.of(tester.element(find.byWidget(t))).style
          .merge(t.style)
          .color;
      expect(white(c ?? const Color(0xFF000000)), isFalse);
    }
    await tester.tap(find.text('Start a new data file'));
    await tester.pumpAndSettle();
    final dialog = tester.widget<Material>(
      find
          .descendant(
            of: find.byType(AlertDialog),
            matching: find.byType(Material),
          )
          .first,
    );
    expect(white(dialog.color ?? const Color(0xFF000000)), isFalse);
  });

  group('on the chart screen', () {
    Future<void> pumpApp(WidgetTester tester) async {
      await tester.pumpWidget(DhruvaApp(api: api));
      await tester.pump(const Duration(milliseconds: 100));
    }

    testWidgets('strip_follows_the_engine_and_start_new_clears_it', (
      tester,
    ) async {
      api.dataStoreErrorValue = _broken;
      await pumpApp(tester);
      expect(find.byType(DataStoreStrip), findsOneWidget);

      await tester.tap(find.text('Start a new data file'));
      await tester.pumpAndSettle();
      expect(api.startNewDataFileCalls, 0);
      await tester.tap(find.text('Yes'));
      await tester.pumpAndSettle();
      expect(api.startNewDataFileCalls, 1);
      expect(find.byType(DataStoreStrip), findsNothing);

      // A later failure shows again, from the event alone.
      api.setDataStoreError(_locked);
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.text(_locked.message), findsOneWidget);
    });

    testWidgets('a_failed_start_new_is_told', (tester) async {
      api.dataStoreErrorValue = _broken;
      api.startNewDataFileError = const BridgeError(
        kind: BridgeErrorKind.store,
        message: 'disk full',
      );
      await pumpApp(tester);
      await tester.tap(find.text('Start a new data file'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Yes'));
      await tester.pumpAndSettle();
      expect(find.text('disk full'), findsOneWidget);
      expect(find.byType(DataStoreStrip), findsOneWidget);
    });

    testWidgets('follow_note_shown_once', (tester) async {
      api.followNoteText = 'Following Harbour run (restored)';
      api.dataNoticeText =
          'Marks, routes and tracks file was missing; a new one was started.';
      await pumpApp(tester);
      expect(
        find.textContaining('Following Harbour run (restored)'),
        findsOneWidget,
      );
      expect(
        find.textContaining(
          'Marks, routes and tracks file was missing; a new one was started.',
        ),
        findsOneWidget,
      );
      // Gone after it times out, and not shown again by later events.
      await tester.pump(const Duration(seconds: 1));
      await tester.pump(const Duration(seconds: 10));
      await tester.pumpAndSettle();
      api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
      await tester.pump(const Duration(milliseconds: 100));
      expect(
        find.textContaining('Following Harbour run (restored)'),
        findsNothing,
      );
    });
  });
}

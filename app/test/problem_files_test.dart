// SPDX-License-Identifier: GPL-3.0-or-later

// Problem files: the charts that failed, grouped by the engine's kind, in
// plain words, with the raw text under Details and Try again.

import 'dart:async';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/problem_files_page.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'helpers/charts_deps.dart';

ChartErrorDto problem(
  String path,
  ChartProblemDto kind, {
  String message = 'raw engine words',
}) => ChartErrorDto(
  path: path,
  message: message,
  noAccess: kind == ChartProblemDto.noAccess,
  kind: kind,
);

/// Holds a rebuild open until the test lets it end.
class _SlowApi extends FakeEngineApi {
  Completer<void>? hold;

  @override
  Future<List<ChartErrorDto>> rebuildChartList() async {
    await hold?.future;
    return super.rebuildChartList();
  }
}

class _FailingApi extends FakeEngineApi {
  @override
  Future<List<ChartErrorDto>> rebuildChartList() async =>
      throw const BridgeError(
        kind: BridgeErrorKind.store,
        message: 'disk full',
      );
}

void main() {
  late ChartsFixture f;

  setUp(() => f = ChartsFixture());
  tearDown(() => f.close());

  Finder key(String k) => find.byKey(Key(k));

  Future<void> open(
    WidgetTester tester, {
    FakeEngineApi? api,
    bool android = false,
    UiDensity density = UiDensity.comfortable,
    ColourModeDto mode = ColourModeDto.day,
    Size view = const Size(800, 2400),
    double textScale = 1,
  }) {
    return pumpPushed(
      tester,
      ProblemFilesPage(
        deps: f.deps(android: android, engine: api),
      ),
      density: density,
      mode: mode,
      view: view,
      textScale: textScale,
    );
  }

  List<ChartErrorDto> oneOfEach() => [
    for (final k in ChartProblemDto.values.reversed)
      problem('/charts/Harbour/${k.name}.000', k),
  ];

  testWidgets('one group per kind, in order, with what to do', (tester) async {
    f.api.chartErrorList = oneOfEach();
    await open(tester);
    const words = {
      'Partly damaged':
          'These charts show, but parts can be missing. Get a new copy before '
          'you sail by them.',
      'Can’t be read':
          'Damaged or cut short, so they are left out. Copy or download them '
          'again.',
      'Not supported':
          'Dhruva can’t read this kind of chart, so they are left out.',
      'Withdrawn':
          'The chart maker has cancelled these charts, so they are left out. '
          'Get the new ones.',
      'Update not used':
          'The chart shows, but without this update. Get a new copy.',
      'Not found': 'If they are on a memory card, put the card back in.',
      'No access': 'Dhruva is not allowed to read these.',
      'Something else': 'Look under Details.',
    };
    var above = 0.0;
    for (final MapEntry(:key, :value) in words.entries) {
      expect(find.text(value), findsOneWidget);
      final y = tester.getTopLeft(find.text(key)).dy;
      expect(y, greaterThan(above), reason: key);
      above = y;
    }
    expect(find.text('unreadable.000'), findsOneWidget);
    expect(find.text('In Harbour'), findsNWidgets(8));
  });

  testWidgets('paths and engine words are only under Details', (tester) async {
    f.api.chartErrorList = [
      problem('/charts/Harbour/a.kap', ChartProblemDto.unreadable),
    ];
    await open(tester);
    expect(find.textContaining('/charts/'), findsNothing);
    expect(find.textContaining('raw engine words'), findsNothing);
    await tester.tap(key('problemDetails'));
    await tester.pumpAndSettle();
    expect(
      find.text('/charts/Harbour/a.kap\nraw engine words'),
      findsOneWidget,
    );
  });

  testWidgets('a path that is empty or a folder makes a sensible row', (
    tester,
  ) async {
    f.api.chartErrorList = [
      problem('', ChartProblemDto.other),
      problem('/storage/card', ChartProblemDto.missing),
      problem('/card', ChartProblemDto.missing),
    ];
    await open(tester);
    expect(find.text('Chart folder'), findsOneWidget);
    expect(find.text('card'), findsNWidgets(2));
    expect(find.text('In storage'), findsOneWidget);
    expect(find.text('In '), findsNothing);
  });

  testWidgets('a folder with its own row is left out on Android only', (
    tester,
  ) async {
    f.api.dirs = ['/old'];
    f.api.chartErrorList = [
      problem('/old', ChartProblemDto.noAccess),
      problem('/other/a.kap', ChartProblemDto.noAccess),
    ];
    expect(problemsOf(f.api, android: false), hasLength(2));
    expect(problemsOf(f.api, android: true).map((e) => e.path), [
      '/other/a.kap',
    ]);
    await open(tester, android: true);
    expect(find.text('old'), findsNothing);
    expect(find.text('a.kap'), findsOneWidget);
  });

  testWidgets('no problems says so', (tester) async {
    await open(tester);
    expect(find.text('All your charts can be read.'), findsOneWidget);
    expect(key('tryAgainButton'), findsNothing);
    expect(key('problemDetails'), findsNothing);
  });

  testWidgets('Try again reads once, off meanwhile, and shows the result', (
    tester,
  ) async {
    final api = _SlowApi()..hold = Completer<void>();
    addTearDown(api.close);
    api.chartErrorList = [problem('/c/a.kap', ChartProblemDto.unreadable)];
    await open(tester, api: api);
    await tester.tap(key('tryAgainButton'));
    await tester.pump();
    expect(find.text('Reading charts…'), findsOneWidget);
    await tester.tap(key('tryAgainButton'));
    api.chartErrorList = [];
    api.hold!.complete();
    await tester.pumpAndSettle();
    expect(api.rebuildChartListCalls, 1);
    expect(find.text('All your charts can be read.'), findsOneWidget);
    expect(find.text('Reading charts…'), findsNothing);
  });

  testWidgets('leaving while it reads is no error', (tester) async {
    final api = _SlowApi()..hold = Completer<void>();
    addTearDown(api.close);
    api.chartErrorList = [problem('/c/a.kap', ChartProblemDto.unreadable)];
    await open(tester, api: api);
    await tester.tap(key('tryAgainButton'));
    await tester.tap(key('backButton'));
    await tester.pumpAndSettle();
    api.hold!.complete();
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
  });

  testWidgets('a failed Try again says why and keeps the list', (tester) async {
    final api = _FailingApi();
    addTearDown(api.close);
    api.chartErrorList = [problem('/c/a.kap', ChartProblemDto.unreadable)];
    await open(tester, api: api);
    await tester.tap(key('tryAgainButton'));
    await tester.pumpAndSettle();
    expect(find.text('disk full'), findsOneWidget);
    expect(find.text('a.kap'), findsOneWidget);
    await tester.tap(key('tryAgainButton'));
    await tester.pumpAndSettle();
  });

  testWidgets('a chart found damaged later appears', (tester) async {
    await open(tester);
    f.api.chartErrorList = [problem('/c/a.000', ChartProblemDto.partlyDamaged)];
    chartsChanged(f.api);
    await tester.pumpAndSettle();
    expect(find.text('Partly damaged'), findsOneWidget);
  });

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      for (final mode in ColourModeDto.values) {
        testWidgets(
          'large text on a phone: ${density.name} ${mode.name} linux=$linux',
          (tester) async {
            debugDefaultTargetPlatformOverride = linux
                ? TargetPlatform.linux
                : TargetPlatform.android;
            f.api.chartErrorList = oneOfEach();
            await open(
              tester,
              density: density,
              mode: mode,
              view: const Size(360, 640),
              textScale: 2,
            );
            expect(tester.takeException(), isNull);
            // Try again stays pinned on screen.
            final floor = density == UiDensity.comfortable ? 48.0 : 40.0;
            final button = tester.getRect(key('tryAgainButton'));
            expect(button.height, greaterThanOrEqualTo(floor));
            expect(button.bottom, lessThanOrEqualTo(640));
            await tester.scrollUntilVisible(
              key('problemDetails'),
              200,
              scrollable: find.byType(Scrollable).first,
            );
            expect(
              tester.getSize(key('problemDetails')).height,
              greaterThanOrEqualTo(floor),
            );
            await tester.tap(key('problemDetails'));
            await tester.pumpAndSettle();
            expect(tester.takeException(), isNull);
            debugDefaultTargetPlatformOverride = null;
          },
        );
      }
    }
  }
}

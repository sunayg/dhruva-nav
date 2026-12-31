// SPDX-License-Identifier: GPL-3.0-or-later

/// The anchor alarm and man overboard screens in a large window: the figures
/// grow and sit in the middle, the buttons stay as they are, and a phone's
/// screens do not change.
library;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/test_view.dart';

const _boat = LatLonDto(lat: 15, lon: 73.8);

const _dragging = AnchorStateDto(
  kind: AnchorStateKind.dragging,
  isAlarm: true,
  distanceM: 63,
  bearingDeg: 48,
);

const _mob = MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'm1',
      number: 1,
      pressedAtMs: 1766000000000,
      pos: LatLonDto(lat: 15.02, lon: 73.8),
      placedByHand: false,
      movedByHand: false,
      simulated: false,
    ),
  ],
  targetId: 'm1',
  guidance: MobGuidanceDto(
    distanceNm: 0.42,
    bearingDeg: 247,
    boat: _boat,
    cogDeg: 90,
    sogKn: 4,
  ),
  causes: [MobCauseDto(kind: MobCauseKind.press, acknowledged: true)],
  sounding: false,
  elapsedS: 125,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

void main() {
  late FakeEngineApi api;

  setUp(() {
    api = FakeEngineApi();
    api.boat = true;
    api.fix = const PositionFixDto(
      pos: _boat,
      sogKn: 0,
      accuracyM: 5,
      timeMs: 1766000000000,
      source: FixSourceDto.device,
    );
    api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
    api.anchor = const AnchorStateDto(
      kind: AnchorStateKind.watching,
      isAlarm: false,
      distanceM: 5,
      bearingDeg: 0,
    );
  });
  tearDown(() => api.close());

  final stop = find.byKey(const Key('stopAlarmButton'));
  final drawing = find.byKey(const Key('anchorDrawing'));
  final arrow = find.byKey(const Key('mobArrow'));
  final chart = find.byKey(const Key('mobChartButton'));
  final clear = find.byKey(const Key('mobClearButton'));

  Future<void> tick(WidgetTester tester) async {
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> app(
    WidgetTester tester,
    Size size, {
    UiSize ui = UiSize.compact,
    double textScale = 1,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      DhruvaApp(
        key: UniqueKey(),
        initialChartView: testView,
        api: api,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
        initialSize: ui,
      ),
    );
    await tick(tester);
  }

  Future<void> alarm(WidgetTester tester) async {
    api.emitAnchor(_dragging);
    await tick(tester);
    expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
  }

  Future<void> overboard(WidgetTester tester) async {
    api.emitMob(_mob);
    await tick(tester);
    expect(find.byKey(const Key('mobScreen')), findsOneWidget);
  }

  double font(WidgetTester tester, String t) =>
      tester.widget<Text>(find.text(t)).style!.fontSize!;

  for (final ui in [UiSize.compact, UiSize.comfortable]) {
    group(ui.name, () {
      testWidgets('anchor figures grow and sit in the middle', (tester) async {
        await app(tester, const Size(800, 1200), ui: ui);
        await alarm(tester);
        final small = font(tester, '63 m');
        final smallTitle = font(tester, 'ANCHOR DRAGGING');
        final stopSize = tester.getSize(stop).height;

        for (final size in const [Size(1366, 768), Size(1920, 1080)]) {
          await app(tester, size, ui: ui);
          await alarm(tester);
          expect(tester.takeException(), isNull);
          expect(font(tester, '63 m'), greaterThan(small * 1.3));
          expect(font(tester, 'ANCHOR DRAGGING'), greaterThan(smallTitle));
          expect(tester.getSize(drawing).height, greaterThan(300));
          final both = tester
              .getRect(drawing)
              .expandToInclude(tester.getRect(find.text('40 m')));
          expect(both.center.dx, closeTo(size.width / 2, size.width * 0.08));
          // In the middle of the room above Stop.
          expect(
            both.center.dy,
            closeTo(tester.getRect(stop).top / 2, size.height * 0.1),
          );
          // Clear space between them; the test font is so wide that the
          // second may go under the first.
          final first = tester.getRect(find.text('63 m'));
          final second = tester.getRect(find.text('40 m'));
          expect(
            second.left - first.right > 40 || second.top >= first.bottom,
            isTrue,
          );
          expect(tester.getSize(stop).height, stopSize);
          expect(
            tester.getRect(find.text('63 m')).bottom,
            lessThan(tester.getRect(stop).top),
          );
        }
      });

      testWidgets('MOB figures grow', (tester) async {
        api.mob = _mob;
        await app(tester, const Size(800, 1200), ui: ui);
        await overboard(tester);
        final small = font(tester, '0.42 nm');
        final smallArrow = tester.getSize(arrow).height;
        final chartHeight = tester.getSize(chart).height;

        for (final size in const [Size(1366, 768), Size(1920, 1080)]) {
          await app(tester, size, ui: ui);
          await overboard(tester);
          expect(tester.takeException(), isNull);
          expect(font(tester, '0.42 nm'), greaterThan(small * 1.3));
          expect(
            tester.getSize(arrow).height,
            greaterThanOrEqualTo(smallArrow),
          );
          expect(tester.getSize(chart).height, chartHeight);
          expect(chart.hitTestable(), findsOneWidget);
          final title = tester.getCenter(find.text('MAN OVERBOARD'));
          expect(title.dx, closeTo(size.width / 2, 2));
        }
      });

      testWidgets('large text: nothing cut, buttons in view', (tester) async {
        const sizes = [Size(1366, 768), Size(1920, 1080)];
        for (final size in sizes) {
          await app(tester, size, ui: ui, textScale: 2);
          await alarm(tester);
          expect(tester.takeException(), isNull);
          expect(stop.hitTestable(), findsOneWidget);
        }
        for (final size in sizes) {
          await app(tester, size, ui: ui, textScale: 2);
          await overboard(tester);
          expect(tester.takeException(), isNull);
          expect(chart.hitTestable(), findsOneWidget);
        }
      });
    });
  }

  testWidgets('phone screens do not grow', (tester) async {
    for (final size in const [Size(412, 915), Size(915, 412)]) {
      await app(tester, size, ui: UiSize.comfortable);
      await alarm(tester);
      expect(font(tester, 'ANCHOR DRAGGING'), 40);
      final s = size.width > 600 && size.height >= 480;
      expect(font(tester, '63 m'), s ? 64 : 48);
      await app(tester, size, ui: UiSize.comfortable);
      await overboard(tester);
      expect(font(tester, '0.42 nm'), 48);
    }
  });

  testWidgets('Clear MOB is a stadium', (tester) async {
    await app(tester, const Size(412, 915));
    await overboard(tester);
    final box = tester.widget<Container>(clear);
    expect((box.decoration! as ShapeDecoration).shape, isA<StadiumBorder>());
  });

  testWidgets('alarm buttons use the theme typeface', (tester) async {
    await app(tester, const Size(412, 915));
    await alarm(tester);
    String? family(Finder button) => tester
        .widget<FilledButton>(button)
        .style!
        .textStyle!
        .resolve({})!
        .fontFamily;
    final want = Theme.of(tester.element(stop))
        .textTheme
        .titleLarge!
        .fontFamily;
    expect(want, isNotNull);
    expect(family(stop), want);
    await tester.tap(stop);
    await tester.pumpAndSettle();
    for (final k in [
      'rearmSameButton',
      'rearmHereButton',
      'closeAlarmButton',
    ]) {
      final b = tester.widget<OutlinedButton>(find.byKey(Key(k)));
      expect(b.style!.textStyle!.resolve({})!.fontFamily, want, reason: k);
    }
  });
}

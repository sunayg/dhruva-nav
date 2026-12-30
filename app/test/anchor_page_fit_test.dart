// SPDX-License-Identifier: GPL-3.0-or-later

// The Anchor page fits a laptop: Drop anchor and Turn off are whole without
// scrolling, and their labels are never cut.

import 'dart:io';

import 'package:dhruva/anchor/anchor_sheet.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart' show UiDensity, UiSize;
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';

const _turnOffSays = 'Turn the anchor watch off';

/// The real letters: the test font's are all square, far wider.
Future<void> loadRoboto() async {
  final root = Platform.environment['FLUTTER_ROOT'];
  if (root == null) return;
  final loader = FontLoader('Roboto');
  for (final w in ['Regular', 'Medium', 'Bold', 'Black']) {
    final f = File('$root/bin/cache/artifacts/material_fonts/Roboto-$w.ttf');
    if (f.existsSync()) {
      loader.addFont(Future.value(ByteData.sublistView(f.readAsBytesSync())));
    }
  }
  await loader.load();
}

void main() {
  setUpAll(loadRoboto);
  late FakeEngineApi api;
  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> openPage(
    WidgetTester tester, {
    required Size size,
    required UiSize ui,
    double textScale = 1,
    bool following = false,
  }) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = size;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    api.boat = true;
    api.fix = const PositionFixDto(
      pos: LatLonDto(lat: 18.92, lon: 72.83),
      sogKn: 0,
      accuracyM: 5,
      timeMs: 1766000000000,
      source: FixSourceDto.simulator,
    );
    // The SIMULATOR banner and a followed route's line are up too.
    api.simulating.value = true;
    api.routes['r1'] = const RouteDto(
      id: 'r1',
      name: 'Harbour run',
      points: [
        WaypointDto(id: 'a', name: 'A', pos: LatLonDto(lat: 18.9, lon: 72.8)),
        WaypointDto(id: 'b', name: 'B', pos: LatLonDto(lat: 19.0, lon: 72.9)),
      ],
    );
    if (following) api.activeId = 'r1';
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
        initialSize: ui,
        initialChartView: testView,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    // The instrument strip on the chart is a few px too wide on a phone at
    // twice the text size (not this page's doing).
    if (textScale >= 2) tester.takeException();
    // A wide window has the menu in its sidebar.
    if (!tester.any(find.byKey(const Key('menuPlace_anchor')))) {
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
    }
    final row = find.byKey(const Key('menuPlace_anchor'));
    await tester.ensureVisible(row);
    await tester.pumpAndSettle();
    await tester.tap(row);
    await tester.pumpAndSettle();
  }

  /// [key]'s button is on the screen, whole inside the page's list, and can
  /// be tapped, without scrolling.
  void wholeAsItIs(WidgetTester tester, Key key) {
    final button = find.byKey(key);
    expect(button, findsOneWidget);
    expect(button.hitTestable(), findsOneWidget);
    final view = tester.getRect(
      find.ancestor(of: button, matching: find.byType(ListView)).first,
    );
    final r = tester.getRect(button);
    final over = r.bottom - view.bottom;
    expect(over, lessThanOrEqualTo(0.5), reason: 'cut off by $over px');
    expect(r.top, greaterThanOrEqualTo(view.top - 0.5));
  }

  void labelWhole(WidgetTester tester, Key key, String label) {
    final button = find.byKey(key);
    final text = find.descendant(of: button, matching: find.text(label));
    expect(text, findsOneWidget);
    final paragraph = tester.renderObject<RenderParagraph>(
      find.descendant(of: text, matching: find.byType(RichText)),
    );
    expect(paragraph.didExceedMaxLines, isFalse);
    final r = tester.getRect(button);
    final t = tester.getRect(text);
    expect(r.top, lessThanOrEqualTo(t.top + 0.5), reason: '$r $t');
    expect(r.bottom, greaterThanOrEqualTo(t.bottom - 0.5), reason: '$r $t');
    expect(r.left, lessThanOrEqualTo(t.left + 0.5), reason: '$r $t');
    expect(r.right, greaterThanOrEqualTo(t.right - 0.5), reason: '$r $t');
    expect(
      paragraph.size.height,
      greaterThanOrEqualTo(
        paragraph.getMinIntrinsicHeight(paragraph.size.width) - 0.5,
      ),
    );
  }

  Future<void> scrollTo(WidgetTester tester, Key key) async {
    await tester.scrollUntilVisible(
      find.byKey(key),
      80,
      scrollable: find
          .descendant(
            of: find.byType(AnchorSheet),
            matching: find.byType(Scrollable),
          )
          .first,
    );
    await tester.ensureVisible(find.byKey(key));
    await tester.pumpAndSettle();
  }

  const drop = Key('dropAnchorButton');
  const lift = Key('liftAnchorButton');

  Future<void> dropIt(WidgetTester tester) async {
    await tester.tap(find.byKey(drop));
    await tester.pumpAndSettle();
    expect(api.arms, hasLength(1));
    api.emitAnchor(
      const AnchorStateDto(
        kind: AnchorStateKind.watching,
        isAlarm: false,
        distanceM: 12,
        bearingDeg: 90,
      ),
    );
    await tester.pumpAndSettle();
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    final sizes = DhruvaSizes.forDensity(
      ui == UiSize.compact ? UiDensity.compact : UiDensity.comfortable,
    );

    testWidgets('laptop_shows_both_buttons_whole_${ui.name}', (tester) async {
      await openPage(
        tester,
        size: const Size(1366, 768),
        ui: ui,
        following: true,
      );
      expect(find.textContaining('the alarm only sounds'), findsOneWidget);
      expect(find.byKey(const Key('followLine')), findsOneWidget);
      wholeAsItIs(tester, drop);
      labelWhole(tester, drop, 'Drop anchor');
      expect(
        tester.getSize(find.byKey(drop)).height,
        greaterThanOrEqualTo(sizes.button),
      );
      final semantics = tester.ensureSemantics();
      await dropIt(tester);
      wholeAsItIs(tester, lift);
      labelWhole(tester, lift, 'Turn off');
      expect(
        tester.getSize(find.byKey(lift)).height,
        greaterThanOrEqualTo(sizes.button),
      );
      // It stands alone, so it is under the line that says the watch is on,
      // and a screen reader hears what it turns off.
      expect(find.textContaining('Watching'), findsWidgets);
      expect(
        tester.getRect(find.byKey(lift)).top,
        greaterThanOrEqualTo(
          tester.getRect(find.byKey(const Key('anchorStatus'))).bottom,
        ),
      );
      expect(find.bySemanticsLabel(_turnOffSays), findsOneWidget);
      semantics.dispose();
      debugDefaultTargetPlatformOverride = null;
    });

    for (final size in const [Size(360, 640), Size(640, 360)]) {
      for (final scale in const [1.0, 1.3, 2.0]) {
        final at =
            '${ui.name}_${size.width.toInt()}x${size.height.toInt()}_x$scale';
        testWidgets('small_window_reaches_both_buttons_$at', (tester) async {
          await openPage(tester, size: size, ui: ui, textScale: scale);
          await scrollTo(tester, drop);
          expect(find.byKey(drop).hitTestable(), findsOneWidget);
          labelWhole(tester, drop, 'Drop anchor');
          await dropIt(tester);
          await scrollTo(tester, lift);
          expect(find.byKey(lift).hitTestable(), findsOneWidget);
          labelWhole(tester, lift, 'Turn off');
          expect(tester.takeException(), isNull);
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }

    for (final scale in const [1.3, 2.0]) {
      testWidgets('laptop_large_text_labels_whole_${ui.name}_x$scale', (
        tester,
      ) async {
        await openPage(
          tester,
          size: const Size(1366, 768),
          ui: ui,
          textScale: scale,
        );
        await scrollTo(tester, drop);
        labelWhole(tester, drop, 'Drop anchor');
        await dropIt(tester);
        await scrollTo(tester, lift);
        labelWhole(tester, lift, 'Turn off');
        expect(tester.takeException(), isNull);
        debugDefaultTargetPlatformOverride = null;
      });
    }
  }
}

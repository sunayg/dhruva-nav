// SPDX-License-Identifier: GPL-3.0-or-later

// Back in the app, the "last one at" strip waits a moment for a fix before
// it says the position is old; nothing else waits, and a strip that was
// there stays.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

final _strip = find.textContaining('NO GPS POSITION — last one at');
final _oldBoat = find.byKey(const Key('boatOld'));

PositionFixDto _fix() => PositionFixDto(
  pos: const LatLonDto(lat: 18.9, lon: 72.8),
  sogKn: 5,
  cogDeg: 45,
  accuracyM: 5,
  timeMs: DateTime(2026, 12, 30, 14, 32).millisecondsSinceEpoch,
  source: FixSourceDto.device,
);

void main() {
  late FakeEngineApi api;
  late ValueNotifier<GpsOff?> gpsOff;
  setUp(() {
    api = FakeEngineApi();
    gpsOff = ValueNotifier(null);
  });
  tearDown(() => api.close());

  Future<void> tick(WidgetTester tester, [int ms = 100]) async {
    await tester.pump(Duration(milliseconds: ms));
    await tester.pump();
  }

  Future<void> start(WidgetTester tester) async {
    tester.view.physicalSize = const Size(411, 914);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(DhruvaApp(api: api, gpsOff: gpsOff));
    await tick(tester);
    api.emitFix(_fix());
    await tick(tester);
  }

  void leave(WidgetTester tester) {
    for (final s in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.paused,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(s);
    }
  }

  void comeBack(WidgetTester tester) {
    for (final s in [
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(s);
    }
  }

  testWidgets('with no fix after resume the strip comes at 5 s', (
    tester,
  ) async {
    await start(tester);
    leave(tester);
    comeBack(tester);
    api.emitPositionOld();
    await tick(tester);
    expect(_strip, findsNothing);
    // Everything else that goes by age says so at once.
    expect(_oldBoat, findsOneWidget);
    await tick(tester, 4700);
    expect(_strip, findsNothing);
    await tick(tester, 300);
    expect(_strip, findsOneWidget);
  });

  testWidgets('a fix at 2 s: never shown', (tester) async {
    await start(tester);
    leave(tester);
    comeBack(tester);
    api.emitPositionOld();
    await tick(tester, 2000);
    expect(_strip, findsNothing);
    api.emitFix(_fix());
    await tick(tester, 4000);
    expect(_strip, findsNothing);
    // Old again later: at once.
    api.emitPositionOld();
    await tick(tester);
    expect(_strip, findsOneWidget);
  });

  testWidgets('old before the pause: no wait', (tester) async {
    await start(tester);
    api.emitPositionOld();
    await tick(tester);
    expect(_strip, findsOneWidget);
    leave(tester);
    comeBack(tester);
    await tick(tester);
    expect(_strip, findsOneWidget);
  });

  testWidgets('leaving again starts the time over, but not without end', (
    tester,
  ) async {
    await start(tester);
    leave(tester);
    comeBack(tester);
    api.emitPositionOld();
    await tick(tester, 4000);
    leave(tester);
    comeBack(tester);
    await tick(tester, 4000);
    expect(_strip, findsNothing);
    leave(tester);
    comeBack(tester);
    await tick(tester, 4000);
    expect(_strip, findsNothing);
    leave(tester);
    comeBack(tester);
    // 12 s gone; 15 s is the most.
    await tick(tester, 2900);
    expect(_strip, findsNothing);
    await tick(tester, 200);
    expect(_strip, findsOneWidget);
    // And no new wait after that.
    leave(tester);
    comeBack(tester);
    await tick(tester);
    expect(_strip, findsOneWidget);
  });

  testWidgets('with MOB active there is no wait', (tester) async {
    await start(tester);
    final g = await tester.startGesture(
      tester.getCenter(find.byKey(const Key('mobButton')).first),
    );
    for (var i = 0; i < 12; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    await g.up();
    await tick(tester);
    expect(api.mobState().marks, isNotEmpty);
    leave(tester);
    comeBack(tester);
    api.emitPositionOld();
    await tick(tester);
    expect(_strip, findsOneWidget);
  });

  testWidgets('GPS switched off shows at once', (tester) async {
    await start(tester);
    leave(tester);
    comeBack(tester);
    gpsOff.value = GpsOff.locationOff;
    await tick(tester);
    expect(find.byKey(const Key('gpsOffBanner')), findsOneWidget);
  });

  testWidgets('the copy above a full page waits too', (tester) async {
    await start(tester);
    unawaited(
      openPlace<void>(
        tester.element(find.byType(Scaffold).first),
        (c) => DhruvaPage(
          api: api,
          title: 'A page',
          child: const SizedBox(key: Key('body')),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('body')), findsOneWidget);
    leave(tester);
    comeBack(tester);
    api.emitPositionOld();
    await tick(tester);
    expect(_strip, findsNothing);
    await tick(tester, 5000);
    expect(_strip.hitTestable(), findsOneWidget);
  });

  testWidgets('Linux never waits', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    try {
      await start(tester);
      leave(tester);
      comeBack(tester);
      api.emitPositionOld();
      await tick(tester);
      expect(_strip, findsOneWidget);
    } finally {
      debugDefaultTargetPlatformOverride = null;
    }
  });
}

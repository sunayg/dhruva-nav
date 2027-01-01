// SPDX-License-Identifier: GPL-3.0-or-later

// A position that is no longer current must not look live: the instruments,
// the boat, the Centre button, the pointer readout, "Mark here", the
// position panel and the GPS strip all say so, and all come back with the
// next fix. In both sizes, on a phone and a wide window, on Android and
// Linux.

import 'dart:async';

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/layout/sidebar.dart';
import 'package:dhruva/map/overlays.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

final _timeMs = DateTime(2026, 12, 30, 14, 32, 40).millisecondsSinceEpoch;

PositionFixDto _fix({FixSourceDto source = FixSourceDto.device}) =>
    PositionFixDto(
      pos: const LatLonDto(lat: 18.9, lon: 72.8),
      sogKn: 5,
      cogDeg: 45,
      accuracyM: 5,
      timeMs: _timeMs,
      source: source,
    );

const _follow = FollowStatusDto(
  nextIndex: 1,
  nextName: 'WP2',
  dtwNm: 1.5,
  btwDeg: 90,
  xteNm: 0.1,
  finished: false,
);

final _strip = find.byKey(const Key('gpsOffBanner'));
final _boat = find.byKey(const Key('boat'));
final _oldBoat = find.byKey(const Key('boatOld'));
final _readout = find.byKey(const Key('pointerReadout'));
final _position = find.byKey(const Key('positionCell'));
final _lastPos = find.text('LAST POS 14:32');
final _noPosition = find.text('NO GPS POSITION — last one at 14:32');
final _never = find.text('NO GPS POSITION');

Future<void> _settle(WidgetTester tester) async {
  await tester.pump();
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

String _value(WidgetTester tester, String key) =>
    tester.widget<Text>(find.byKey(Key(key))).data!;

void main() {
  test('the_centre_button_says_a_word_or_two_when_old', () {
    for (final following in [false, true]) {
      expect(centreLook(following: following, old: true).$1, 'Last position');
    }
  });

  testWidgets('the_old_boats_mark_uses_the_apps_font', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: ThemeData(
          fontFamily: 'AppFont',
          extensions: [
            DhruvaTheme.of(ColourModeDto.day).extension<DhruvaColors>()!,
          ],
        ),
        home: FlutterMap(
          options: const MapOptions(initialCenter: LatLng(18.9, 72.8)),
          children: [BoatLayer(fix: _fix(), old: true)],
        ),
      ),
    );
    final paint = tester.widget<CustomPaint>(
      find.descendant(
        of: find.byKey(const Key('boatOld')),
        matching: find.byType(CustomPaint),
      ),
    );
    expect((paint.painter as dynamic).font.fontFamily, 'AppFont');
  });

  late FakeEngineApi api;
  late ValueNotifier<GpsOff?> gpsOff;

  setUp(() {
    api = FakeEngineApi();
    gpsOff = ValueNotifier<GpsOff?>(null);
  });
  tearDown(() => api.close());

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final size in const [Size(360, 640), Size(1280, 800)]) {
        final wide = size.width > 1000;
        final where =
            '${ui.name}${linux ? '_linux' : ''}_${size.width.toInt()}x'
            '${size.height.toInt()}';

        Future<void> pump(
          WidgetTester tester, {
          ColourModeDto mode = ColourModeDto.day,
        }) async {
          tester.view.devicePixelRatio = 1;
          tester.view.physicalSize = size;
          addTearDown(tester.view.reset);
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          await tester.pumpWidget(
            DhruvaApp(
              api: api,
              initialSize: ui,
              initialMode: mode,
              gpsOff: gpsOff,
            ),
          );
          await _settle(tester);
        }

        // The override has to be gone before the test body ends.
        void run(String name, Future<void> Function(WidgetTester) body) {
          testWidgets('${name}_$where', (tester) async {
            try {
              await body(tester);
              expect(tester.takeException(), isNull);
            } finally {
              debugDefaultTargetPlatformOverride = null;
            }
          });
        }

        Future<TestGesture> hover(WidgetTester tester) async {
          final mouse = await tester.createGesture(
            kind: PointerDeviceKind.mouse,
          );
          await mouse.addPointer(location: Offset.zero);
          addTearDown(mouse.removePointer);
          await mouse.moveTo(
            tester.getCenter(find.byType(FlutterMap)) + const Offset(30, -20),
          );
          await tester.pump();
          return mouse;
        }

        /// The Centre button's words: a tooltip on a narrow window, a label
        /// in the sidebar.
        Finder centre(String words) =>
            wide ? find.text(words) : find.byTooltip(words);

        /// Holds [at] with a finger and looks at the menu: the boat's own,
        /// or a place's with the line that the GPS is old, or neither.
        Future<void> holdAndExpect(
          WidgetTester tester,
          Finder at, {
          bool boat = false,
          bool oldLine = false,
        }) async {
          final g = await tester.startGesture(tester.getCenter(at));
          await tester.pump(const Duration(milliseconds: 700));
          await g.up();
          await _settle(tester);
          expect(find.byKey(const Key('placeMenu')), findsOneWidget);
          expect(find.text('Your boat'), boat ? findsOneWidget : findsNothing);
          expect(
            find.text('GPS is old: a mark goes where you held.'),
            oldLine ? findsOneWidget : findsNothing,
          );
          await tester.binding.handlePopRoute();
          await _settle(tester);
          expect(find.byKey(const Key('placeMenu')), findsNothing);
        }

        void expectLive(WidgetTester tester) {
          expect(_value(tester, 'sogValue'), '5.0');
          expect(_value(tester, 'cogValue'), '045');
          expect(_boat, findsOneWidget);
          expect(_oldBoat, findsNothing);
          expect(_lastPos, findsNothing);
          expect(_strip, findsNothing);
          expect(find.byIcon(Icons.gps_off), findsNothing);
          expect(centre('Centred on boat'), findsOneWidget);
        }

        void expectOld(WidgetTester tester) {
          expect(_value(tester, 'sogValue'), '--.-');
          expect(_value(tester, 'cogValue'), '---');
          expect(_position, findsOneWidget);
          expect(_lastPos, findsOneWidget);
          expect(find.text('POS'), findsNothing);
          expect(_oldBoat, findsOneWidget);
          expect(_boat, findsNothing);
          expect(centre('Last position'), findsOneWidget);
          expect(centre('Centred on boat'), findsNothing);
          expect(_readout, findsNothing);
          expect(_strip, findsOneWidget);
        }

        run('device_gps_off', (tester) async {
          await pump(tester);
          api.emitFix(_fix());
          await _settle(tester);
          expectLive(tester);
          final mouse = await hover(tester);
          expect(_readout, findsOneWidget);

          // No engine event: only the GPS-off reason changes.
          gpsOff.value = GpsOff.locationOff;
          await _settle(tester);
          expectOld(tester);
          expect(
            find.text(linux ? 'No GPS found' : 'GPS is off'),
            findsOneWidget,
          );
          expect(_noPosition, findsNothing);
          await mouse.moveBy(const Offset(10, 0));
          await tester.pump();
          expect(_readout, findsNothing);

          // Nothing snaps to the old boat.
          await holdAndExpect(tester, _oldBoat, oldLine: true);
          expect(api.savedWaypoints, isEmpty);

          gpsOff.value = null;
          await _settle(tester);
          expect(_boat, findsOneWidget);
          await holdAndExpect(tester, _boat, boat: true);
        });

        run('quiet_gps_and_recovery', (tester) async {
          await pump(tester);
          api.emitFix(_fix());
          await _settle(tester);
          await holdAndExpect(tester, _boat, boat: true);

          api.emitPositionOld();
          await _settle(tester);
          await holdAndExpect(tester, _oldBoat, oldLine: true);
          expectOld(tester);
          expect(_noPosition, findsOneWidget);

          // Over a full page too, once.
          unawaited(
            openPlace<void>(
              tester.element(find.byType(Scaffold).first),
              (c) => DhruvaPage(
                api: api,
                title: 'A page',
                child: const SizedBox(key: Key('body_A page')),
              ),
            ),
          );
          await _settle(tester);
          expect(_noPosition, findsOneWidget);
          expect(_noPosition.hitTestable(), findsOneWidget);
          await tester.tap(find.byKey(const Key('backButton')).last);
          await _settle(tester);
          expect(_noPosition, findsOneWidget);

          api.emitFix(_fix());
          await _settle(tester);
          expectLive(tester);
          await hover(tester);
          expect(_readout, findsOneWidget);
        });

        run('old_at_start', (tester) async {
          api.fix = _fix();
          api.positionOld = true;
          await pump(tester);
          expect(_oldBoat, findsOneWidget);
          expect(_noPosition, findsOneWidget);
          expect(_lastPos, findsOneWidget);
        });

        run('simulator_stays_live_with_device_gps_off', (tester) async {
          await pump(tester);
          api.setSimulator(
            const SimConfigDto(
              start: LatLonDto(lat: 18.9, lon: 72.8),
              sogKn: 5,
              cogDeg: 45,
            ),
          );
          api.emitFix(_fix(source: FixSourceDto.simulator));
          gpsOff.value = GpsOff.locationOff;
          await _settle(tester);
          expect(_value(tester, 'sogValue'), '5.0');
          expect(_boat, findsOneWidget);
          expect(_oldBoat, findsNothing);
          expect(_lastPos, findsNothing);
          expect(centre('Centred on boat'), findsOneWidget);
          expect(_noPosition, findsNothing);

          // Stopping it takes the pretend position away.
          api.setSimulator(null);
          api.fix = null;
          api.emitPositionOld();
          await _settle(tester);
          expect(_value(tester, 'sogValue'), '--.-');
          expect(_boat, findsNothing);
          expect(_oldBoat, findsNothing);
          expect(_position, findsNothing);
          expect(_lastPos, findsNothing);
          expect(_noPosition, findsNothing);
          expect(centre('No position'), findsOneWidget);
          await holdAndExpect(tester, find.byType(FlutterMap));
        });

        run('following_a_route', (tester) async {
          await pump(tester);
          api.emitFix(_fix());
          api.follow = _follow;
          api.emit(
            const EngineEventDto(kind: EngineEventKind.follow, follow: _follow),
          );
          await _settle(tester);
          // A narrow window has the unit in the label, and only the side
          // beside the number.
          final side = wide ? 'nm R' : 'R';
          expect(find.text('1.50'), findsOneWidget);
          expect(find.text('090'), findsOneWidget);
          expect(find.text(side), findsOneWidget);

          api.emitPositionOld();
          await _settle(tester);
          for (final label in [
            wide ? 'DTW' : 'DTW nm',
            'BTW °T',
            wide ? 'XTE' : 'XTE nm',
          ]) {
            expect(find.text(label), findsOneWidget, reason: label);
          }
          expect(find.text('1.50'), findsNothing);
          expect(find.text('090'), findsNothing);
          expect(find.text('0.10'), findsNothing);
          expect(find.text('--.-'), findsNWidgets(3)); // SOG, DTW, XTE
          expect(find.text('---'), findsNWidgets(2)); // COG, BTW
          // DTW, XTE: no side.
          expect(find.text('nm'), findsNWidgets(wide ? 2 : 0));
          expect(find.text(side), findsNothing);

          api.emitFix(_fix());
          await _settle(tester);
          expect(find.text('1.50'), findsOneWidget);
          expect(find.text(side), findsOneWidget);
        });

        // Issue 393: a route is followed again after a restart and the GPS
        // sends nothing at all.
        run('no_position_at_all_at_start', (tester) async {
          api.missing = true;
          await pump(tester);
          expect(_never, findsOneWidget);
          expect(_strip, findsOneWidget);
          expect(_lastPos, findsNothing);
          expect(_boat, findsNothing);
          expect(_oldBoat, findsNothing);

          api.emitFix(_fix());
          await _settle(tester);
          expectLive(tester);
          expect(_never, findsNothing);
        });

        run('no_position_at_all_comes_and_goes', (tester) async {
          await pump(tester);
          expect(_never, findsNothing);
          api.emitPositionMissing();
          await _settle(tester);
          expect(_never, findsOneWidget);

          // Over a full page too, once.
          unawaited(
            openPlace<void>(
              tester.element(find.byType(Scaffold).first),
              (c) => DhruvaPage(
                api: api,
                title: 'A page',
                child: const SizedBox(key: Key('body_A page')),
              ),
            ),
          );
          await _settle(tester);
          expect(_never.hitTestable(), findsOneWidget);
          await tester.tap(find.byKey(const Key('backButton')).last);
          await _settle(tester);
          expect(_never, findsOneWidget);

          // Following ends: gone at once.
          api.missing = false;
          api.emit(const EngineEventDto(kind: EngineEventKind.follow));
          await _settle(tester);
          expect(_never, findsNothing);
          expect(_strip, findsNothing);
        });

        run('no_position_at_all_and_gps_off', (tester) async {
          await pump(tester);
          api.emitPositionMissing();
          gpsOff.value = GpsOff.locationOff;
          await _settle(tester);
          expect(_never, findsNothing);
          expect(_strip, findsOneWidget);
          expect(
            find.text(linux ? 'No GPS found' : 'GPS is off'),
            findsOneWidget,
          );
          gpsOff.value = null;
          await _settle(tester);
          expect(_never, findsOneWidget);
        });

        // Back in the app a fix is usually a moment away, so the strip waits
        // a little, as the "last one at" one does. Never on Linux.
        run('no_position_at_all_back_in_the_app', (tester) async {
          await pump(tester);
          for (final s in [
            AppLifecycleState.inactive,
            AppLifecycleState.hidden,
          ]) {
            tester.binding.handleAppLifecycleStateChanged(s);
          }
          api.emitPositionMissing();
          await tester.pump();
          for (final s in [
            AppLifecycleState.inactive,
            AppLifecycleState.resumed,
          ]) {
            tester.binding.handleAppLifecycleStateChanged(s);
          }
          await tester.pump();
          expect(_never, linux ? findsOneWidget : findsNothing);
          await tester.pump(const Duration(seconds: 5));
          await tester.pump();
          expect(_never, findsOneWidget);
        });

        run('position_panel', (tester) async {
          await pump(tester);
          api.emitFix(_fix());
          api.emitPositionOld();
          await _settle(tester);
          await tester.ensureVisible(_position);
          await tester.tap(_position);
          await _settle(tester);
          expect(find.text('Last position, 14:32'), findsOneWidget);
        });

        run('night_is_red', (tester) async {
          await pump(tester, mode: ColourModeDto.night);
          api.emitFix(_fix());
          api.emitPositionOld();
          await _settle(tester);
          for (final text in tester.widgetList<Text>(
            find.descendant(of: _position, matching: find.byType(Text)),
          )) {
            expect(text.style!.color, nightRed, reason: text.data);
          }
          expect(_oldBoat, findsOneWidget);
          expect(
            tester.widget<Semantics>(_oldBoat).properties.label,
            'Last known position',
          );
        });
      }
    }
  }
}

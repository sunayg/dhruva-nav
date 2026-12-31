// SPDX-License-Identifier: GPL-3.0-or-later

// On a narrow window a mark, a place, Info, Position, Charts on screen and
// the CM93 shift open in a panel over a live chart, in both UI sizes, on a
// phone held upright and on its side.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/layout/chart_panel.dart';
import 'package:dhruva/layout/chart_panel_size.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/map/chart_sheet.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';

const _upright = Size(411, 731);
const _side = Size(731, 411);
const _boat = LatLonDto(lat: 18.92, lon: 72.83);

final _panel = find.byKey(const Key('chartPanel'));
final _handle = find.byKey(const Key('chartPanelHandle'));
final _back = find.byKey(const Key('chartPanelBack'));
final _close = find.byKey(const Key('chartPanelClose'));
final _title = find.descendant(
  of: _panel,
  matching: find.byKey(const Key('sheetTitle')),
);
final _menu = find.byKey(const Key('placeMenu'));
final _mob = find.byKey(const Key('mobButton')).hitTestable();
final _alarmScreen = find.byKey(const Key('alarmScreen'));
final _mobScreen = find.byKey(const Key('mobScreen'));

const _dragging = AnchorStateDto(
  kind: AnchorStateKind.dragging,
  isAlarm: true,
  distanceM: 63,
  bearingDeg: 48,
);

const _fix = PositionFixDto(pos: _boat, timeMs: 0, source: FixSourceDto.device);

const _water = ObjectsAtDto(objects: [], depthMinM: 12, depthMaxM: 12);

void main() {
  late FakeEngineApi api;
  late MapController map;

  setUp(() {
    api = FakeEngineApi();
    map = MapController();
  });
  tearDown(() {
    map.dispose();
    api.close();
  });

  Future<void> start(
    WidgetTester tester,
    UiSize size, {
    Size view = _upright,
    ColourModeDto mode = ColourModeDto.day,
    ValueNotifier<GpsOff?>? gpsOff,
    bool hintSeen = true,
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        mapController: map,
        initialChartView: testView,
        initialSize: size,
        initialMode: mode,
        initialHoldHintSeen: hintSeen,
        gpsOff: gpsOff,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  ChartPanelController panel(WidgetTester tester) =>
      tester.widget<ChartPanelHost>(find.byType(ChartPanelHost)).controller;

  Future<void> to(WidgetTester tester, PanelHeight h) async {
    panel(tester).height = h;
    await settle(tester);
  }

  /// Where on the screen [at] is drawn.
  Offset screen(WidgetTester tester, LatLng at) =>
      tester.getTopLeft(find.byType(FlutterMap)) +
      map.camera.latLngToScreenOffset(at);

  /// A mark [by] pixels from the middle of the chart.
  Future<LatLng> addMark(
    WidgetTester tester, {
    String id = 'm1',
    String name = 'Mark 1',
    Offset by = Offset.zero,
  }) async {
    final camera = map.camera;
    final at = camera.screenOffsetToLatLng(camera.nonRotatedSize.center(by));
    api.waypoints.add(
      WaypointDto(
        id: id,
        name: name,
        pos: LatLonDto(lat: at.latitude, lon: at.longitude),
      ),
    );
    api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
    await settle(tester);
    return at;
  }

  Future<void> tapMark(WidgetTester tester, [String id = 'm1']) async {
    await tester.tap(
      find.descendant(
        of: find.byKey(Key('mark_$id')),
        matching: find.byType(Icon),
      ),
    );
    await settle(tester);
  }

  Future<void> hold(WidgetTester tester, Offset at) async {
    final g = await tester.startGesture(at, kind: PointerDeviceKind.touch);
    await tester.pump(const Duration(milliseconds: 700));
    await g.up();
    await settle(tester);
  }

  String title(WidgetTester tester) => tester.widget<Text>(_title).data!;

  (LatLng, double, Size) view() =>
      (map.camera.center, map.camera.zoom, map.camera.nonRotatedSize);

  for (final size in [UiSize.comfortable, UiSize.compact]) {
    final n = size.name;
    final sizes = DhruvaSizes.forDensity(
      size == UiSize.compact ? UiDensity.compact : UiDensity.comfortable,
    );

    testWidgets('map_never_resizes_$n', (tester) async {
      await start(tester, size);
      await addMark(tester, by: const Offset(0, -200));
      final before = view();
      final box = tester.getRect(find.byType(FlutterMap));
      void same(String when) {
        expect(view(), before, reason: when);
        expect(tester.getRect(find.byType(FlutterMap)), box, reason: when);
      }

      await tapMark(tester);
      expect(_panel, findsOneWidget);
      same('open');
      await to(tester, PanelHeight.low);
      same('low');
      await to(tester, PanelHeight.full);
      same('full');
      await tester.drag(_handle, const Offset(0, 100));
      await settle(tester);
      same('dragged');
      await tester.tap(_close);
      await settle(tester);
      expect(_panel, findsNothing);
      same('closed');
    });

    testWidgets('chart_moves_with_a_mark_open_$n', (tester) async {
      await start(tester, size);
      await addMark(tester, by: const Offset(0, -150));
      await tapMark(tester);
      final at = map.camera.center;
      final was = screen(tester, at);
      final g = await tester.startGesture(const Offset(100, 150));
      await g.moveBy(const Offset(30, 0));
      await g.moveBy(const Offset(30, 40));
      final from = screen(tester, at);
      await g.moveBy(const Offset(20, 10));
      expect(
        (screen(tester, at) - from - const Offset(20, 10)).distance,
        lessThan(0.01),
      );
      await g.up();
      await settle(tester);
      expect(screen(tester, at), isNot(was));
      expect(title(tester), 'Mark 1');
    });

    testWidgets('tap_keeps_it_$n', (tester) async {
      api.objectsAtResult = _water;
      await start(tester, size);
      await addMark(tester, by: const Offset(0, -200));
      await addMark(
        tester,
        id: 'm2',
        name: 'Mark 2',
        by: const Offset(80, -90),
      );
      await tapMark(tester);
      expect(title(tester), 'Mark 1');
      await tester.tapAt(const Offset(80, 120));
      await settle(tester);
      expect(title(tester), 'Mark 1');
      await tapMark(tester, 'm2');
      expect(title(tester), 'Mark 2');
      expect(_panel, findsOneWidget);
      expect(_back, findsNothing);
      // Replacing does not bring the first one back.
      await tester.tap(_close);
      await settle(tester);
      expect(_panel, findsNothing);
      expect(find.byType(BottomSheet), findsNothing);
    });

    testWidgets('spot_stays_clear_upright_$n', (tester) async {
      await start(tester, size);
      final at = await addMark(tester, by: const Offset(0, 150));
      final was = screen(tester, at);
      await tapMark(tester);
      final now = screen(tester, at);
      expect(now.dy, lessThan(tester.getRect(_panel).top));
      expect(now.dx, closeTo(was.dx, 0.5));
    });

    testWidgets('spot_stays_clear_on_its_side_$n', (tester) async {
      await start(tester, size, view: _side);
      final at = await addMark(tester, by: const Offset(250, 0));
      final was = screen(tester, at);
      await tapMark(tester);
      final now = screen(tester, at);
      expect(now.dx, lessThan(tester.getRect(_panel).left));
      expect(now.dy, closeTo(was.dy, 0.5));
    });

    testWidgets('a_chart_moved_by_hand_is_left_there_$n', (tester) async {
      await start(tester, size);
      final at = await addMark(tester, by: const Offset(0, 150));
      await tapMark(tester);
      await tester.dragFrom(const Offset(100, 100), const Offset(0, 250));
      await settle(tester);
      final now = screen(tester, at);
      await to(tester, PanelHeight.full);
      await to(tester, PanelHeight.half);
      expect(screen(tester, at), now);
    });

    testWidgets('following_comes_back_$n', (tester) async {
      api.fix = _fix;
      await start(tester, size);
      await addMark(tester, by: const Offset(0, 150));
      await addMark(
        tester,
        id: 'm2',
        name: 'Mark 2',
        by: const Offset(60, 160),
      );
      final centre = map.camera.center;
      await tapMark(tester);
      expect(map.camera.center, isNot(centre));
      // Over to another mark, then closed: the chart follows again.
      await tapMark(tester, 'm2');
      await tester.tap(_close);
      await settle(tester);
      // The next position moves the chart again.
      api.emitFix(_fix);
      await settle(tester);
      expect(map.camera.center.latitude, closeTo(_boat.lat, 1e-6));
    });

    for (final (where, viewSize) in [('upright', _upright), ('side', _side)]) {
      testWidgets('buttons_clear_${where}_$n', (tester) async {
        api.chartButtonList = [
          const ChartButtonDto(
            plugin: 'org.example.p',
            id: 'b',
            label: [
              UiCellDto(kind: UiCellKind.text, text: 'Forecast', fieldIds: []),
            ],
            level: PluginLevelDto.info,
            outsideOnly: false,
          ),
        ];
        api.objectsAtResult = _water;
        await start(tester, size, view: viewSize);
        await addMark(tester, by: const Offset(-60, -60));
        await tapMark(tester);
        for (final h in PanelHeight.values) {
          await to(tester, h);
          final covered = tester.getRect(_panel);
          for (final key in const [
            'menuButton',
            'centreButton',
            'groupButton',
            'chartButton_org.example.p_b',
          ]) {
            for (final e in find.byKey(Key(key)).hitTestable().evaluate()) {
              final box = e.renderObject! as RenderBox;
              final rect = box.localToGlobal(Offset.zero) & box.size;
              expect(rect.overlaps(covered), isFalse, reason: '$key at $h');
            }
          }
          // One MOB, in the panel's header.
          expect(_mob, findsOneWidget, reason: '$h');
          expect(find.descendant(of: _panel, matching: _mob), findsOneWidget);
        }
        await to(tester, PanelHeight.low);
        expect(find.byKey(const Key('menuButton')), findsOneWidget);
        expect(find.byKey(const Key('centreButton')), findsOneWidget);
      });
    }

    for (final (where, viewSize) in [('upright', _upright), ('side', _side)]) {
      testWidgets('a_message_lies_clear_${where}_$n', (tester) async {
        api.objectsAtResult = _water;
        await start(tester, size, view: viewSize, hintSeen: false);
        await addMark(tester, by: const Offset(-60, -80));
        await tapMark(tester);
        await tester.tapAt(const Offset(40, 100));
        await settle(tester);
        final message = tester.getRect(find.byType(SnackBar));
        final words = tester.getRect(find.text('Hold for more'));
        expect(words.overlaps(tester.getRect(_panel)), isFalse);
        expect(message.top, greaterThanOrEqualTo(0));
      });
    }

    testWidgets('strips_win_$n', (tester) async {
      final gpsOff = ValueNotifier<GpsOff?>(null);
      api.simulating.value = true;
      await start(tester, size, gpsOff: gpsOff);
      await tester.tap(find.byKey(const Key('groupButton')));
      await settle(tester);
      await to(tester, PanelHeight.full);
      final banner = tester.getRect(find.byType(SimulatorBanner));
      final before = tester.getRect(_panel).top;
      expect(before, greaterThanOrEqualTo(banner.bottom));
      gpsOff.value = GpsOff.locationOff;
      await settle(tester);
      final off = tester.getRect(find.byKey(const Key('gpsOffBanner')));
      expect(tester.getRect(_panel).top, greaterThanOrEqualTo(off.bottom));
      expect(tester.getRect(_panel).top, greaterThan(before));
      expect(tester.takeException(), isNull);
    });

    testWidgets('alarm_closes_it_$n', (tester) async {
      await start(tester, size);
      await addMark(tester, by: const Offset(0, -200));
      await tapMark(tester);
      api.emitAnchor(_dragging);
      await tester.pump();
      // Closed in the frame the alarm screen comes up.
      await tester.pump();
      expect(_alarmScreen, findsOneWidget);
      expect(panel(tester).isOpen, isFalse);
      await settle(tester);
      expect(_panel, findsNothing);
    });

    testWidgets('alarm_shows_though_the_panel_throws_$n', (tester) async {
      await start(tester, size);
      panel(tester).open(
        ChartPanelEntry<void>(
          title: 'Broken',
          onCovers: (_) => throw StateError('covers'),
          builder: (_) => throw StateError('body'),
        ),
      );
      await settle(tester);
      api.emitAnchor(_dragging);
      await settle(tester);
      expect(_alarmScreen, findsOneWidget);
      expect(panel(tester).isOpen, isFalse);
      expect(
        find.byKey(const Key('stopAlarmButton')).hitTestable(),
        findsOneWidget,
      );
      while (tester.takeException() != null) {}
    });

    testWidgets('mob_closes_it_$n', (tester) async {
      api.fix = _fix;
      await start(tester, size);
      await addMark(tester, by: const Offset(0, -200));
      await tapMark(tester);
      final g = await tester.startGesture(tester.getCenter(_mob));
      await tester.pump(mobHoldDuration);
      await tester.pump(const Duration(milliseconds: 100));
      await g.up();
      await settle(tester);
      expect(_mobScreen, findsOneWidget);
      expect(panel(tester).isOpen, isFalse);
      await tester.tap(find.byKey(const Key('mobSilenceButton')));
      await settle(tester);
      await tester.tap(find.byKey(const Key('mobChartButton')));
      await settle(tester);
      expect(_panel, findsNothing);
      // A MOB that is up lets a panel open.
      await tester.pump(const Duration(seconds: 1));
    });

    testWidgets('mob_during_drag_$n', (tester) async {
      await start(tester, size);
      await addMark(tester, by: const Offset(0, -200));
      await tapMark(tester);
      final mob = await tester.startGesture(tester.getCenter(_mob));
      final drag = await tester.startGesture(tester.getCenter(_handle));
      await drag.moveBy(const Offset(0, -40));
      await drag.moveBy(const Offset(0, -40));
      await tester.pump(mobHoldDuration);
      await tester.pump(const Duration(milliseconds: 100));
      await settle(tester);
      expect(api.mobState().active, isTrue);
      expect(panel(tester).isOpen, isFalse);
      await drag.moveBy(const Offset(0, -40));
      await drag.up();
      await mob.up();
      await settle(tester);
      expect(panel(tester).isOpen, isFalse);
      expect(tester.takeException(), isNull);
    });

    testWidgets('drawing_a_route_closes_it_$n', (tester) async {
      api.objectsAtResult = _water;
      await start(tester, size);
      await hold(tester, const Offset(200, 200));
      await tester.tap(find.byKey(const Key('placeNewRoute')));
      await settle(tester);
      expect(panel(tester).isOpen, isFalse);
    });

    testWidgets('back_order_$n', (tester) async {
      final calls = <String>[];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          calls.add(call.method);
          return null;
        },
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
      api.objectsAtResult = _water;
      await start(tester, size);
      for (final esc in [false, true]) {
        Future<void> back() async {
          if (esc) {
            await tester.sendKeyEvent(LogicalKeyboardKey.escape);
          } else {
            await tester.binding.handlePopRoute();
          }
          await settle(tester);
        }

        await hold(tester, const Offset(200, 200));
        expect(_menu, findsOneWidget);
        await tester.tap(find.byKey(const Key('placeInfo')));
        await settle(tester);
        expect(_menu, findsNothing);
        expect(_back, findsOneWidget);
        await back();
        expect(_menu, findsOneWidget);
        expect(_back, findsNothing);
        expect(find.byKey(const Key('tapMarker')), findsOneWidget);
        await back();
        expect(_panel, findsNothing);
        expect(find.byKey(const Key('tapMarker')), findsNothing);
        expect(calls, isNot(contains('SystemNavigator.pop')));
      }
      await tester.binding.handlePopRoute();
      await tester.pump();
      expect(calls, contains('SystemNavigator.pop'));
    });

    testWidgets('a_hold_on_the_chart_takes_the_panel_$n', (tester) async {
      api.objectsAtResult = _water;
      await start(tester, size);
      await addMark(tester, by: const Offset(0, -200));
      await tapMark(tester);
      await hold(tester, const Offset(100, 250));
      expect(_menu, findsOneWidget);
      await tester.dragFrom(const Offset(100, 100), const Offset(40, 0));
      await settle(tester);
      expect(_menu, findsOneWidget);
      // And a mark takes it from the menu, which goes for good.
      await tapMark(tester);
      expect(title(tester), 'Mark 1');
      expect(_back, findsNothing);
      expect(find.byKey(const Key('tapMarker')), findsNothing);
    });

    testWidgets('keyboard_$n', (tester) async {
      await start(tester, size);
      await addMark(tester, by: const Offset(0, -200));
      await tapMark(tester);
      final was = tester.getRect(_panel);
      await tester.tap(find.byKey(const Key('markRename')));
      await settle(tester);
      tester.view.viewInsets = const FakeViewPadding(bottom: 300);
      await settle(tester);
      final field = find.byType(TextField);
      expect(tester.getRect(field).bottom, lessThanOrEqualTo(731 - 300));
      // The panel stays above the keyboard too.
      expect(tester.getRect(_panel).bottom, lessThanOrEqualTo(731 - 300));
      await tester.enterText(field, 'Anchorage');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await settle(tester);
      tester.view.viewInsets = FakeViewPadding.zero;
      await settle(tester);
      expect(title(tester), 'Anchorage');
      expect(tester.getRect(_panel), was);
    });

    testWidgets('a_deleted_mark_leaves_the_panel_$n', (tester) async {
      await start(tester, size);
      await addMark(tester, by: const Offset(0, -200));
      await tapMark(tester);
      api.waypoints.clear();
      api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
      await settle(tester);
      expect(_panel, findsNothing);
    });

    testWidgets('a_mark_left_does_not_take_another_panel_$n', (tester) async {
      await start(tester, size);
      await addMark(tester, by: const Offset(0, -200));
      await tapMark(tester);
      await tester.tap(find.byKey(const Key('groupButton')));
      await settle(tester);
      expect(title(tester), 'Charts on screen');
      api.waypoints.clear();
      api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
      await settle(tester);
      expect(title(tester), 'Charts on screen');
    });

    testWidgets('charts_follow_the_chart_$n', (tester) async {
      await start(tester, size);
      await tester.tap(find.byKey(const Key('groupButton')));
      await settle(tester);
      await tester.dragFrom(const Offset(100, 150), const Offset(80, 0));
      await settle(tester);
      final listed = tester.widget<ChartsPanel>(find.byType(ChartsPanel));
      expect(listed.camera.value.center, map.camera.center);
    });

    testWidgets('position_and_charts_open_in_it_$n', (tester) async {
      api.fix = _fix;
      await start(tester, size);
      await tester.tap(find.byKey(const Key('groupButton')));
      await settle(tester);
      expect(title(tester), 'Charts on screen');
      expect(find.byType(BottomSheet), findsNothing);
      await tester.tap(_close);
      await settle(tester);
      await tester.tap(find.byKey(const Key('positionCell')));
      await settle(tester);
      expect(title(tester), 'Position');
      expect(find.byType(BottomSheet), findsNothing);
    });

    testWidgets('the_menu_stays_a_sheet_$n', (tester) async {
      await start(tester, size);
      await tester.tap(find.byKey(const Key('menuButton')));
      await settle(tester);
      expect(find.byType(BottomSheet), findsOneWidget);
      expect(_panel, findsNothing);
    });

    testWidgets('mob_mark_opens_in_it_and_moving_closes_it_$n', (tester) async {
      api.fix = _fix;
      await start(tester, size);
      final g = await tester.startGesture(tester.getCenter(_mob));
      await tester.pump(mobHoldDuration);
      await tester.pump(const Duration(milliseconds: 100));
      await g.up();
      await settle(tester);
      await tester.tap(find.byKey(const Key('mobSilenceButton')));
      await settle(tester);
      await tester.tap(find.byKey(const Key('mobChartButton')));
      await settle(tester);
      final id = api.mobState().marks.single.id;
      await tester.tap(find.byKey(Key('mobMark_$id')), warnIfMissed: false);
      await settle(tester);
      expect(title(tester), 'MOB 1');
      await tester.tap(find.byKey(Key('mobMoveHere_$id')));
      await settle(tester);
      expect(panel(tester).isOpen, isFalse);
    });

    for (final platform in [TargetPlatform.android, TargetPlatform.linux]) {
      testWidgets('sizes_${platform.name}_$n', (tester) async {
        debugDefaultTargetPlatformOverride = platform;
        try {
          for (final v in [const Size(360, 592), const Size(592, 320)]) {
            await start(tester, size, view: v);
            await addMark(tester, by: const Offset(-60, -40));
            await tapMark(tester);
            for (final f in [_close, _handle]) {
              final s = tester.getSize(f);
              expect(s.shortestSide, greaterThanOrEqualTo(sizes.tapFloor));
            }
            expect(_mob, findsOneWidget);
            expect(tester.takeException(), isNull);
            await tester.pumpWidget(const SizedBox());
            api.waypoints.clear();
          }
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }
  }
}

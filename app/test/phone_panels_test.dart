// SPDX-License-Identifier: GPL-3.0-or-later

// On a narrow window a mark, a place, Info, Position, Charts on screen and
// the CM93 shift open in a panel over a live chart, in both UI sizes, on a
// phone held upright and on its side.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/layout/chart_panel.dart';
import 'package:dhruva/layout/chart_panel_size.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/map/chart_objects_sheet.dart';
import 'package:dhruva/widgets/fade_edge.dart';
import 'package:dhruva/widgets/instrument_strip.dart';
import 'package:dhruva/map/chart_screen.dart';
import 'package:dhruva/map/chart_sheet.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/icon_title.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'plugin_ui_support.dart' show installInto, offerOf;
import 'plugins/weather_support.dart' as w;
import 'sheet_fixes_test.dart' show loadRoboto;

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

const _plugin = 'org.example.rings';
const _other = 'org.example.other';
final _pluginView = find.descendant(
  of: _panel,
  matching: find.byType(PluginPanelView),
);
final _mapButton = find.byKey(const Key('menuButton')).hitTestable();
final _summary = find.byKey(const Key('pluginPanelSummary'));
final _pluginClose = find.byKey(const Key('pluginPanelClose'));
final _go = find.byKey(const Key('panelButton_go'));

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  String? text,
  List<UiHintDto> hints = const [],
  List<UiRowDto> pickRows = const [],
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
  hints: hints,
  pickRows: pickRows,
);

UiRowDto _figure(String title, String value) => UiRowDto(
  id: title,
  title: title,
  detail: const [],
  value: UiCellDto(kind: UiCellKind.text, text: value, fieldIds: const []),
  level: PluginLevelDto.info,
);

/// An answer's figures, a long list and a pinned button.
UiNodeDto _answer({bool big = true}) => _node(
  'root',
  UiKindDto.column,
  children: [
    _node(
      'sum',
      UiKindDto.rows,
      hints: [if (big) const UiHintDto(name: 'look', value: 'big')],
      pickRows: [
        _figure('Arrive', 'Thu 18:23'),
        _figure('Takes', '2 h 36 min'),
        _figure('Sails', '16.6 nm'),
      ],
    ),
    for (var i = 0; i < 30; i++) _node('l$i', UiKindDto.text, text: 'Line $i'),
    _node(
      'go',
      UiKindDto.button,
      label: 'Follow',
      hints: const [UiHintDto(name: 'pin', value: 'bottom')],
    ),
  ],
);

PluginPanelInfoDto _info(
  String plugin, {
  bool menu = true,
  PluginStoppedDto? stopped,
}) => PluginPanelInfoDto(
  menu: menu,
  plugin: plugin,
  panel: 'main',
  title: plugin == _plugin ? 'Rings panel' : 'Other panel',
  stopped: stopped,
);

PluginEventDto _event(PluginEventKind kind, [String plugin = _plugin]) =>
    PluginEventDto(
      kind: kind,
      plugin: plugin,
      panel: 'main',
      extensions: const [],
      names: const [],
    );

void main() {
  late FakeEngineApi api;
  late MapController map;

  // Real widths: whether a word fits in a header depends on them.
  setUpAll(loadRoboto);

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
        expect(find.text('Press again to leave'), findsNothing);
      }
      // Esc never leaves the app.
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await settle(tester);
      expect(find.text('Press again to leave'), findsNothing);
      await tester.binding.handlePopRoute();
      await tester.pump();
      expect(find.text('Press again to leave'), findsOneWidget);
      expect(calls, isNot(contains('SystemNavigator.pop')));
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
            expect(
              tester.getSize(_close).shortestSide,
              greaterThanOrEqualTo(sizes.tapFloor),
            );
            // Upright the handle's strip and the title under it are one
            // target; beside the chart the handle is wide enough itself.
            expect(
              v.height > v.width
                  ? tester.getRect(_title).bottom - tester.getRect(_handle).top
                  : tester.getSize(_handle).width,
              greaterThanOrEqualTo(sizes.tapFloor),
            );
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

  test('summary', () {
    String text(UiCellDto c) => c.text!;
    expect(panelSummary(_answer(), text), 'Thu 18:23 · 2 h 36 min · 16.6 nm');
    expect(panelSummary(_answer(big: false), text), isNull);
  });

  for (final size in [UiSize.comfortable, UiSize.compact]) {
    final n = size.name;
    final sizes = DhruvaSizes.forDensity(
      size == UiSize.compact ? UiDensity.compact : UiDensity.comfortable,
    );

    Future<void> plugins() async {
      await installInto(api, offerOf());
      api.pluginPanelList = [_info(_plugin), _info(_other)];
      api.panels[(_plugin, 'main')] = _answer();
      api.panels[(_other, 'main')] = _node('root', UiKindDto.column);
    }

    Future<void> openPlugin(WidgetTester tester, [String p = _plugin]) async {
      final row = find.byKey(Key('menuExtra_$p/main'));
      if (row.hitTestable().evaluate().isEmpty) {
        await tester.tap(find.byKey(const Key('menuButton')).hitTestable());
        await settle(tester);
      }
      await tester.ensureVisible(row);
      await settle(tester);
      await tester.tap(row);
      await settle(tester);
    }

    Future<void> send(
      WidgetTester tester,
      PluginEventKind kind, [
      String p = _plugin,
    ]) async {
      api.emitPluginEvent(_event(kind, p));
      await settle(tester);
    }

    // A small phone on its side, a warning strip up: the side panel is at its
    // narrowest, and MOB is the last thing in its header.
    Future<void> narrow(
      WidgetTester tester,
      Size view,
      double navBar,
      double scale,
    ) async {
      tester.view.padding = FakeViewPadding(right: navBar);
      tester.platformDispatcher.textScaleFactorTestValue = scale;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      await start(
        tester,
        size,
        view: view,
        gpsOff: ValueNotifier(GpsOff.locationOff),
      );
    }

    Future<void> mobRaises(WidgetTester tester) async {
      expect(tester.takeException(), isNull);
      final mob = find.descendant(of: _panel, matching: _mob);
      expect(mob, findsOneWidget);
      final at = tester.getRect(mob);
      final box = tester.getRect(_panel);
      expect(at.size, Size.square(sizes.mobButton));
      expect(box.expandToInclude(at), box, reason: '$at outside $box');
      final g = await tester.startGesture(at.center);
      await tester.pump(mobHoldDuration);
      await tester.pump(const Duration(milliseconds: 100));
      await g.up();
      await settle(tester);
      expect(api.mobState().active, isTrue);
    }

    for (final (view, navBar) in [
      (const Size(640, 360), 48.0),
      (const Size(640, 360), 0.0),
      (const Size(568, 320), 0.0),
      (const Size(667, 375), 48.0),
    ]) {
      for (final scale in [1.0, 2.0]) {
        final what = '${view.width.toInt()}_${navBar.toInt()}_${scale}_$n';

        testWidgets('mob_whole_in_a_narrow_side_panel_$what', (tester) async {
          api.fix = _fix;
          api.objectsAtResult = _water;
          await narrow(tester, view, navBar, scale);
          await hold(tester, tester.getCenter(find.byType(FlutterMap)));
          await tester.ensureVisible(find.byKey(const Key('placeInfo')));
          await settle(tester);
          await tester.tap(find.byKey(const Key('placeInfo')));
          await settle(tester);
          expect(_back, findsOneWidget);
          expect(_title.hitTestable(), findsOneWidget);
          await mobRaises(tester);
        });

        testWidgets('mob_whole_in_a_narrow_plugin_panel_$what', (tester) async {
          await plugins();
          // The fullest header: a way back and the ⋯ menu as well.
          api.panels[(_plugin, 'main')] = _node(
            'root',
            UiKindDto.column,
            children: [
              _node(
                'back',
                UiKindDto.button,
                label: 'Deeper page',
                hints: const [UiHintDto(name: 'nav', value: 'back')],
              ),
              _node(
                'extra',
                UiKindDto.button,
                label: 'Extra',
                hints: const [UiHintDto(name: 'nav', value: 'more')],
              ),
            ],
          );
          api.fix = _fix;
          await narrow(tester, view, navBar, scale);
          await openPlugin(tester);
          // A title one can read, on its own line if need be.
          expect(
            tester.getSize(find.byKey(const Key('pluginPanelName'))).width,
            greaterThanOrEqualTo(sizes.tapFloor),
          );
          for (final key in ['pluginPanelBack', 'pluginPanelClose']) {
            expect(find.byKey(Key(key)).hitTestable(), findsOneWidget);
          }
          await mobRaises(tester);
        });
      }
    }

    testWidgets('a_mob_hold_outlives_a_new_page_$n', (tester) async {
      api.fix = _fix;
      await start(tester, size);
      await addMark(tester, by: const Offset(0, -200));
      await tapMark(tester);
      final g = await tester.startGesture(tester.getCenter(_mob));
      await tester.pump(const Duration(milliseconds: 500));
      unawaited(
        panel(tester).open<void>(
          ChartPanelEntry(title: 'Another', builder: (_) => const SizedBox()),
          over: true,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      expect(title(tester), 'Another');
      await tester.pump(const Duration(milliseconds: 500));
      await g.up();
      await settle(tester);
      expect(api.mobState().active, isTrue);
    });

    testWidgets('a_mob_hold_outlives_a_new_plugin_page_$n', (tester) async {
      await plugins();
      api.fix = _fix;
      await start(tester, size, view: const Size(360, 700));
      await openPlugin(tester);
      final g = await tester.startGesture(tester.getCenter(_mob));
      await tester.pump(const Duration(milliseconds: 500));
      // The same panel, now a page of the plugin's with a way back.
      api.panels[(_plugin, 'main')] = _node(
        'root',
        UiKindDto.column,
        children: [
          _node(
            'back',
            UiKindDto.button,
            label: 'Deeper',
            hints: const [UiHintDto(name: 'nav', value: 'back')],
          ),
        ],
      );
      api.emitPluginEvent(_event(PluginEventKind.panelChanged, _plugin));
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.byKey(const Key('pluginPanelBack')), findsOneWidget);
      await tester.pump(const Duration(milliseconds: 500));
      await g.up();
      await settle(tester);
      expect(api.mobState().active, isTrue);
    });

    testWidgets('a_message_over_the_panel_turns_to_night_$n', (tester) async {
      await plugins();
      await start(tester, size);
      await hold(tester, tester.getCenter(find.byType(FlutterMap)));
      await tester.tap(find.byKey(const Key('placeAddMark')));
      await settle(tester);
      await openPlugin(tester);
      await to(tester, PanelHeight.full);
      final copy = find.byKey(const Key('panelMessage'));
      expect(copy, findsOneWidget);
      tester
          .widget<ChartScreen>(find.byType(ChartScreen))
          .onSetMode(ColourModeDto.night);
      await settle(tester);
      final night = Theme.of(tester.element(_panel)).snackBarTheme;
      final words = find
          .descendant(of: copy, matching: find.byType(Text))
          .first;
      final bar = tester.widget<Material>(
        find.descendant(of: copy, matching: find.byType(Material)).first,
      );
      expect(bar.color, night.backgroundColor);
      expect(
        DefaultTextStyle.of(tester.element(words)).style.color,
        night.contentTextStyle!.color,
      );
    });

    for (final view in [_upright, _side]) {
      for (final h in PanelHeight.values) {
        testWidgets(
          'undo_of_a_saved_route_${view.width.toInt()}_${h.name}_$n',
          (tester) async {
            await plugins();
            api.panels[(_plugin, 'main')] = _answer();
            await start(tester, size, view: view);
            await openPlugin(tester);
            await to(tester, h);
            api.draftList = [
              DraftDto(
                id: 'd1',
                plugin: _plugin,
                sourceName: 'Rings',
                kind: DraftKindDto.route,
                name: 'To Goa',
                points: const [],
                pointCount: 2,
                summary: 'a route',
                createdMs: 1766000000000,
                hash: Uint8List(32),
              ),
            ];
            api.emitPluginEvent(
              const PluginEventDto(
                kind: PluginEventKind.draftToSave,
                draft: 'd1',
                extensions: [],
                names: [],
              ),
            );
            await settle(tester);
            expect(api.savedDrafts, ['d1']);
            // The plugin says Saved in its panel meanwhile.
            await send(tester, PluginEventKind.panelChanged);
            final undo = find.widgetWithText(TextButton, 'Undo').hitTestable();
            expect(undo, findsOneWidget);
            final box = tester.getRect(undo);
            // Pressed anywhere on it, as long as a finger takes.
            final g = await tester.startGesture(
              box.centerLeft + const Offset(4, 0),
            );
            await tester.pump(const Duration(milliseconds: 80));
            await g.moveBy(const Offset(3, 3));
            await tester.pump(const Duration(milliseconds: 80));
            await g.up();
            await settle(tester);
            expect(api.undoneDrafts, ['d1']);
            expect(find.text('Route saved'), findsNothing);
          },
        );
      }
    }

    testWidgets('the_first_answer_while_low_fits_$n', (tester) async {
      await plugins();
      await start(tester, size);
      api.panels.remove((_plugin, 'main'));
      await openPlugin(tester);
      await to(tester, PanelHeight.low);
      expect(_summary, findsNothing);
      api.panels[(_plugin, 'main')] = _answer();
      // The line comes a frame before the panel has made room for it.
      await send(tester, PluginEventKind.panelChanged);
      expect(_summary.hitTestable(), findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('plugin_panel_low_$n', (tester) async {
      await plugins();
      await start(tester, size);
      await openPlugin(tester);
      expect(_pluginView, findsOneWidget);
      expect(_summary, findsNothing);
      await tester.drag(
        find
            .descendant(of: _pluginView, matching: find.byType(Scrollable))
            .first,
        const Offset(0, -150),
      );
      await settle(tester);
      double offset() => tester
          .state<ScrollableState>(
            find
                .descendant(
                  of: _pluginView,
                  matching: find.byType(Scrollable, skipOffstage: false),
                  skipOffstage: false,
                )
                .first,
          )
          .position
          .pixels;
      final at = offset();
      expect(at, greaterThan(0));
      final half = tester.getRect(_panel);

      await to(tester, PanelHeight.low);
      expect(
        tester.widget<Text>(_summary).data,
        'Thu 18:23 · 2 h 36 min · 16.6 nm',
      );
      expect(find.text('Line 8').hitTestable(), findsNothing);
      final low = tester.getRect(_panel);
      expect(low.height, lessThan(half.height));
      // The main button, the title, × and MOB are all in it.
      for (final f in [_go, _pluginClose, _mob, _summary]) {
        expect(f.hitTestable(), findsOneWidget);
        expect(tester.getRect(f).bottom, lessThanOrEqualTo(low.bottom + 0.5));
        expect(tester.getRect(f).top, greaterThanOrEqualTo(low.top - 0.5));
      }
      expect(
        tester.getSize(_go).shortestSide,
        greaterThanOrEqualTo(sizes.tapFloor),
      );
      await tester.tap(_go);
      await settle(tester);
      expect(api.uiActions.single.node, 'go');

      await to(tester, PanelHeight.half);
      expect(offset(), at);
      expect(_go, findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('turned_and_closed_$n', (tester) async {
      await plugins();
      await start(tester, size, view: _side);
      await openPlugin(tester);
      expect(_pluginView, findsOneWidget);
      expect(find.byKey(const Key('pluginSidePanel')), findsNothing);
      tester.view.physicalSize = _upright;
      await settle(tester);
      expect(_pluginView, findsOneWidget);
      expect(api.openPanelCalls, [_plugin]);
      await tester.tap(_pluginClose);
      await settle(tester);
      tester.view.physicalSize = _side;
      await settle(tester);
      expect(_panel, findsNothing);
      expect(api.openPanelCalls, [_plugin, null]);
    });

    testWidgets('told_while_low_$n', (tester) async {
      await plugins();
      await start(tester, size);
      await openPlugin(tester);
      await to(tester, PanelHeight.low);
      expect(api.openPanelCalls, [_plugin]);
    });

    testWidgets('swap_$n', (tester) async {
      await plugins();
      await start(tester, size);
      await openPlugin(tester);
      await send(tester, PluginEventKind.openPanel, _other);
      expect(find.text('Other panel'), findsOneWidget);
      expect(find.text('Rings panel'), findsNothing);
      expect(api.openPluginPanel, _other);
      await send(tester, PluginEventKind.closePanel, _other);
      expect(_panel, findsNothing);
      expect(api.openPluginPanel, isNull);
      // Closed by the person: not opened again, however the plugin asks.
      await openPlugin(tester);
      await tester.tap(_pluginClose);
      await settle(tester);
      await send(tester, PluginEventKind.openPanel);
      expect(_panel, findsNothing);
      // Nor after Back.
      await openPlugin(tester);
      await tester.binding.handlePopRoute();
      await settle(tester);
      expect(_panel, findsNothing);
      await send(tester, PluginEventKind.openPanel);
      expect(_panel, findsNothing);
    });

    for (final how in ['stopped', 'switched off']) {
      testWidgets('${how.replaceAll(' ', '_')}_while_low_$n', (tester) async {
        await plugins();
        if (how == 'switched off') {
          api.pluginPanelList = [_info(_plugin, menu: false)];
          api.chartButtonList = const [
            ChartButtonDto(
              plugin: _plugin,
              id: 'open',
              label: [],
              level: PluginLevelDto.info,
              opens: 'main',
              outsideOnly: false,
            ),
          ];
        }
        await start(tester, size);
        if (how == 'stopped') {
          await openPlugin(tester);
        } else {
          await tester.tap(
            find.byKey(const Key('chartButton_${_plugin}_open')),
          );
          await settle(tester);
        }
        await to(tester, PanelHeight.low);
        if (how == 'stopped') {
          api.pluginPanelList = [
            _info(
              _plugin,
              stopped: const PluginStoppedDto(
                state: PluginStateDto.stopped,
                lowStorage: false,
              ),
            ),
          ];
          await send(tester, PluginEventKind.stateChanged);
          expect(find.textContaining('has stopped'), findsOneWidget);
          expect(_go, findsNothing);
          await tester.tap(_pluginClose);
          await settle(tester);
        } else {
          await api.setPluginShown(_plugin, false);
          await send(tester, PluginEventKind.chartButtonsChanged);
        }
        expect(_panel, findsNothing);
        expect(api.openPluginPanel, isNull);
        // The chart takes taps again.
        await hold(tester, tester.getCenter(find.byType(FlutterMap)));
        expect(_menu, findsOneWidget);
      });
    }

    for (final low in [false, true]) {
      for (final mob in [false, true]) {
        testWidgets('${mob ? 'mob' : 'alarm'}_closes_a_plugin_panel'
            '${low ? '_low' : ''}_$n', (tester) async {
          await plugins();
          await start(tester, size);
          await openPlugin(tester);
          if (low) await to(tester, PanelHeight.low);
          final drag = await tester.startGesture(tester.getCenter(_handle));
          await drag.moveBy(const Offset(0, -40));
          await drag.moveBy(const Offset(0, -40));
          if (mob) {
            api.markMob();
          } else {
            api.emitAnchor(_dragging);
          }
          await settle(tester);
          expect(panel(tester).isOpen, isFalse);
          await drag.moveBy(const Offset(0, -40));
          await drag.up();
          await settle(tester);
          expect(_panel, findsNothing);
          expect(api.openPluginPanel, isNull);
          expect(tester.takeException(), isNull);
          await tester.pump(const Duration(seconds: 1));
        });
      }
    }

    for (final alarm in [false, true]) {
      testWidgets(
        '${alarm ? 'alarm_while_drawing_a_box_it_stays_away' : 'it_comes_back_after_a_box'}_$n',
        (tester) async {
          await plugins();
          api.panels[(_plugin, 'main')] = _node(
            'root',
            UiKindDto.column,
            children: [_node('a', UiKindDto.area, label: 'Area')],
          );
          await start(tester, size);
          await openPlugin(tester);
          await tester.tap(find.byKey(const Key('areaDraw_a')));
          await settle(tester);
          expect(_panel, findsNothing);
          if (alarm) {
            api.emitAnchor(_dragging);
            await settle(tester);
            for (final key in ['stopAlarmButton', 'closeAlarmButton']) {
              final button = find.byKey(Key(key)).hitTestable();
              if (button.evaluate().isEmpty) continue;
              await tester.tap(button);
              await settle(tester);
            }
          }
          // The box is still being drawn; the alarm, stopped, is not over.
          expect(
            find.byKey(const Key('areaDoneButton')).hitTestable(),
            findsOneWidget,
          );
          await tester.tap(find.byKey(const Key('areaDoneButton')));
          await settle(tester);
          expect(_pluginView, alarm ? findsNothing : findsOneWidget);
          expect(api.openPluginPanel, alarm ? isNull : _plugin);
          await tester.pump(const Duration(seconds: 1));
        },
      );
    }

    final bar = find.byKey(const Key('timeBar'));

    void forecast() {
      api.pluginNowMs = w.nowMs;
      api.fieldLayerList = [w.windLayer()];
    }

    testWidgets('time_bar_rides_$n', (tester) async {
      await plugins();
      forecast();
      await start(tester, size);
      final under = tester.getRect(bar);
      final before = view();
      await openPlugin(tester);
      Rect panelRect() => tester.getRect(_panel);
      void onTop() {
        expect(bar.hitTestable(), findsOneWidget);
        expect(tester.getRect(bar).bottom, moreOrLessEquals(panelRect().top));
        expect(tester.getRect(bar).width, _upright.width);
      }

      onTop();
      expect(view(), before);
      final shown = tester.widget<Text>(find.byKey(const Key('timeBarText')));
      await tester.tap(find.byKey(const Key('timeBarNext')));
      await settle(tester);
      final next = tester.widget<Text>(find.byKey(const Key('timeBarText')));
      expect(next.data, isNot(shown.data));
      final slider = tester.getRect(find.byKey(const Key('timeSlider')));
      await tester.tapAt(Offset(slider.right - 4, slider.center.dy));
      await settle(tester);
      expect(
        tester.widget<Text>(find.byKey(const Key('timeBarText'))).data,
        isNot(next.data),
      );
      // It follows the panel under the finger.
      final drag = await tester.startGesture(tester.getCenter(_handle));
      await drag.moveBy(const Offset(0, -40));
      await drag.moveBy(const Offset(0, -40));
      await tester.pump();
      onTop();
      await drag.up();
      await settle(tester);
      await to(tester, PanelHeight.full);
      onTop();
      // Under the strips' room, never on them or on the panel's header.
      expect(tester.getRect(bar).top, greaterThanOrEqualTo(-0.5));
      await to(tester, PanelHeight.low);
      expect(tester.getRect(bar).bottom, moreOrLessEquals(under.bottom));
      expect(
        panelRect().bottom,
        lessThanOrEqualTo(tester.getRect(bar).top + 0.5),
      );
      // Buttons stay clear of it.
      await to(tester, PanelHeight.half);
      expect(
        tester.getRect(_mapButton).bottom,
        lessThanOrEqualTo(tester.getRect(bar).top + 0.5),
      );
      await tester.tap(find.byKey(const Key('timeBarNow')));
      await settle(tester);
      await tester.tap(_pluginClose);
      await settle(tester);
      expect(tester.getRect(bar), under);
      expect(view().$3, before.$3);
      expect(tester.takeException(), isNull);
    });

    testWidgets('time_bar_on_its_side_$n', (tester) async {
      await plugins();
      forecast();
      await start(tester, size, view: _side);
      final under = tester.getRect(bar);
      final before = view();
      await openPlugin(tester);
      for (final h in PanelHeight.values) {
        await to(tester, h);
        final at = tester.getRect(bar);
        expect(bar.hitTestable(), findsOneWidget);
        expect(at.bottom, moreOrLessEquals(under.bottom));
        expect(at.right, lessThanOrEqualTo(tester.getRect(_panel).left + 0.5));
        expect(view(), before);
      }
      expect(tester.takeException(), isNull);
    });

    // What pictures from a real phone showed.

    testWidgets('the_fade_ends_above_the_main_button_$n', (tester) async {
      await plugins();
      for (final v in [_upright, _side]) {
        await start(tester, size, view: v);
        await openPlugin(tester);
        final more = find.ancestor(
          of: find.byKey(const Key('moreBelow')),
          matching: find.byType(FadeEdge),
        );
        expect(more, findsOneWidget, reason: '$v');
        expect(
          find.ancestor(of: _go, matching: find.byType(ShaderMask)),
          findsNothing,
          reason: '$v',
        );
        expect(
          tester.getRect(more).bottom,
          lessThanOrEqualTo(tester.getRect(_go).top + 0.5),
          reason: '$v',
        );
        await tester.pumpWidget(const SizedBox());
      }
    });

    testWidgets('the_time_bar_is_clear_of_the_status_bar_$n', (tester) async {
      await plugins();
      forecast();
      tester.view.padding = const FakeViewPadding(top: 40);
      await start(tester, size);
      await openPlugin(tester);
      await to(tester, PanelHeight.full);
      expect(tester.getRect(bar).top, moreOrLessEquals(40));
      expect(
        tester.getRect(bar).bottom,
        moreOrLessEquals(tester.getRect(_panel).top),
      );
    });

    for (final scale in [1.0, 2.0]) {
      testWidgets('mob_is_at_the_edge_${scale}_$n', (tester) async {
        tester.platformDispatcher.textScaleFactorTestValue = scale;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        await plugins();
        api.fix = _fix;
        await start(tester, size);
        await addMark(tester, by: const Offset(0, -100));
        final mob = find.descendant(of: _panel, matching: _mob);
        await tapMark(tester);
        final core = tester.getRect(mob);
        expect(
          tester.getRect(_close).right,
          lessThanOrEqualTo(core.left + 0.5),
        );
        await tester.tap(_close);
        await settle(tester);
        await openPlugin(tester);
        final plugin = tester.getRect(mob);
        expect(plugin.left, moreOrLessEquals(core.left));
        expect(plugin.right, moreOrLessEquals(core.right));
        expect(
          tester.getRect(_pluginClose).right,
          lessThanOrEqualTo(plugin.left + 0.5),
        );
      });
    }

    testWidgets('the_handle_is_half_as_high_$n', (tester) async {
      await plugins();
      api.fix = _fix;
      await start(tester, size);
      await openPlugin(tester);
      final name = find.byKey(const Key('pluginPanelName'));
      expect(tester.getSize(_handle).height, sizes.chartPanelGrip);
      expect(sizes.chartPanelGrip, lessThanOrEqualTo(sizes.tapFloor / 2));
      // Handle and title together are one target of a whole row or more.
      expect(
        tester.getRect(name).bottom - tester.getRect(_handle).top,
        greaterThanOrEqualTo(sizes.tapFloor),
      );
      Future<void> tapTitle() async {
        await tester.tap(name);
        await settle(tester);
      }

      await to(tester, PanelHeight.low);
      await tapTitle();
      expect(panel(tester).height, PanelHeight.half);
      await tapTitle();
      expect(panel(tester).height, PanelHeight.full);
      await tapTitle();
      expect(panel(tester).height, PanelHeight.half);
      // MOB's place and × keep their own taps.
      await tester.tap(find.descendant(of: _panel, matching: _mob));
      await settle(tester);
      expect(panel(tester).height, PanelHeight.half);
      expect(api.mobState().active, isFalse);
      await tester.drag(name, const Offset(0, 300));
      await settle(tester);
      expect(panel(tester).height, PanelHeight.low);
      await tester.tap(_pluginClose);
      await settle(tester);
      expect(_panel, findsNothing);
    });

    testWidgets('on_its_side_low_and_open_only_$n', (tester) async {
      final semantics = tester.ensureSemantics();
      await plugins();
      await start(tester, size);
      await openPlugin(tester);
      await to(tester, PanelHeight.full);
      tester.view.physicalSize = _side;
      await settle(tester);
      List<String?> actions() => [
        for (final id
            in tester
                    .getSemantics(_handle)
                    .getSemanticsData()
                    .customSemanticsActionIds ??
                const <int>[])
          CustomSemanticsAction.getAction(id)!.label,
      ];
      Future<void> tapHandle() async {
        await tester.tap(_handle);
        await settle(tester);
      }

      expect(actions(), ['Smaller']);
      await tapHandle();
      expect(panel(tester).height, PanelHeight.low);
      expect(actions(), ['Larger']);
      await tapHandle();
      expect(panel(tester).height, PanelHeight.full);
      // A small pull that comes back changes nothing.
      await tester.drag(_handle, const Offset(0, 60));
      await settle(tester);
      expect(panel(tester).height, PanelHeight.full);
      await tester.fling(_handle, const Offset(0, 100), 1000);
      await settle(tester);
      expect(panel(tester).height, PanelHeight.low);
      await tester.fling(_handle, const Offset(0, -100), 1000);
      await settle(tester);
      tester.view.physicalSize = _upright;
      await settle(tester);
      expect(panel(tester).height, PanelHeight.full);
      semantics.dispose();
    });

    for (final (view, scale) in [
      (_side, 1.0),
      (const Size(640, 360), 1.0),
      (const Size(640, 360), 2.0),
    ]) {
      testWidgets('the_figures_are_beside_the_side_panel_'
          '${view.width.toInt()}_${scale}_$n', (tester) async {
        tester.platformDispatcher.textScaleFactorTestValue = scale;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        await plugins();
        api.fix = _fix;
        await start(tester, size, view: view);
        final strip = find.byType(InstrumentStrip);
        final whole = tester.getRect(strip).width;
        await openPlugin(tester);
        expect(
          tester.getRect(strip).right,
          lessThanOrEqualTo(tester.getRect(_panel).left + 0.5),
        );
        expect(tester.takeException(), isNull);
        await to(tester, PanelHeight.low);
        final card = tester.getRect(_panel);
        final figures = tester.getRect(strip);
        // The whole width, unless the page is so short that the low card
        // still reaches down over the figures.
        if (scale == 1) expect(figures.width, whole);
        expect(
          card.bottom <= figures.top + 0.5 || figures.right <= card.left + 0.5,
          isTrue,
          reason: '$card over $figures',
        );
        await to(tester, PanelHeight.half);
        expect(tester.getRect(strip).width, lessThan(whole));
        await tester.tap(_pluginClose);
        await settle(tester);
        expect(tester.getRect(strip).width, whole);
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('the_position_is_clear_of_find_route_$n', (tester) async {
      await plugins();
      api.fix = _fix;
      api.placeButtonList = const [
        PlaceButtonDto(plugin: _plugin, command: 'route', title: 'Find route'),
      ];
      await start(tester, size);
      await addMark(tester, by: const Offset(0, -200));
      await tapMark(tester);
      expect(
        tester.getRect(find.byType(PlaceButtons)).top -
            tester.getRect(find.byKey(const Key('placePosition'))).bottom,
        greaterThanOrEqualTo(sizes.gapSmall),
      );
    });

    for (final v in [_upright, _side]) {
      final where = v == _upright ? 'upright' : 'on_its_side';
      testWidgets('a_message_stays_in_use_${where}_$n', (tester) async {
        await plugins();
        await start(tester, size, view: v);
        await hold(tester, tester.getCenter(find.byType(FlutterMap)));
        await tester.tap(find.byKey(const Key('placeAddMark')));
        await settle(tester);
        expect(api.waypoints, hasLength(1));
        final undo = find.byKey(const Key('messageAction')).hitTestable();
        expect(undo, findsOneWidget);
        // Already on screen when the panel opens, then when it grows.
        await openPlugin(tester);
        for (final h in PanelHeight.values) {
          await to(tester, h);
          expect(undo, findsOneWidget, reason: '$h');
          final at = tester.getRect(undo);
          expect(at.bottom, lessThanOrEqualTo(v.height + 0.5));
          expect(at.overlaps(tester.getRect(_pluginClose)), isFalse);
          expect(at.overlaps(tester.getRect(_mob)), isFalse);
          expect(at.shortestSide, greaterThanOrEqualTo(sizes.tapFloor));
        }
        await tester.tap(undo);
        await settle(tester);
        expect(api.waypoints, isEmpty);
        expect(find.byKey(const Key('panelMessage')), findsNothing);
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('a_message_said_at_full_is_readable_$n', (tester) async {
      await plugins();
      await start(tester, size, hintSeen: false);
      await openPlugin(tester);
      await to(tester, PanelHeight.full);
      // The hint for a tap that found nothing, said by the chart.
      api.objectsAtResult = _water;
      tester.widget<FlutterMap>(find.byType(FlutterMap)).options.onTap!(
        const TapPosition(Offset.zero, Offset.zero),
        const LatLng(18.92, 72.83),
      );
      await settle(tester);
      final words = find.text('Hold for more').hitTestable();
      expect(words, findsOneWidget);
      expect(
        tester.getRect(words).top,
        greaterThan(tester.getRect(_pluginClose).bottom),
      );
    });

    for (final platform in [TargetPlatform.android, TargetPlatform.linux]) {
      for (final scale in [1.0, 2.0]) {
        testWidgets('pinned_whole_${scale}_${platform.name}_$n', (
          tester,
        ) async {
          debugDefaultTargetPlatformOverride = platform;
          tester.platformDispatcher.textScaleFactorTestValue = scale;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          final onError = FlutterError.onError!;
          // The figures strip at the foot is not the panel's, and is wider
          // than the smallest of these screens at this text size.
          FlutterError.onError = (e) {
            if (!e.toString().contains('instrument_strip')) onError(e);
          };
          try {
            await plugins();
            api.settingsSchemas[_plugin] = '{"type":"object","properties":{}}';
            for (final v in [
              _upright,
              const Size(360, 592),
              _side,
              const Size(592, 320),
            ]) {
              final where = '$v';
              await start(tester, size, view: v);
              await openPlugin(tester);
              final panelAt = tester.getRect(_panel);
              expect(_go.hitTestable(), findsOneWidget, reason: where);
              final pin = tester.getRect(_go);
              expect(
                pin.bottom,
                lessThanOrEqualTo(panelAt.bottom + 0.5),
                reason: where,
              );
              final list = find
                  .descendant(of: _pluginView, matching: find.byType(ListView))
                  .first;
              for (final f in ['Thu 18:23', '2 h 36 min', '16.6 nm']) {
                final text = find.text(f);
                var at = tester.getRect(text);
                final shown = tester.getRect(list);
                if (at.bottom > shown.bottom + 0.5) {
                  // Only where even the full panel cannot hold them.
                  expect(
                    panelAt.height,
                    greaterThan(v.height - 2 * sizes.chartPanelTopGap - 120),
                    reason: '$where $f is cut',
                  );
                  await tester.ensureVisible(text);
                  await settle(tester);
                  at = tester.getRect(text);
                }
                expect(
                  at.bottom,
                  lessThanOrEqualTo(tester.getRect(list).bottom + 0.5),
                  reason: '$where $f',
                );
                expect(at.left, greaterThanOrEqualTo(panelAt.left - 0.5));
                expect(at.right, lessThanOrEqualTo(panelAt.right + 0.5));
                final p = tester.renderObject<RenderParagraph>(text);
                expect(
                  p.getMinIntrinsicWidth(double.infinity),
                  lessThanOrEqualTo(p.size.width + 0.5),
                  reason: '$where $f breaks a word',
                );
              }
              final title = find.byKey(const Key('pluginPanelName'));
              final settings = find.byKey(const Key('pluginPanelSettings'));
              if (settings.evaluate().isNotEmpty) {
                expect(
                  tester
                      .getRect(title)
                      .inflate(1)
                      .overlaps(tester.getRect(settings)),
                  isFalse,
                  reason: where,
                );
              }
              expect(
                find.descendant(
                  of: _pluginView,
                  matching: find.byType(IconTitle),
                ),
                findsOneWidget,
              );
              expect(
                find.descendant(
                  of: find.byType(IconTitle),
                  matching: find.byType(Icon),
                ),
                findsOneWidget,
                reason:
                    '$where ${tester.getRect(find.byType(IconTitle))} '
                    '${tester.getRect(_pluginView)}',
              );
              expect(tester.takeException(), isNull, reason: where);
              await tester.pumpWidget(const SizedBox());
            }
          } finally {
            FlutterError.onError = onError;
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }
    }

    UiNodeDto form() => _node(
      'root',
      UiKindDto.column,
      children: [
        for (var i = 0; i < 12; i++)
          _node('l$i', UiKindDto.text, text: 'Line $i'),
        _node('to', UiKindDto.position, label: 'To'),
        _node('t', UiKindDto.text, text: 'Under'),
        _node('name', UiKindDto.textField, label: 'Name'),
        for (var i = 12; i < 30; i++)
          _node('l$i', UiKindDto.text, text: 'Line $i'),
      ],
    );

    final to_ = find.byKey(const Key('panelPosition_to'));
    final pickBar = find.byKey(const Key('placePickBar'));

    Finder inPanel(Type t) => find.descendant(
      of: _pluginView,
      matching: find.byType(t, skipOffstage: false),
      skipOffstage: false,
    );

    double scrolled(WidgetTester tester) => tester
        .state<ScrollableState>(inPanel(Scrollable).first)
        .position
        .pixels;

    Future<void> tapChart(WidgetTester tester) async {
      final chart = tester.getRect(find.byType(FlutterMap));
      await tester.tapAt(chart.topLeft + const Offset(60, 120));
      await tester.pump(const Duration(milliseconds: 400));
      await settle(tester);
    }

    for (final cancel in [false, true]) {
      testWidgets('pick_keeps_the_page_${cancel ? 'cancel_' : ''}$n', (
        tester,
      ) async {
        await plugins();
        api.panels[(_plugin, 'main')] = form();
        await start(tester, size);
        await openPlugin(tester);
        await to(tester, PanelHeight.full);
        await tester.ensureVisible(to_);
        await settle(tester);
        final at = scrolled(tester);
        expect(at, greaterThan(0));
        final high = tester.getRect(_panel);
        final state = tester.state(find.byType(PluginPanelView));
        await tester.tap(to_);
        await settle(tester);
        expect(pickBar, findsOneWidget);
        expect(panel(tester).height, PanelHeight.low);
        expect(api.openPanelCalls, [_plugin]);
        if (cancel) {
          await tester.tap(
            find.descendant(of: pickBar, matching: find.text('Cancel')),
          );
          await settle(tester);
        } else {
          await tapChart(tester);
        }
        expect(pickBar, findsNothing);
        expect(tester.getRect(_panel), high);
        expect(tester.state(find.byType(PluginPanelView)), same(state));
        expect(scrolled(tester), at);
        expect(api.uiActions.length, cancel ? 0 : 1);
        await tester.pump(const Duration(seconds: 1));
      });
    }

    testWidgets('chart_row_pick_$n', (tester) async {
      await plugins();
      await start(tester, size);
      await openPlugin(tester);
      api.panelPick = const PanelPickDto(
        plugin: _plugin,
        panel: 'main',
        node: 'list',
        row: 'b',
      );
      for (final h in PanelHeight.values) {
        await to(tester, h);
        final before = tester.getRect(_panel);
        api.uiActions.clear();
        // Full leaves no chart to aim at: the chart's own tap.
        tester.widget<FlutterMap>(find.byType(FlutterMap)).options.onTap!(
          const TapPosition(Offset.zero, Offset.zero),
          const LatLng(18.92, 72.83),
        );
        await settle(tester);
        expect(api.uiActions.single.action.kind, UiActionKind.pickRow);
        expect(panel(tester).height, h);
        expect(tester.getRect(_panel), before);
      }
    });

    for (final how in ['stopped', 'switched off']) {
      testWidgets('${how.replaceAll(' ', '_')}_while_picking_$n', (
        tester,
      ) async {
        await plugins();
        api.panels[(_plugin, 'main')] = form();
        await start(tester, size);
        await openPlugin(tester);
        await tester.scrollUntilVisible(
          to_,
          100,
          scrollable: inPanel(Scrollable).first,
        );
        await settle(tester);
        await tester.tap(to_);
        await settle(tester);
        expect(pickBar, findsOneWidget);
        if (how == 'stopped') {
          api.pluginPanelList = [
            _info(
              _plugin,
              stopped: const PluginStoppedDto(
                state: PluginStateDto.stopped,
                lowStorage: false,
              ),
            ),
          ];
        } else {
          api.pluginPanelList = [_info(_other)];
          api.panels.remove((_plugin, 'main'));
        }
        await send(tester, PluginEventKind.stateChanged);
        expect(pickBar, findsNothing);
        expect(api.uiActions, isEmpty);
        // The chart takes taps again.
        await hold(tester, tester.getRect(find.byType(FlutterMap)).center / 2);
        expect(_menu, findsOneWidget);
        expect(tester.takeException(), isNull);
        await tester.pump(const Duration(seconds: 1));
      });
    }

    testWidgets('side_keyboard_$n', (tester) async {
      await plugins();
      api.panels[(_plugin, 'main')] = form();
      await start(tester, size, view: _side);
      await openPlugin(tester);
      final field = find.descendant(
        of: find.byKey(const Key('panelText_name')),
        matching: find.byType(EditableText),
      );
      await tester.scrollUntilVisible(
        field,
        100,
        scrollable: inPanel(Scrollable).first,
      );
      await settle(tester);
      await tester.tap(field);
      await settle(tester);
      tester.view.viewInsets = const FakeViewPadding(bottom: 250);
      await settle(tester);
      expect(field.hitTestable(), findsOneWidget);
      final at = tester.getRect(field);
      expect(at.top, greaterThanOrEqualTo(0));
      expect(at.bottom, lessThanOrEqualTo(_side.height - 250 + 0.5));
      expect(tester.takeException(), isNull);
    });

    testWidgets('a_short_panel_is_no_taller_than_it_needs_$n', (tester) async {
      await plugins();
      api.panels[(_plugin, 'main')] = _node(
        'root',
        UiKindDto.column,
        children: [_node('a', UiKindDto.text, text: 'Only line')],
      );
      await start(tester, size);
      await openPlugin(tester);
      final short = tester.getRect(_panel);
      expect(short.height, lessThan(_upright.height / 2 - 40));
      expect(find.text('Only line').hitTestable(), findsOneWidget);
      expect(
        tester.getRect(find.text('Only line')).bottom,
        lessThanOrEqualTo(short.bottom),
      );
      await to(tester, PanelHeight.full);
      expect(tester.getRect(_panel).height, short.height);
      // It grows past the lazy limit: half of the page again.
      api.panels[(_plugin, 'main')] = _answer();
      await send(tester, PluginEventKind.panelChanged);
      await to(tester, PanelHeight.half);
      expect(tester.getRect(_panel).height, greaterThan(short.height + 40));
      expect(tester.takeException(), isNull);
    });

    testWidgets('one_mob_under_a_dialog_$n', (tester) async {
      await plugins();
      await start(tester, size);
      await openPlugin(tester);
      bool headerMobShown() => tester
          .widget<Visibility>(
            find
                .ancestor(
                  of: find.descendant(
                    of: _panel,
                    matching: find.byKey(const Key('mobButton')),
                  ),
                  matching: find.byType(Visibility),
                )
                .first,
          )
          .visible;
      expect(headerMobShown(), isTrue);
      unawaited(
        showDialog<void>(
          context: tester.element(find.byType(FlutterMap)),
          builder: (_) => const AlertDialog(content: Text('Sure?')),
        ),
      );
      await settle(tester);
      // The panel's own steps aside for the one over the dialog.
      expect(headerMobShown(), isFalse);
      expect(_mob, findsOneWidget);
      final g = await tester.startGesture(tester.getCenter(_mob));
      await tester.pump(mobHoldDuration);
      await tester.pump(const Duration(milliseconds: 100));
      await g.up();
      await settle(tester);
      expect(api.mobState().active, isTrue);
      await tester.pump(const Duration(seconds: 1));
    });

    testWidgets('crosses_wide_$n', (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      try {
        await plugins();
        await start(tester, size, view: const Size(1200, 800));
        final row = find.byKey(const Key('menuExtra_$_plugin/main'));
        await tester.ensureVisible(row);
        await tester.tap(row);
        await settle(tester);
        expect(find.byKey(const Key('pluginSidePanel')), findsOneWidget);
        for (var turn = 0; turn < 2; turn++) {
          tester.view.physicalSize = const Size(800, 800);
          await settle(tester);
          expect(find.byKey(const Key('pluginSidePanel')), findsNothing);
          expect(_pluginView, findsOneWidget);
          tester.view.physicalSize = const Size(1200, 800);
          await settle(tester);
          expect(find.byKey(const Key('pluginSidePanel')), findsOneWidget);
          expect(_panel, findsNothing);
        }
        // Never shut in between, and shut once.
        expect(api.openPanelCalls, [_plugin]);
        await tester.tap(_pluginClose);
        await settle(tester);
        expect(api.openPanelCalls, [_plugin, null]);
        expect(tester.takeException(), isNull);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });

    for (final platform in [TargetPlatform.android, TargetPlatform.linux]) {
      testWidgets('plugin_sizes_${platform.name}_$n', (tester) async {
        debugDefaultTargetPlatformOverride = platform;
        try {
          await plugins();
          tester.view.padding = const FakeViewPadding(bottom: 48);
          for (final v in [const Size(360, 592), const Size(592, 320)]) {
            await start(tester, size, view: v, mode: ColourModeDto.night);
            await openPlugin(tester);
            for (final h in [PanelHeight.half, PanelHeight.low]) {
              await to(tester, h);
              expect(_go.hitTestable(), findsOneWidget);
              // Above the gesture bar.
              expect(
                tester.getRect(_go).bottom,
                lessThanOrEqualTo(v.height - 48 + 0.5),
              );
              for (final f in [_go, _pluginClose]) {
                expect(
                  tester.getSize(f).shortestSide,
                  greaterThanOrEqualTo(sizes.tapFloor),
                );
              }
              expect(
                v.height > v.width
                    ? tester
                              .getRect(find.byKey(const Key('pluginPanelName')))
                              .bottom -
                          tester.getRect(_handle).top
                    : tester.getSize(_handle).width,
                greaterThanOrEqualTo(sizes.tapFloor),
              );
              expect(_mob, findsOneWidget);
              expect(tester.takeException(), isNull);
            }
            await tester.pumpWidget(const SizedBox());
          }
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }
  }
}

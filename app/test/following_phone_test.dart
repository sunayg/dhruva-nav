// SPDX-License-Identifier: GPL-3.0-or-later

// Following a route on a phone, in both UI sizes: the time bar is one line
// until it is opened, and on its side the time, the route and the figures
// are a column at the right of the chart.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/widgets/instrument_strip.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'helpers/menu_pages.dart';
import 'plugin_ui_support.dart' show installInto, offerOf;
import 'plugins/weather_support.dart' as w;
import 'sheet_fixes_test.dart' show loadRoboto;

const _plugin = 'org.example.rings';
const _upright = Size(411, 914);
const _side = Size(914, 411);

const _follow = FollowStatusDto(
  nextIndex: 1,
  nextName: 'WP2',
  dtwNm: 1.5,
  btwDeg: 90,
  xteNm: 0.02,
  finished: false,
);

const _fix = PositionFixDto(
  pos: LatLonDto(lat: 18.92, lon: 72.83),
  sogKn: 5,
  cogDeg: 45,
  accuracyM: 5,
  timeMs: 1766000000000,
  source: FixSourceDto.device,
);

/// A man overboard, silenced, the chart showing.
const _mob = MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'a',
      number: 1,
      pressedAtMs: 1,
      pos: LatLonDto(lat: 18.92, lon: 72.83),
      placedByHand: false,
      movedByHand: false,
      simulated: false,
    ),
  ],
  targetId: 'a',
  guidance: MobGuidanceDto(
    distanceNm: 0.3,
    bearingDeg: 200,
    bearingMagDeg: 204,
    boat: LatLonDto(lat: 18.93, lon: 72.83),
  ),
  causes: [MobCauseDto(kind: MobCauseKind.press, acknowledged: true)],
  sounding: false,
  elapsedS: 65,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

const _mobNoPos = MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'a',
      number: 1,
      pressedAtMs: 1,
      placedByHand: false,
      movedByHand: false,
      simulated: false,
    ),
  ],
  targetId: 'a',
  causes: [MobCauseDto(kind: MobCauseKind.press, acknowledged: true)],
  sounding: false,
  elapsedS: 65,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

final _map = find.byType(FlutterMap);
final _column = find.byKey(const Key('followColumn'));
final _figures = find.byType(InstrumentStrip);
final _bar = find.byKey(const Key('timeBar'));
final _sliderPart = find.byKey(const Key('timeBarSliderPart'));
final _slider = find.byKey(const Key('timeSlider'));
final _fold = find.byKey(const Key('timeBarFold'));
final _gps = find.byKey(const Key('gpsOffBanner'));
final _mobStrip = find.byKey(const Key('mobStrip'));
final _mobButton = find.byKey(const Key('mobButton'));
final _panel = find.byKey(const Key('chartPanel'));
final _sog = find.byKey(const Key('sogValue'));

void main() {
  late FakeEngineApi api;
  late MapController map;
  late ValueNotifier<GpsOff?> gps;

  setUpAll(loadRoboto);
  setUp(() {
    api = FakeEngineApi();
    map = MapController();
    gps = ValueNotifier(null);
  });
  tearDown(() {
    map.dispose();
    gps.dispose();
    api.close();
  });

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  void followRoute({String id = 'r1'}) {
    api.routes[id] = RouteDto(
      id: id,
      name: 'Harbour $id',
      points: const [
        WaypointDto(id: 'a', name: 'WP1', pos: LatLonDto(lat: 18.9, lon: 72.8)),
        WaypointDto(id: 'b', name: 'WP2', pos: LatLonDto(lat: 19, lon: 72.8)),
      ],
    );
    api.activeId = id;
    api.activeNext = 1;
    api.follow = _follow;
  }

  Future<void> start(
    WidgetTester tester,
    UiSize size, {
    Size view = _upright,
    double scale = 1,
    bool linux = false,
    bool following = true,
    bool forecast = true,
    bool folded = false,
    EdgeInsets safe = const EdgeInsets.only(top: 24, bottom: 24),
    BearingMode bearings = BearingMode.trueOnly,
  }) async {
    if (linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    }
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    tester.view.padding = FakeViewPadding(
      left: safe.left,
      top: safe.top,
      right: safe.right,
      bottom: safe.bottom,
    );
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = scale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await installInto(api, offerOf());
    api.pluginPanelList = [
      const PluginPanelInfoDto(
        menu: true,
        plugin: _plugin,
        panel: 'main',
        title: 'Rings panel',
      ),
    ];
    api.fix = _fix;
    if (forecast) {
      api.pluginNowMs = w.nowMs;
      api.fieldLayerList = [w.windLayer()];
    }
    if (following) followRoute();
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        mapController: map,
        initialChartView: testView,
        initialSize: size,
        initialBearings: bearings,
        initialHoldHintSeen: true,
        initialInstrumentsFolded: folded,
        gpsOff: gps,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
      ),
    );
    await settle(tester);
  }

  // The override must be gone before the test body ends.
  void done() => debugDefaultTargetPlatformOverride = null;

  double share(WidgetTester tester) {
    final r = tester.getRect(_map);
    final view = tester.view.physicalSize;
    return r.width * r.height / (view.width * view.height);
  }

  Rect rect(WidgetTester tester, Finder f) => tester.getRect(f);

  /// MOB is whole, in the window, on top, and no strip is over it.
  void mobWhole(WidgetTester tester, {Iterable<Finder> strips = const []}) {
    expect(_mobButton.hitTestable(), findsOneWidget);
    final at = rect(tester, _mobButton);
    final view = tester.view.physicalSize;
    expect(at.left, greaterThanOrEqualTo(-0.5));
    expect(at.top, greaterThanOrEqualTo(-0.5));
    expect(at.right, lessThanOrEqualTo(view.width + 0.5));
    expect(at.bottom, lessThanOrEqualTo(view.height + 0.5));
    expect(at.width, greaterThanOrEqualTo(48));
    expect(at.height, greaterThanOrEqualTo(48));
    for (final key in ['topStrips', 'sideStrips', 'followColumn']) {
      final f = find.byKey(Key(key));
      if (f.evaluate().isEmpty) continue;
      expect(at.overlaps(rect(tester, f)), isFalse, reason: key);
    }
  }

  for (final size in [UiSize.comfortable, UiSize.compact]) {
    final n = size.name;

    for (final linux in [false, true]) {
      final os = linux ? '_as_linux' : '';

      testWidgets('upright_the_chart_keeps_most_of_the_screen_$n$os', (
        tester,
      ) async {
        await start(tester, size, linux: linux);
        expect(_column, findsNothing);
        expect(share(tester), greaterThanOrEqualTo(0.64));
        mobWhole(tester);
        expect(tester.takeException(), isNull);
        done();
      });

      testWidgets('upright_at_large_text_half_the_screen_$n$os', (
        tester,
      ) async {
        await start(tester, size, linux: linux, scale: 2);
        expect(share(tester), greaterThanOrEqualTo(0.5));
        mobWhole(tester);
        expect(tester.takeException(), isNull);
        done();
      });

      testWidgets('on_its_side_a_column_at_the_right_$n$os', (tester) async {
        await start(
          tester,
          size,
          view: _side,
          linux: linux,
          safe: const EdgeInsets.only(top: 24, bottom: 24, right: 48),
        );
        expect(_column, findsOneWidget);
        final column = rect(tester, _column);
        final chart = rect(tester, _map);
        // 52.3 % in Comfortable, whose column is wide enough for three
        // figures across; 58 % in Compact.
        expect(share(tester), greaterThanOrEqualTo(0.52));
        expect(column.right, _side.width);
        expect(column.top, 0);
        expect(column.bottom, _side.height);
        expect(chart.right, lessThanOrEqualTo(column.left + 0.5));
        expect(chart.top, 0);
        // Clear of the system's bar and cut-out.
        for (final f in [_sog, _fold, find.byKey(const Key('followStop'))]) {
          final r = rect(tester, f);
          expect(r.right, lessThanOrEqualTo(_side.width - 48 + 0.5));
          expect(r.top, greaterThanOrEqualTo(24 - 0.5));
          expect(r.left, greaterThanOrEqualTo(column.left));
        }
        // The time, the route, then the figures.
        final time = rect(tester, _bar);
        final line = rect(tester, find.byKey(const Key('followLine')));
        expect(time.bottom, lessThanOrEqualTo(line.top + 0.5));
        expect(line.bottom, lessThanOrEqualTo(rect(tester, _sog).top + 0.5));
        expect(_slider, findsNothing);
        mobWhole(tester);
        expect(tester.takeException(), isNull);
        done();
      });
    }

    for (final bearings in [BearingMode.trueOnly, BearingMode.magnetic]) {
      testWidgets('on_its_side_all_six_figures_in_view_${bearings.name}_$n', (
        tester,
      ) async {
        // A phone's cut-out on the left, as measured on a real one.
        const safe = EdgeInsets.only(left: 49, top: 24, bottom: 24);
        await start(tester, size, view: _side, safe: safe, bearings: bearings);
        expect(_bar, findsOneWidget);
        expect(find.byKey(const Key('followLine')), findsOneWidget);
        expect(find.textContaining('More below'), findsNothing);
        final labels = ['SOG kn', 'COG', 'XTE nm', 'DTW nm', 'BTW', 'POS'];
        final cells = [
          for (final label in labels)
            find.descendant(
              of: _figures,
              matching: find.textContaining(RegExp('^$label')),
            ),
        ];
        for (final cell in cells) {
          expect(cell, findsOneWidget);
        }
        final at = [for (final cell in cells) rect(tester, cell)];
        // Two rows of three. Compact stays narrower, in two columns: its
        // figures are all in view without the width.
        if (size == UiSize.comfortable) {
          for (var i = 0; i < 3; i++) {
            expect(at[i].top, closeTo(at[0].top, 0.5), reason: labels[i]);
            expect(
              at[i + 3].top,
              closeTo(at[3].top, 0.5),
              reason: labels[i + 3],
            );
            expect(at[i + 3].left, closeTo(at[i].left, 0.5));
          }
        }
        final column = rect(tester, _column);
        final pos = find.byKey(const Key('positionCell'));
        for (final f in [
          ...cells,
          _sog,
          find.byKey(const Key('btwValue')),
          pos,
          find.descendant(of: pos, matching: find.byType(Text)).last,
        ]) {
          final r = rect(tester, f);
          expect(f.hitTestable(), findsOneWidget);
          expect(r.left, greaterThanOrEqualTo(column.left));
          expect(r.right, lessThanOrEqualTo(column.right + 0.5));
          expect(r.bottom, lessThanOrEqualTo(_side.height - 24 + 0.5));
        }
        mobWhole(tester);
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('the_slider_opens_under_the_chart_$n', (tester) async {
      for (final view in [_upright, _side]) {
        await start(tester, size, view: view);
        expect(_slider, findsNothing);
        await tester.tap(_fold);
        await settle(tester);
        expect(_slider, findsOneWidget);
        final chart = rect(tester, _map);
        final slider = rect(tester, _slider);
        expect(slider.top, greaterThanOrEqualTo(chart.bottom - 0.5));
        expect(slider.left, greaterThanOrEqualTo(chart.left - 0.5));
        expect(slider.right, lessThanOrEqualTo(chart.right + 0.5));
        expect(slider.bottom, lessThanOrEqualTo(view.height - 24 + 0.5));
        mobWhole(tester);
        await tester.tap(_fold);
        await settle(tester);
        expect(_slider, findsNothing);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      }
    });

    testWidgets('each_route_followed_starts_folded_$n', (tester) async {
      await start(tester, size, following: false);
      // Without a route the bar is as ever.
      expect(_slider, findsOneWidget);
      expect(_fold, findsNothing);
      followRoute();
      api.emit(const EngineEventDto(kind: EngineEventKind.follow));
      await settle(tester);
      expect(_slider, findsNothing);
      await tester.tap(_fold);
      await settle(tester);
      expect(_slider, findsOneWidget);
      followRoute(id: 'r2');
      api.emit(const EngineEventDto(kind: EngineEventKind.follow));
      await settle(tester);
      expect(_slider, findsNothing);
      expect(tester.takeException(), isNull);
    });

    testWidgets('stop_brings_back_todays_layout_$n', (tester) async {
      for (final view in [_upright, _side]) {
        await start(tester, size, view: view, following: false);
        final chart = rect(tester, _map);
        followRoute();
        api.emit(const EngineEventDto(kind: EngineEventKind.follow));
        await settle(tester);
        expect(_column, view == _side ? findsOneWidget : findsNothing);
        await tester.ensureVisible(find.byKey(const Key('followStop')));
        await settle(tester);
        await tester.tap(find.byKey(const Key('followStop')));
        await settle(tester);
        await tester.tap(find.text('Stop').last);
        await settle(tester);
        expect(_column, findsNothing);
        expect(_slider, findsOneWidget);
        expect(_fold, findsNothing);
        expect(rect(tester, _map), chart);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      }
    });

    testWidgets('a_wide_window_is_as_ever_$n', (tester) async {
      await start(tester, size, view: const Size(1280, 800));
      expect(_column, findsNothing);
      expect(_fold, findsNothing);
      expect(_slider, findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('turning_and_panels_keep_the_chart_$n', (tester) async {
      await start(tester, size);
      final state = tester.state(_map);
      final centre = map.camera.center;
      final zoom = map.camera.zoom;
      void kept(String when) {
        expect(tester.state(_map), same(state), reason: when);
        expect(map.camera.zoom, zoom, reason: when);
        expect(
          (map.camera.center.latitude - centre.latitude).abs(),
          lessThan(1e-6),
          reason: when,
        );
        expect(
          (map.camera.center.longitude - centre.longitude).abs(),
          lessThan(1e-6),
          reason: when,
        );
        expect(tester.takeException(), isNull, reason: when);
      }

      tester.view.physicalSize = _side;
      await settle(tester);
      expect(_column, findsOneWidget);
      kept('on its side');
      await tester.tap(find.byKey(const Key('menuButton')).hitTestable());
      await settle(tester);
      final row = find.byKey(const Key('menuExtra_$_plugin/main'));
      await tester.ensureVisible(row);
      await settle(tester);
      await tester.tap(row);
      await settle(tester);
      expect(_panel, findsOneWidget);
      // With a panel open, as ever: the figures under what is left.
      expect(_column, findsNothing);
      expect(
        rect(tester, _figures).right,
        lessThanOrEqualTo(rect(tester, _panel).left + 0.5),
      );
      kept('a panel');
      await tester.tap(find.byKey(const Key('pluginPanelClose')));
      await settle(tester);
      expect(_column, findsOneWidget);
      kept('the panel closed');
      tester.view.physicalSize = _upright;
      await settle(tester);
      expect(_column, findsNothing);
      kept('upright again');
    });

    testWidgets('a_panel_upright_carries_the_folded_bar_$n', (tester) async {
      await start(tester, size);
      await tester.tap(find.byKey(const Key('menuButton')).hitTestable());
      await settle(tester);
      final row = find.byKey(const Key('menuExtra_$_plugin/main'));
      await tester.ensureVisible(row);
      await settle(tester);
      await tester.tap(row);
      await settle(tester);
      expect(_fold, findsOneWidget);
      expect(_slider, findsNothing);
      await tester.tap(_fold);
      await settle(tester);
      expect(_slider, findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('a_route_drawn_or_a_mark_placed_is_as_ever_$n', (tester) async {
      await start(tester, size, view: _side);
      expect(_column, findsOneWidget);
      await newRouteFromMenu(tester);
      await settle(tester);
      expect(find.byKey(const Key('cancelEditButton')), findsOneWidget);
      expect(_column, findsNothing);
      await tester.tap(find.byKey(const Key('cancelEditButton')));
      await settle(tester);
      expect(_column, findsOneWidget);
      // No position for the mark: it has to be placed.
      api.emitMob(_mobNoPos);
      await settle(tester);
      final chartButton = find.byKey(const Key('mobChartButton'));
      if (chartButton.evaluate().isNotEmpty) {
        await tester.tap(chartButton);
        await settle(tester);
      }
      // In a MOB the layout is as ever, whole strip and all.
      expect(_column, findsNothing);
      await tester.tap(find.byKey(const Key('mobStripPlaceButton')));
      await settle(tester);
      expect(find.byKey(const Key('pickPlaceButton')), findsOneWidget);
      expect(_column, findsNothing);
      expect(tester.takeException(), isNull);
    });

    for (final scale in [1.0, 2.0]) {
      for (final (view, linux) in const [
        (Size(914, 411), false),
        (Size(640, 360), false),
        (Size(640, 360), true),
        (Size(360, 640), false),
        (Size(360, 640), true),
      ]) {
        final what =
            '${view.width.toInt()}_x${scale.toInt()}_$n'
            '${linux ? '_as_linux' : ''}';
        testWidgets('strips_whole_and_mob_clear_$what', (tester) async {
          api.simulating.value = false;
          await start(tester, size, view: view, scale: scale, linux: linux);
          gps.value = GpsOff.locationOff;
          await settle(tester);
          final onSide = view.width > view.height;
          expect(_column, onSide ? findsOneWidget : findsNothing);
          mobWhole(tester, strips: [_gps]);
          final strips = rect(
            tester,
            find.byKey(
              Key(
                onSide ||
                        find.byKey(const Key('topStrips')).evaluate().isNotEmpty
                    ? 'topStrips'
                    : 'sideStrips',
              ),
            ),
          );
          final chart = rect(tester, _map);
          expect(chart.top, greaterThanOrEqualTo(strips.bottom - 0.5));
          if (onSide) {
            final column = rect(tester, _column);
            expect(strips.right, lessThanOrEqualTo(column.left + 0.5));
          }
          // The strip, whole, by scrolling at most.
          await tester.ensureVisible(_gps);
          await settle(tester);
          final at = rect(tester, _gps);
          expect(at.top, greaterThanOrEqualTo(strips.top - 0.5));
          if (at.height <= strips.height) {
            expect(at.bottom, lessThanOrEqualTo(strips.bottom + 0.5));
          }
          // The first figures need no scrolling.
          expect(_sog.hitTestable(), findsOneWidget);
          expect(
            rect(tester, _sog).bottom,
            lessThanOrEqualTo(view.height + 0.5),
          );
          // The slider gives way before MOB does.
          await tester.ensureVisible(_fold);
          await settle(tester);
          await tester.tap(_fold);
          await settle(tester);
          mobWhole(tester, strips: [_gps]);
          expect(tester.takeException(), isNull);
          done();
        });
      }

      testWidgets('with_a_man_overboard_640_x${scale.toInt()}_$n', (
        tester,
      ) async {
        // As good as today: the layout without a route, and a route followed
        // takes no more of the chart or of MOB.
        Future<List<Rect?>> run(bool following) async {
          await start(
            tester,
            size,
            view: const Size(640, 360),
            scale: scale,
            following: following,
          );
          gps.value = GpsOff.locationOff;
          api.emitMob(_mob);
          await settle(tester);
          final chartButton = find.byKey(const Key('mobChartButton'));
          if (chartButton.evaluate().isNotEmpty) {
            await tester.tap(chartButton);
            await settle(tester);
          }
          expect(_mobStrip, findsOneWidget);
          expect(_column, findsNothing);
          // A strip that today's layout already cuts is not judged here.
          tester.takeException();
          final found = [
            _mobButton.hitTestable().evaluate().isEmpty
                ? null
                : rect(tester, _mobButton),
            rect(tester, _mobStrip),
            rect(tester, _map),
          ];
          await tester.pumpWidget(const SizedBox.shrink());
          return found;
        }

        final today = await run(false);
        final now = await run(true);
        // At 200 % today's layout has no room for the button itself (with
        // no route either).
        if (scale == 1) expect(today[0], isNotNull);
        if (today[0] != null) expect(now[0]?.size, today[0]!.size);
        expect(now[1], today[1]);
        expect(now[2]!.width, today[2]!.width);
        if (scale == 1) {
          expect(now[2]!.height, greaterThanOrEqualTo(today[2]!.height));
        }
      });
    }

    testWidgets('position_lost_while_following_on_its_side_$n', (tester) async {
      await start(tester, size, view: _side);
      gps.value = GpsOff.locationOff;
      api.positionOld = true;
      api.emit(const EngineEventDto(kind: EngineEventKind.positionOld));
      await settle(tester);
      expect(_gps, findsOneWidget);
      expect(_column, findsOneWidget);
      expect(tester.widget<Text>(_sog).data, '--.-');
      expect(
        find.descendant(of: _column, matching: find.text('--.-')),
        findsWidgets,
      );
      expect(
        rect(tester, _gps).right,
        lessThanOrEqualTo(rect(tester, _column).left + 0.5),
      );
      mobWhole(tester);
      expect(tester.takeException(), isNull);
    });

    testWidgets('folded_figures_on_its_side_$n', (tester) async {
      await start(tester, size, view: _side, folded: true);
      expect(_column, findsOneWidget);
      expect(_bar, findsOneWidget);
      expect(find.byKey(const Key('followLine')), findsOneWidget);
      expect(
        find.byKey(const Key('instrumentsFolded')),
        size == UiSize.compact ? findsOneWidget : findsNothing,
      );
      expect(tester.takeException(), isNull);
    });

    testWidgets('no_time_layer_no_time_line_$n', (tester) async {
      await start(tester, size, view: _side, forecast: false);
      expect(_column, findsOneWidget);
      expect(_bar, findsNothing);
      expect(_sliderPart, findsNothing);
      expect(
        rect(tester, find.byKey(const Key('followLine'))).top,
        lessThanOrEqualTo(24 + 16),
      );
      expect(tester.takeException(), isNull);
    });
  }
}

// SPDX-License-Identifier: GPL-3.0-or-later

/// A plugin's place (hint `chart`) is dragged on the chart. A tap on it is
/// the chart's. Nothing is dragged while something else has the chart.
library;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_notice_sound.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:material_ui/material_ui.dart';

import '../fakes/test_view.dart';
import '../plugin_ui_support.dart';
import '../helpers/menu_pages.dart';

const _panel = 'main';
const _layer = 'line';
const _narrow = Size(500, 900);
const _wide = Size(1400, 800);
const _phone = Size(400, 800);
const _handle = Key('placeHandle_$ringsId/$_panel/from');
const _ring = Key('placeDragMarker');

/// Where the chart opens: the middle of it.
const _from = LatLonDto(lat: 18.92, lon: 72.83);

const _sizes = [
  Variant(UiDensity.compact, true, ColourModeDto.day),
  Variant(UiDensity.comfortable, false, ColourModeDto.day),
  Variant(UiDensity.comfortable, true, ColourModeDto.night),
];

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  LatLonDto? at,
  String? off,
  bool hint = true,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  at: at,
  off: off,
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: hint && kind == UiKindDto.position
      ? const [UiHintDto(name: 'chart', value: _layer)]
      : const [],
  pickRows: const [],
);

UiNodeDto _position({LatLonDto? at = _from, String? off, bool hint = true}) =>
    _node(
      'from',
      UiKindDto.position,
      label: 'From',
      at: at,
      off: off,
      hint: hint,
    );

/// The panel over the chart, with a plugin's panel in it.
final _pluginPanel = find.ancestor(
  of: find.byType(PluginPanelView),
  matching: find.byKey(const Key('chartPanel')),
);

void main() {
  late FakeEngineApi api;

  void panel(UiNodeDto child, {String? off}) => api.panels[(ringsId, _panel)] =
      _node('root', UiKindDto.column, off: off, children: [child]);

  void layer({bool on = true}) => api.pluginLayerList = [
    PluginLayerInfoDto(
      plugin: ringsId,
      layer: _layer,
      name: 'Line',
      on_: on,
      opacity: 1,
      stopped: false,
      timed: false,
      timeState: 0,
    ),
  ];

  void event(PluginEventKind kind) => api.emitPluginEvent(
    PluginEventDto(
      kind: kind,
      plugin: ringsId,
      panel: _panel,
      layer: _layer,
      extensions: const [],
      names: const [],
    ),
  );

  setUp(() async {
    api = FakeEngineApi();
    await installInto(api, offerOf());
    api.pluginPanelList = const [
      PluginPanelInfoDto(
        menu: true,
        plugin: ringsId,
        panel: _panel,
        title: 'Rings panel',
      ),
    ];
    layer();
    panel(_position());
  });
  tearDown(() => api.close());

  Future<void> settle(WidgetTester tester) async {
    // Not pumpAndSettle: the alarm and MOB screens keep moving.
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> start(
    WidgetTester tester,
    Variant v, {
    Size size = _narrow,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
        noticeSound: FakeNoticeSound(),
        initialSize: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
      ),
    );
    await settle(tester);
  }

  MapCamera camera(WidgetTester tester) =>
      tester.widget<FlutterMap>(find.byType(FlutterMap)).mapController!.camera;

  Offset screenOf(WidgetTester tester, LatLonDto at) =>
      tester.getTopLeft(find.byType(FlutterMap)) +
      camera(tester).latLngToScreenOffset(LatLng(at.lat, at.lon));

  LatLng placeAt(WidgetTester tester, Offset global) => camera(
    tester,
  ).screenOffsetToLatLng(global - tester.getTopLeft(find.byType(FlutterMap)));

  Future<void> drag(
    WidgetTester tester,
    Offset from,
    Offset by, {
    PointerDeviceKind kind = PointerDeviceKind.touch,
  }) async {
    final g = await tester.startGesture(from, kind: kind);
    for (var i = 0; i < 10; i++) {
      await g.moveBy(by / 10);
      await tester.pump(const Duration(milliseconds: 16));
    }
    await g.up();
    await tester.pump(const Duration(milliseconds: 100));
  }

  /// A drag begun on the handle and still held.
  Future<TestGesture> hold(WidgetTester tester) async {
    final g = await tester.startGesture(screenOf(tester, _from));
    await g.moveBy(const Offset(40, 0));
    await g.moveBy(const Offset(40, 0));
    await tester.pump(const Duration(milliseconds: 16));
    expect(find.byKey(_ring), findsOneWidget);
    return g;
  }

  void expectSent(LatLng want) {
    final a = api.uiActions.single;
    expect((a.plugin, a.panel, a.node), (ringsId, _panel, 'from'));
    expect(a.action.kind, UiActionKind.setPosition);
    expect(a.action.at!.lat, closeTo(want.latitude, 1e-6));
    expect(a.action.at!.lon, closeTo(want.longitude, 1e-6));
    expect(a.action.name, isNull);
  }

  for (final v in _sizes) {
    group(v.name, () {
      void both(String name, Future<void> Function(WidgetTester) body) {
        testWidgets(name, (tester) async {
          if (v.linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          try {
            await body(tester);
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }

      both('a drag refused with no words still says so', (tester) async {
        await start(tester, v);
        api.pluginPressError = const BridgeError(
          kind: BridgeErrorKind.store,
          message: '',
        );
        await drag(tester, screenOf(tester, _from), const Offset(80, 0));
        expect(find.text('Something went wrong. Try again.'), findsOneWidget);
      });

      for (final kind in [PointerDeviceKind.touch, PointerDeviceKind.mouse]) {
        both('a ${kind.name} drag moves the place, not the chart', (
          tester,
        ) async {
          await start(tester, v);
          final sizes = DhruvaSizes.of(tester.element(find.byType(FlutterMap)));
          expect(
            tester.getSize(find.byKey(_handle)),
            Size.square(sizes.tapFloor),
          );
          expect(
            tester.getCenter(find.byKey(_handle)),
            offsetMoreOrLessEquals(screenOf(tester, _from)),
          );
          final centre = camera(tester).center;
          // Taken off centre: the place moves as far as the pointer does.
          final from = screenOf(tester, _from) + const Offset(10, -8);
          const by = Offset(60, -80);
          final want = placeAt(tester, screenOf(tester, _from) + by);
          await drag(tester, from, by, kind: kind);
          expectSent(want);
          expect(camera(tester).center, centre);
          // The ring stays at the new place, then goes. No panel opened.
          expect(
            tester.getCenter(find.byKey(_ring)),
            offsetMoreOrLessEquals(screenOf(tester, _from) + by),
          );
          expect(find.text('Rings panel'), findsNothing);
          await tester.pump(const Duration(seconds: 2));
          expect(find.byKey(_ring), findsNothing);
        });
      }

      both('the ring follows the pointer, and goes when the panel says the '
          'place', (tester) async {
        await start(tester, v);
        final g = await hold(tester);
        expect(
          tester.getCenter(find.byKey(_ring)),
          offsetMoreOrLessEquals(screenOf(tester, _from) + const Offset(80, 0)),
        );
        await g.up();
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.byKey(_ring), findsOneWidget);
        panel(_position(at: api.uiActions.single.action.at));
        event(PluginEventKind.panelChanged);
        await settle(tester);
        expect(find.byKey(_ring), findsNothing);
        expect(find.byKey(_handle), findsOneWidget);
      });

      both('a tap on the handle is the chart\'s', (tester) async {
        await start(tester, v);
        await tester.tapAt(screenOf(tester, _from));
        await settle(tester);
        expect(api.panelPickTaps, hasLength(1));
        expect(api.uiActions, isEmpty);
        expect(find.byKey(_ring), findsNothing);
      });

      both('a hold on the handle takes the place, and drops no mark', (
        tester,
      ) async {
        await start(tester, v);
        final g = await tester.startGesture(screenOf(tester, _from));
        await tester.pump(const Duration(milliseconds: 700));
        expect(find.byKey(_ring), findsOneWidget);
        final want = placeAt(
          tester,
          screenOf(tester, _from) + const Offset(50, 0),
        );
        await g.moveBy(const Offset(50, 0));
        await tester.pump(const Duration(milliseconds: 16));
        await g.up();
        await settle(tester);
        expectSent(want);
        expect((await api.listMarksPage(0, 1)).total, 0);
      });

      both('a hold let go in place moves nothing', (tester) async {
        await start(tester, v);
        final g = await tester.startGesture(screenOf(tester, _from));
        await tester.pump(const Duration(milliseconds: 700));
        await g.up();
        await settle(tester);
        expect(api.uiActions, isEmpty);
        expect((await api.listMarksPage(0, 1)).total, 0);
        expect(find.byKey(_ring), findsNothing);
      });

      both('a pinch starting on the handle zooms the chart', (tester) async {
        await start(tester, v);
        final zoom = camera(tester).zoom;
        final at = screenOf(tester, _from);
        final a = await tester.startGesture(at);
        final b = await tester.startGesture(at + const Offset(60, 0));
        for (var i = 0; i < 10; i++) {
          await a.moveBy(const Offset(-10, 0));
          await b.moveBy(const Offset(10, 0));
          await tester.pump(const Duration(milliseconds: 16));
        }
        await a.up();
        await b.up();
        await settle(tester);
        expect(camera(tester).zoom, greaterThan(zoom));
        expect(api.uiActions, isEmpty);
      });

      both('a cancelled drag sends nothing', (tester) async {
        await start(tester, v);
        final g = await hold(tester);
        await g.cancel();
        await tester.pump(const Duration(milliseconds: 100));
        expect(api.uiActions, isEmpty);
        expect(find.byKey(_ring), findsNothing);
      });

      both('a refused move says so', (tester) async {
        await start(tester, v);
        api.setPluginState(ringsId, PluginStateDto.stopped);
        await drag(tester, screenOf(tester, _from), const Offset(60, 0));
        expect(
          find.widgetWithText(SnackBar, 'plugin is not running'),
          findsOneWidget,
        );
        expect(find.byKey(_ring), findsNothing);
      });

      both('the handle is named for a screen reader', (tester) async {
        final semantics = tester.ensureSemantics();
        await start(tester, v);
        expect(find.bySemanticsLabel('From'), findsOneWidget);
        expect(
          tester.getSemantics(find.bySemanticsLabel('From')).hint,
          'Drag to move',
        );
        semantics.dispose();
      });

      if (v.linux) {
        both('the mouse shows it can be moved', (tester) async {
          await start(tester, v);
          final mouse = await tester.createGesture(
            kind: PointerDeviceKind.mouse,
          );
          await mouse.addPointer(location: Offset.zero);
          addTearDown(mouse.removePointer);
          await mouse.moveTo(screenOf(tester, _from));
          await tester.pump();
          expect(
            RendererBinding.instance.mouseTracker.debugDeviceActiveCursor(1),
            SystemMouseCursors.move,
          );
        });
      }

      group('no handle', () {
        Future<void> none(WidgetTester tester) async {
          await start(tester, v);
          expect(find.byKey(_handle), findsNothing);
        }

        both('without the hint', (tester) async {
          panel(_position(hint: false));
          await none(tester);
        });
        both('with no place set', (tester) async {
          panel(_position(at: null));
          await none(tester);
        });
        both('greyed out', (tester) async {
          panel(_position(off: 'Working'));
          await none(tester);
        });
        both('under a greyed-out parent', (tester) async {
          panel(_position(), off: '');
          await none(tester);
        });
        both('with the layer off', (tester) async {
          layer(on: false);
          await none(tester);
        });
        both('with the plugin hidden', (tester) async {
          api.hiddenPlugins.add(ringsId);
          await none(tester);
        });
      });

      group('a drag under way ends, and nothing is sent', () {
        Future<void> ends(
          WidgetTester tester,
          Future<void> Function() by,
        ) async {
          await start(tester, v);
          final g = await hold(tester);
          await by();
          await settle(tester);
          expect(find.byKey(_ring), findsNothing);
          await g.moveBy(const Offset(20, 0));
          await g.up();
          await settle(tester);
          expect(api.uiActions, isEmpty);
        }

        both('when the layer goes off', (tester) async {
          await ends(tester, () async {
            layer(on: false);
            event(PluginEventKind.layerChanged);
          });
        });
        both('when the node goes', (tester) async {
          await ends(tester, () async {
            panel(_node('other', UiKindDto.divider));
            event(PluginEventKind.panelChanged);
          });
        });
        both('when the node changes', (tester) async {
          await ends(tester, () async {
            panel(_position(at: const LatLonDto(lat: 18.9, lon: 72.8)));
            event(PluginEventKind.panelChanged);
          });
        });
        both('when an alarm starts', (tester) async {
          api.boat = true;
          api.config = const AnchorConfigDto(
            anchor: LatLonDto(lat: 15.4, lon: 73.8),
            radiusM: 40,
          );
          await ends(tester, () async {
            api.emitAnchor(
              const AnchorStateDto(
                kind: AnchorStateKind.dragging,
                isAlarm: true,
                distanceM: 87,
              ),
            );
          });
          expect(find.byKey(_handle), findsNothing);
        });
        both('on man overboard', (tester) async {
          await ends(tester, () async => api.markMob());
          expect(find.byKey(_handle), findsNothing);
        });
      });

      group('no handle while something else has the chart', () {
        Future<void> menu(WidgetTester tester, Key row) async {
          final button = find.byKey(const Key('menuButton')).hitTestable();
          if (button.evaluate().isNotEmpty) {
            await tester.tap(button);
            await tester.pumpAndSettle();
          }
          await tester.ensureVisible(find.byKey(row));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(row));
          await tester.pumpAndSettle();
        }

        both('a route edit', (tester) async {
          await start(tester, v);
          await newRouteFromMenu(tester);
          expect(find.byKey(_handle), findsNothing);
        });

        both('a place pick', (tester) async {
          await start(tester, v, size: _wide);
          await menu(tester, const Key('menuExtra_$ringsId/$_panel'));
          expect(find.byKey(_handle), findsOneWidget);
          await tester.tap(find.byKey(const Key('panelPosition_from')));
          await tester.pumpAndSettle();
          expect(find.byKey(_handle), findsNothing);
        });
      });

      both('over 180 degrees', (tester) async {
        const near = LatLonDto(lat: 0, lon: 179.9);
        panel(_position(at: near));
        await start(tester, v);
        tester
            .widget<FlutterMap>(find.byType(FlutterMap))
            .mapController!
            .move(const LatLng(0, 179.9), 9);
        await settle(tester);
        final at = screenOf(tester, near);
        expect(
          tester.getCenter(find.byKey(_handle)),
          offsetMoreOrLessEquals(at),
        );
        // 0.1° is about 36 px at zoom 9.
        await drag(tester, at, const Offset(120, 0));
        final sent = api.uiActions.single.action.at!;
        expect(sent.lon, lessThan(-179));
        expect(sent.lon, greaterThan(-180));
        final east = 360 / (256 * 512) * 120;
        expect(sent.lon, closeTo(179.9 + east - 360, 1e-6));
      });

      both('from the other side of 180 degrees', (tester) async {
        const near = LatLonDto(lat: 0, lon: 179.95);
        panel(_position(at: near));
        await start(tester, v);
        tester
            .widget<FlutterMap>(find.byType(FlutterMap))
            .mapController!
            .move(const LatLng(0, -179.9), 9);
        await settle(tester);
        final at = screenOf(tester, const LatLonDto(lat: 0, lon: -180.05));
        expect(
          tester.getCenter(find.byKey(_handle)),
          offsetMoreOrLessEquals(at),
        );
        await drag(tester, at, const Offset(-40, 0));
        final sent = api.uiActions.single.action.at!;
        expect(sent.lon, closeTo(179.95 - 360 / (256 * 512) * 40, 1e-6));
      });

      group('a place picked from a sheet is left in sight', () {
        const pickFrom = Key('panelPosition_from');

        Future<void> openFromMenu(WidgetTester tester) async {
          await tester.tap(find.byKey(const Key('menuButton')).hitTestable());
          await tester.pumpAndSettle();
          const row = Key('menuExtra_$ringsId/$_panel');
          await tester.ensureVisible(find.byKey(row));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(row));
          await tester.pumpAndSettle();
        }

        Future<void> openFromButton(WidgetTester tester) async {
          await tester.tap(find.byKey(const Key('chartButton_${ringsId}_go')));
          await tester.pumpAndSettle();
        }

        for (final (how, open) in [
          ('menu', openFromMenu),
          ('button', openFromButton),
        ]) {
          for (final low in [true, false]) {
            both(
              '${low ? 'picked low, the chart moves' : 'picked high, it stays'}'
              ' ($how)',
              (tester) async {
                api.chartButtonList = const [
                  ChartButtonDto(
                    plugin: ringsId,
                    id: 'go',
                    label: [],
                    level: PluginLevelDto.info,
                    opens: _panel,
                    outsideOnly: false,
                  ),
                ];
                await start(tester, v, size: _phone);
                // Following the boat.
                api.emitFix(
                  const PositionFixDto(
                    pos: _from,
                    sogKn: 0,
                    accuracyM: 5,
                    timeMs: 1766000000000,
                    source: FixSourceDto.device,
                  ),
                );
                await settle(tester);
                await open(tester);
                // Under "Show on the chart" it may start below the fold.
                await tester.ensureVisible(find.byKey(pickFrom));
                await tester.pumpAndSettle();
                await tester.tap(find.byKey(pickFrom));
                await tester.pumpAndSettle();
                final chart = tester.getRect(find.byType(FlutterMap));
                final at = Offset(
                  chart.center.dx,
                  low ? chart.bottom - 100 : chart.top + 150,
                );
                final picked = placeAt(tester, at);
                final before = camera(tester).center;
                await tester.tapAt(at);
                await tester.pump(const Duration(milliseconds: 400));
                await tester.pumpAndSettle();
                final top = tester.getRect(_pluginPanel).top;
                final now = screenOf(
                  tester,
                  LatLonDto(lat: picked.latitude, lon: picked.longitude),
                );
                expect(now.dy, lessThan(top));
                expect(now.dy, greaterThan(chart.top));
                if (low) {
                  expect(camera(tester).center, isNot(before));
                  // It no longer follows the boat.
                  final moved = camera(tester).center;
                  api.emitFix(
                    const PositionFixDto(
                      pos: LatLonDto(lat: 18.93, lon: 72.84),
                      sogKn: 5,
                      accuracyM: 5,
                      timeMs: 1766000001000,
                      source: FixSourceDto.device,
                    ),
                  );
                  await settle(tester);
                  expect(camera(tester).center, moved);
                  // The sheet gone, it follows again.
                  await tester.tap(find.byKey(const Key('pluginPanelClose')));
                  await tester.pumpAndSettle();
                  api.emitFix(
                    const PositionFixDto(
                      pos: LatLonDto(lat: 18.95, lon: 72.86),
                      sogKn: 5,
                      accuracyM: 5,
                      timeMs: 1766000002000,
                      source: FixSourceDto.device,
                    ),
                  );
                  await settle(tester);
                  expect(camera(tester).center.latitude, closeTo(18.95, 1e-6));
                } else {
                  expect(camera(tester).center, before);
                }
              },
            );
          }
        }
      });
    });
  }
}

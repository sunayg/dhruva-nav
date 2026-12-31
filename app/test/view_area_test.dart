// SPDX-License-Identifier: GPL-3.0-or-later

// An area item with the hint `area` = `view`: the chart stays live above the
// panel and the box under the dashed frame goes to the plugin.

import 'dart:math' as math;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_watch.dart';
import 'package:dhruva/map/vector/vector_layer.dart';
import 'package:dhruva/plugins/field_layer.dart';
import 'package:dhruva/plugins/view_area.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/tides/tide_layer.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show Int64List;
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugin_ui_support.dart';
import 'helpers/menu_pages.dart';

const _plugin = 'org.example.area';

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  GeoBoxDto? area,
  List<UiHintDto> hints = const [],
  String? off,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  area: area,
  off: off,
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: hints,
  pickRows: const [],
);

/// [more] lines under Get make a panel that can be raised: a short one is no
/// taller than what it shows.
UiNodeDto _tree({GeoBoxDto? area, bool hint = true, int more = 0}) => _node(
  'root',
  UiKindDto.column,
  children: [
    _node(
      'area',
      UiKindDto.area,
      label: 'Area',
      area: area,
      hints: hint ? const [UiHintDto(name: 'area', value: 'view')] : const [],
    ),
    _node('get', UiKindDto.button, label: 'Get'),
    for (var i = 0; i < more; i++)
      _node('line$i', UiKindDto.text, label: 'Line $i'),
  ],
);

MapCamera _camera(Size size, LatLng centre, double zoom) => MapCamera(
  crs: const Epsg3857(),
  center: centre,
  zoom: zoom,
  rotation: 0,
  nonRotatedSize: size,
);

/// The panel over the chart, with a plugin's panel in it.
final _pluginPanel = find.ancestor(
  of: find.byType(PluginPanelView),
  matching: find.byKey(const Key('chartPanel')),
);

void main() {
  group('frameView', () {
    const chart = Size(400, 800);
    final before = _camera(chart, const LatLng(50, -4), 9);

    test('frameView keeps all that was on screen', () {
      final v = frameView(
        chart: chart,
        free: Offset.zero & const Size(400, 400),
        before: before,
        margin: 8,
      );
      expect(v.frame.top, greaterThanOrEqualTo(8));
      expect(v.frame.bottom, lessThanOrEqualTo(400 - 8 + 0.001));
      expect(v.frame.width / v.frame.height, closeTo(0.5, 0.001));
      final after = _camera(chart, v.centre, v.zoom);
      for (final corner in const [Offset.zero, Offset(400, 800)]) {
        final at = after.latLngToScreenOffset(
          before.screenOffsetToLatLng(corner),
        );
        expect(v.frame.inflate(0.5).contains(at), isTrue, reason: '$at');
      }
    });

    test('frameView sits in the free part left of a panel', () {
      const free = Rect.fromLTWH(0, 0, 200, 800);
      final v = frameView(chart: chart, free: free, before: before, margin: 8);
      expect(v.frame.center, free.center);
      expect(v.frame.width, closeTo(184, 0.001));
      expect(v.frame.width / v.frame.height, closeTo(0.5, 0.001));
    });

    test('beside the chart the frame is the whole chart', () {
      final v = frameView(
        chart: chart,
        free: Offset.zero & chart,
        before: before,
        margin: 0,
      );
      expect(v.frame, Offset.zero & chart);
      expect(v.zoom, closeTo(9, 1e-9));
      expect(v.centre.latitude, closeTo(50, 1e-6));
    });
  });

  test('boxUnder over 180° has west above east', () {
    const size = Size(400, 400);
    final box = boxUnder(
      _camera(size, const LatLng(-18, 180), 6),
      Offset.zero & size,
    );
    expect(box.west, greaterThan(box.east));
    expect(box.west, inInclusiveRange(170, 180));
    expect(box.east, inInclusiveRange(-180, -170));
    expect(box.south, lessThan(box.north));
  });

  test('boxUnder the whole world is every longitude', () {
    const size = Size(800, 400);
    final box = boxUnder(
      _camera(size, const LatLng(0, 20), 1),
      Offset.zero & size,
    );
    expect((box.west, box.east), (-180, 180));
  });

  group('on the chart', () {
    late FakeEngineApi api;

    setUp(() {
      api = FakeEngineApi();
    });

    Future<MapController> open(
      WidgetTester tester, {
      Size size = phone,
      UiSize ui = UiSize.comfortable,
      ColourModeDto mode = ColourModeDto.day,
      UiNodeDto? tree,
      LatLng? at,
      double zoom = 5,
    }) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await installInto(
        api,
        offerOf(
          manifest: manifestOf(id: _plugin, name: 'Areas'),
        ),
      );
      api.pluginPanelList = const [
        PluginPanelInfoDto(
          menu: true,
          plugin: _plugin,
          panel: 'main',
          title: 'Get',
        ),
      ];
      api.panels[(_plugin, 'main')] = tree ?? _tree();
      final map = MapController();
      await tester.pumpWidget(
        DhruvaApp(
          api: api,
          mapController: map,
          initialSize: ui,
          initialMode: mode,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 100));
      if (at != null) {
        map.move(at, zoom);
        await tester.pump(const Duration(milliseconds: 500));
      }
      // On a wide window the menu is in the sidebar already.
      final menu = find.byKey(const Key('menuButton'));
      if (menu.evaluate().isNotEmpty) {
        await tester.tap(menu);
        await tester.pumpAndSettle();
      }
      final row = find.byKey(const Key('menuExtra_$_plugin/main'));
      await tester.ensureVisible(row);
      await tester.pumpAndSettle();
      await tester.tap(row);
      await tester.pumpAndSettle();
      return map;
    }

    List<UiActionDto> sent() => [for (final a in api.uiActions) a.action];

    final sheet = _pluginPanel;
    final frame = find.byKey(const Key('viewAreaFrame'));

    Future<void> pan(WidgetTester tester) async {
      await tester.dragFrom(tester.getCenter(frame), const Offset(-80, 0));
      await tester.pump();
    }

    // 120 nm of latitude by 90 nm of longitude at the equator.
    const known = GeoBoxDto(south: -1, west: 0, north: 1, east: 1.5);

    eachVariant('the area item says its size, not its corners', (
      tester,
      v,
    ) async {
      await open(
        tester,
        ui: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
        mode: v.mode,
        tree: _tree(area: known),
      );
      final item = find.byKey(const Key('panelNode_area'));
      expect(
        find.descendant(
          of: item,
          matching: find.text('Move the chart to set the area: 90 × 120 nm'),
        ),
        findsOneWidget,
      );
      expect(
        find.descendant(of: item, matching: find.textContaining('°')),
        findsNothing,
      );
    });

    final bar = find.byKey(const Key('timeBar'));
    final fields = find.byType(FieldLayers);

    void showFields() {
      api.pluginNowMs = DateTime.utc(2026, 12, 29, 14).millisecondsSinceEpoch;
      api.fieldLayerList = [
        FieldLayerDto(
          id: 'f',
          plugin: _plugin,
          quantity: FieldQuantityDto.wind,
          source: 'Made up',
          runMs: api.pluginNowMs,
          validTimes: Int64List.fromList([
            api.pluginNowMs,
            api.pluginNowMs + 3600000,
          ]),
          on_: true,
          look: FieldLookDto.barbs,
          looks: const [FieldLookDto.barbs],
          wash: true,
          marks: false,
          inRangeAtChartTime: true,
          stopped: false,
          generation: 1,
        ),
      ];
    }

    group('the time bar steps aside (A5)', () {
      for (final v in variants.where((v) => v.mode == ColourModeDto.day)) {
        testWidgets('with the fields, and both come back [${v.name}]', (
          tester,
        ) async {
          showFields();
          if (v.linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          try {
            await open(
              tester,
              ui: v.density == UiDensity.compact
                  ? UiSize.compact
                  : UiSize.comfortable,
            );
            expect(sheet, findsOneWidget);
            expect(bar, findsNothing);
            expect(fields, findsNothing);
            // The box framed on opening was sent once: hiding the bar
            // does not draw the chart back a second time.
            expect(sent().where((a) => a.kind == UiActionKind.setArea), [
              anything,
            ]);
            await tester.tap(
              find.descendant(
                of: sheet,
                matching: find.byKey(const Key('pluginPanelClose')),
              ),
            );
            await tester.pumpAndSettle();
            expect(bar, findsOneWidget);
            expect(fields, findsOneWidget);
            // The tint is told where the vector charts show dangers.
            final marks = tester.widget<FieldLayers>(fields).dangerMarks;
            expect(marks, isNotNull);
            final charts = tester
                .widgetList<VectorChartLayer>(find.byType(VectorChartLayer))
                .where((l) => l.tileSource == null);
            expect(charts, isNotEmpty);
            for (final l in charts) {
              expect(l.dangerMarks, same(marks));
            }
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }

      // The bar is gone, so nothing on the chart may show another time.
      for (final (name, chosen, timed, drawn) in [
        ('at now', false, false, true),
        ('at another time with no bar', true, false, false),
        ('at another time with the bar', true, true, true),
      ]) {
        testWidgets('the tide markers $name', (tester) async {
          showFields();
          if (timed) {
            api.pluginLayerList = [
              const PluginLayerInfoDto(
                plugin: 'org.example.other',
                layer: 'boats',
                name: 'Boats',
                on_: true,
                opacity: 1,
                stopped: false,
                timed: true,
                timeState: 0,
              ),
            ];
          }
          if (chosen) api.chartTimeMs = api.pluginNowMs + 3600000;
          await open(tester);
          expect(sheet, findsOneWidget);
          expect(
            find.byType(TideStationsLayer),
            drawn ? findsOneWidget : findsNothing,
          );
          await tester.tap(
            find.descendant(
              of: sheet,
              matching: find.byKey(const Key('pluginPanelClose')),
            ),
          );
          await tester.pumpAndSettle();
          expect(find.byType(TideStationsLayer), findsOneWidget);
        });
      }

      testWidgets('the chart comes back where it was', (tester) async {
        showFields();
        final map = await open(tester, at: const LatLng(50, -4), zoom: 8);
        await tester.tap(
          find.descendant(
            of: sheet,
            matching: find.byKey(const Key('pluginPanelClose')),
          ),
        );
        await tester.pumpAndSettle();
        expect(map.camera.zoom, closeTo(8, 0.05));
        expect(map.camera.center.latitude, closeTo(50, 0.05));
        expect(map.camera.center.longitude, closeTo(-4, 0.05));
      });

      testWidgets('but stays while something else is not at now', (
        tester,
      ) async {
        showFields();
        api.pluginLayerList = [
          const PluginLayerInfoDto(
            plugin: 'org.example.other',
            layer: 'boats',
            name: 'Boats',
            on_: true,
            opacity: 1,
            stopped: false,
            timed: true,
            timeState: 0,
          ),
        ];
        api.chartTimeMs = api.pluginNowMs + 3600000;
        await open(tester);
        expect(sheet, findsOneWidget);
        expect(bar, findsOneWidget);
        expect(fields, findsNothing);
      });
    });

    for (final v in variants.where((v) => v.mode == ColourModeDto.day)) {
      testWidgets(
        'the frame is clear of the time bar on the panel [${v.name}]',
        (tester) async {
          showFields();
          api.pluginLayerList = [
            const PluginLayerInfoDto(
              plugin: 'org.example.other',
              layer: 'boats',
              name: 'Boats',
              on_: true,
              opacity: 1,
              stopped: false,
              timed: true,
              timeState: 0,
            ),
          ];
          api.chartTimeMs = api.pluginNowMs + 3600000;
          if (v.linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          try {
            final map = await open(
              tester,
              ui: v.density == UiDensity.compact
                  ? UiSize.compact
                  : UiSize.comfortable,
              at: const LatLng(50, -4),
              zoom: 8,
            );
            expect(bar, findsOneWidget);
            final shown = tester.getRect(frame);
            expect(
              shown.bottom,
              lessThanOrEqualTo(tester.getRect(bar).top + 0.5),
            );
            expect(
              tester.getRect(bar).bottom,
              moreOrLessEquals(tester.getRect(sheet).top),
            );
            // All that was on screen is still in the frame.
            final at =
                tester.getTopLeft(find.byType(FlutterMap)) +
                map.camera.latLngToScreenOffset(const LatLng(50, -4));
            expect(shown.contains(at), isTrue);
            await tester.tap(
              find.descendant(
                of: sheet,
                matching: find.byKey(const Key('pluginPanelClose')),
              ),
            );
            await tester.pumpAndSettle();
            expect(map.camera.zoom, closeTo(8, 0.05));
            expect(map.camera.center.latitude, closeTo(50, 0.05));
            expect(map.camera.center.longitude, closeTo(-4, 0.05));
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        },
      );
    }

    group('the area item goes from the open panel (#350)', () {
      final short = _pluginPanel;
      final side = find.byKey(const Key('pluginSidePanel'));
      final other = find.byKey(const Key('chartButton_org.example.other_b'));
      const wide = Size(1400, 800);

      // What a forecast list is to the app: a panel with no area item.
      final list = _node(
        'root',
        UiKindDto.column,
        children: [_node('list', UiKindDto.button, label: 'Forecast')],
      );

      Future<void> changed(
        WidgetTester tester, {
        String plugin = _plugin,
        String panel = 'main',
        PluginEventKind kind = PluginEventKind.panelChanged,
      }) async {
        api.emitPluginEvent(
          PluginEventDto(
            kind: kind,
            plugin: plugin,
            panel: panel,
            extensions: const [],
            names: const [],
          ),
        );
        await tester.pumpAndSettle();
      }

      Future<void> forecastArrives(WidgetTester tester) async {
        showFields();
        await changed(tester, kind: PluginEventKind.fieldsChanged);
        expect(fields, findsNothing, reason: 'the area still hides them');
        api.panels[(_plugin, 'main')] = list;
        await changed(tester);
      }

      for (final v in variants.where((v) => v.mode == ColourModeDto.day)) {
        for (final (where, size) in [('phone', phone), ('wide', wide)]) {
          testWidgets('the fields show, the panel stays: $where [${v.name}]', (
            tester,
          ) async {
            if (v.linux) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            }
            try {
              final map = await open(
                tester,
                size: size,
                ui: v.density == UiDensity.compact
                    ? UiSize.compact
                    : UiSize.comfortable,
              );
              expect(bar, findsNothing);
              final centre = map.camera.center;
              final zoom = map.camera.zoom;
              api.openPanelCalls.clear();

              await forecastArrives(tester);

              expect(fields, findsOneWidget);
              expect(bar, findsOneWidget);
              expect(frame, findsNothing);
              final panel = size == wide ? side : short;
              expect(panel, findsOneWidget);
              expect(
                find.descendant(
                  of: panel,
                  matching: find.byKey(const Key('panelNode_list')),
                ),
                findsOneWidget,
              );
              expect(map.camera.center, centre);
              expect(map.camera.zoom, zoom);
              expect(api.openPanelCalls, isNot(contains(null)));
              await tester.tap(
                find.descendant(
                  of: panel,
                  matching: find.byKey(const Key('pluginPanelClose')),
                ),
              );
              await tester.pumpAndSettle();
              expect(panel, findsNothing);
              expect(fields, findsOneWidget);
              expect(api.openPanelCalls.last, isNull);
              expect(tester.takeException(), isNull);
            } finally {
              debugDefaultTargetPlatformOverride = null;
            }
          });
        }
      }

      // No fields here: with them a phone has no room for the button.
      for (final (where, size) in [('phone', phone), ('wide', wide)]) {
        testWidgets('the chart buttons come back: $where', (tester) async {
          api.chartButtonList = [
            const ChartButtonDto(
              plugin: 'org.example.other',
              id: 'b',
              label: [
                UiCellDto(kind: UiCellKind.text, text: 'Other', fieldIds: []),
              ],
              level: PluginLevelDto.info,
              outsideOnly: false,
            ),
          ];
          await open(tester, size: size);
          expect(other, findsNothing);
          api.panels[(_plugin, 'main')] = list;
          await changed(tester);
          // Beside the chart they are back at once; under the short sheet
          // they make way until it is closed.
          expect(other, size == wide ? findsOneWidget : findsNothing);
          await tester.tap(find.byKey(const Key('pluginPanelClose')));
          await tester.pumpAndSettle();
          expect(short, findsNothing);
          expect(side, findsNothing);
          expect(other, findsOneWidget);
        });
      }

      testWidgets('Back closes the sheet that stayed', (tester) async {
        await open(tester);
        await forecastArrives(tester);
        expect(short, findsOneWidget);
        await tester.binding.handlePopRoute();
        await tester.pumpAndSettle();
        expect(short, findsNothing);
      });

      testWidgets('after a host restart too', (tester) async {
        showFields();
        await open(tester);
        api.panels[(_plugin, 'main')] = list;
        await changed(tester, kind: PluginEventKind.hostRestarted);
        expect(frame, findsNothing);
        expect(short, findsOneWidget);
        expect(fields, findsOneWidget);
      });

      for (final (name, tree) in [
        (
          'greyed out',
          _node(
            'root',
            UiKindDto.column,
            children: [
              _node(
                'area',
                UiKindDto.area,
                off: 'Downloading',
                hints: const [UiHintDto(name: 'area', value: 'view')],
              ),
            ],
          ),
        ),
        (
          'under a greyed out parent',
          _node(
            'root',
            UiKindDto.column,
            off: 'Downloading',
            children: [
              _node(
                'area',
                UiKindDto.area,
                hints: const [UiHintDto(name: 'area', value: 'view')],
              ),
            ],
          ),
        ),
        ('no tree', null),
      ]) {
        testWidgets('the area stays: $name', (tester) async {
          showFields();
          await open(tester);
          if (tree == null) {
            api.panels.remove((_plugin, 'main'));
          } else {
            api.panels[(_plugin, 'main')] = tree;
          }
          await changed(tester);
          expect(sheet, findsOneWidget);
          expect(frame, findsOneWidget);
          expect(fields, findsNothing);
        });
      }

      testWidgets('another panel or plugin changes nothing', (tester) async {
        showFields();
        await open(tester);
        api.panels[(_plugin, 'main')] = list;
        await changed(tester, panel: 'other');
        await changed(tester, plugin: 'org.example.other');
        expect(sheet, findsOneWidget);
        expect(frame, findsOneWidget);
        expect(fields, findsNothing);
      });
    });

    eachVariant('the chart stays live above the panel, with MOB', (
      tester,
      v,
    ) async {
      await open(
        tester,
        ui: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
        mode: v.mode,
      );
      expect(sheet, findsOneWidget);
      expect(frame, findsOneWidget);
      expect(
        tester.getRect(frame).bottom,
        lessThanOrEqualTo(tester.getRect(sheet).top),
      );
      final mob = find.descendant(
        of: sheet,
        matching: find.byKey(const Key('mobButton')),
      );
      expect(mob.hitTestable(), findsOneWidget);
      expect(tester.getSize(mob).shortestSide, greaterThanOrEqualTo(v.floor));
      expect(find.byKey(const Key('mobButton')), findsOneWidget);
      // No corners to drag, no typing.
      expect(find.byKey(const Key('areaDraw_area')), findsNothing);
      expect(find.byKey(const Key('areaType_area')), findsNothing);
      expect(tester.takeException(), isNull);
    });

    testWidgets('an area not yet set is sent when the panel opens', (
      tester,
    ) async {
      await open(tester);
      expect(sent().single.kind, UiActionKind.setArea);
    });

    testWidgets('moving the chart sends the box once it rests', (tester) async {
      final map = await open(tester);
      api.uiActions.clear();
      final before = map.camera.center;
      await pan(tester);
      expect(map.camera.center, isNot(before), reason: 'the chart is live');
      await tester.pump(const Duration(milliseconds: 200));
      expect(sent(), isEmpty);
      await tester.pump(const Duration(milliseconds: 200));
      final box = sent().single.area!;
      expect(box.west, lessThan(box.east));
    });

    testWidgets('Get right after a move sends the new box, then the press', (
      tester,
    ) async {
      await open(tester);
      api.uiActions.clear();
      await pan(tester);
      await tester.tap(find.byKey(const Key('panelNode_get')));
      await tester.pumpAndSettle();
      expect(
        [for (final a in sent()) a.kind],
        [UiActionKind.setArea, UiActionKind.press],
      );
    });

    testWidgets('a press without a move sends no box again', (tester) async {
      await open(tester);
      api.uiActions.clear();
      await tester.tap(find.byKey(const Key('panelNode_get')));
      await tester.pumpAndSettle();
      expect(sent().single.kind, UiActionKind.press);
    });

    testWidgets('a box already set is shown in the frame and not sent', (
      tester,
    ) async {
      const set = GeoBoxDto(south: 10, west: 70, north: 11, east: 71);
      final map = await open(tester, tree: _tree(area: set));
      expect(sent(), isEmpty);
      final under = tester.getRect(frame);
      for (final p in const [LatLng(10, 70), LatLng(11, 71)]) {
        final at = map.camera.latLngToScreenOffset(p);
        expect(under.inflate(1).contains(at), isTrue, reason: '$p at $at');
      }
    });

    testWidgets('a box that goes away is sent again', (tester) async {
      const set = GeoBoxDto(south: 10, west: 70, north: 11, east: 71);
      await open(tester, tree: _tree(area: set));
      expect(sent(), isEmpty);
      // The plugin drops it: another choice, or a download started.
      api.panels[(_plugin, 'main')] = _tree();
      api.emitPluginEvent(
        const PluginEventDto(
          kind: PluginEventKind.panelChanged,
          plugin: _plugin,
          panel: 'main',
          extensions: [],
          names: [],
        ),
      );
      await tester.pumpAndSettle();
      expect(sent().single.kind, UiActionKind.setArea);
    });

    testWidgets('closing puts the chart back where the frame is', (
      tester,
    ) async {
      final map = await open(tester);
      final z = map.camera.zoom;
      final rect = tester.getRect(frame);
      final shown = map.camera.screenOffsetToLatLng(rect.center);
      final chart = tester.getSize(find.byType(FlutterMap));
      await tester.tap(find.byKey(const Key('pluginPanelClose')));
      await tester.pumpAndSettle();
      expect(sheet, findsNothing);
      expect(map.camera.center.latitude, closeTo(shown.latitude, 0.01));
      expect(map.camera.center.longitude, closeTo(shown.longitude, 0.01));
      expect(
        map.camera.zoom,
        closeTo(z + math.log(chart.width / rect.width) / math.ln2, 0.01),
      );
    });

    final handle = find.byKey(const Key('chartPanelHandle'));
    UiSize sizeOf(Variant v) =>
        v.density == UiDensity.compact ? UiSize.compact : UiSize.comfortable;

    /// [eachVariant], with the platform put back before the test ends.
    Future<void> onPlatform(Variant v, Future<void> Function() body) async {
      if (v.linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      try {
        await body();
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    }

    for (final v in variants) {
      testWidgets('a short panel shows all of Get [${v.name}]', (tester) async {
        await onPlatform(v, () async {
          await open(tester, ui: sizeOf(v), mode: v.mode);
          final panel = tester.getRect(sheet);
          final get = find.byKey(const Key('panelNode_get'));
          expect(get.hitTestable(), findsOneWidget);
          expect(tester.getRect(get).bottom, lessThanOrEqualTo(panel.bottom));
          // All in view already: there is nothing to raise it for.
          await tester.tap(handle);
          await tester.pumpAndSettle();
          expect(tester.getRect(sheet).top, greaterThanOrEqualTo(panel.top));
        });
      });

      testWidgets('frame_beside [${v.name}]', (tester) async {
        await onPlatform(v, () async {
          await open(
            tester,
            size: const Size(731, 411),
            ui: sizeOf(v),
            mode: v.mode,
          );
          final panel = tester.getRect(sheet);
          final rect = tester.getRect(frame);
          expect(panel.right, 731);
          expect(panel.top, 0);
          expect(panel.left, greaterThan(0));
          expect(rect.right, lessThanOrEqualTo(panel.left));
          expect(rect.left, greaterThanOrEqualTo(0));
          expect(rect.top, greaterThanOrEqualTo(0));
          expect(rect.bottom, lessThanOrEqualTo(411));
          final mob = find.byKey(const Key('mobButton'));
          expect(mob, findsOneWidget);
          expect(mob.hitTestable(), findsOneWidget);
          expect(tester.takeException(), isNull);
        });
      });

      testWidgets('frame_follows [${v.name}]', (tester) async {
        await onPlatform(v, () async {
          final map = await open(
            tester,
            ui: sizeOf(v),
            mode: v.mode,
            tree: _tree(more: 30),
          );
          await tester.pump(viewAreaRest * 2);
          final half = tester.getRect(sheet);
          final was = tester.getRect(frame);
          final centre = map.camera.center;
          final zoom = map.camera.zoom;

          Future<void> drag(double dy) async {
            api.uiActions.clear();
            final g = await tester.startGesture(tester.getCenter(handle));
            for (var i = 0; i < 8; i++) {
              await g.moveBy(Offset(0, dy / 8));
              await tester.pump(viewAreaRest);
            }
            expect(tester.getRect(frame), isNotNull);
            expect(sent(), isEmpty, reason: 'none during the drag');
            await g.up();
            await tester.pumpAndSettle();
            await tester.pump(viewAreaRest * 2);
          }

          await drag(-400);
          final full = tester.getRect(sheet);
          final small = tester.getRect(frame);
          expect(full.top, lessThan(half.top));
          expect(small.bottom, lessThanOrEqualTo(full.top));
          expect(small.height, lessThan(was.height));
          // Still a frame to see and use, not a sliver under the strips.
          expect(small.height, greaterThanOrEqualTo(2 * v.floor));
          expect(sent().single.kind, UiActionKind.setArea);
          expect(map.camera.center, centre);
          expect(map.camera.zoom, zoom);

          await drag(400);
          expect(tester.getRect(frame), was);
          expect(sent().single.kind, UiActionKind.setArea);
          expect(tester.takeException(), isNull);
        });
      });

      testWidgets('not_low [${v.name}]', (tester) async {
        await onPlatform(v, () async {
          await open(
            tester,
            ui: sizeOf(v),
            mode: v.mode,
            tree: _tree(more: 30),
          );
          final half = tester.getRect(sheet);
          await tester.fling(handle, const Offset(0, 500), 2000);
          await tester.pumpAndSettle();
          expect(tester.getRect(sheet), half);
          // Half, full, half: never low.
          await tester.tap(handle);
          await tester.pumpAndSettle();
          expect(tester.getRect(sheet).top, lessThan(half.top));
          await tester.tap(handle);
          await tester.pumpAndSettle();
          expect(tester.getRect(sheet), half);
          expect(frame, findsOneWidget);
        });
      });

      testWidgets('closing_restores_the_camera [${v.name}]', (tester) async {
        await onPlatform(v, () async {
          final map = await open(
            tester,
            ui: sizeOf(v),
            mode: v.mode,
            at: const LatLng(50, -4),
            zoom: 8,
          );
          // Also after a look at the full panel and back.
          await tester.tap(handle);
          await tester.pumpAndSettle();
          await tester.tap(handle);
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('pluginPanelClose')));
          await tester.pumpAndSettle();
          expect(sheet, findsNothing);
          expect(frame, findsNothing);
          expect(map.camera.zoom, closeTo(8, 0.05));
          expect(map.camera.center.latitude, closeTo(50, 0.05));
          expect(map.camera.center.longitude, closeTo(-4, 0.05));
        });
      });

      for (final what in ['alarm', 'mob']) {
        testWidgets('${what}_mid_drag_closes_the_area [${v.name}]', (
          tester,
        ) async {
          await onPlatform(v, () async {
            api.fix = const PositionFixDto(
              pos: LatLonDto(lat: 18.92, lon: 72.83),
              sogKn: 1,
              cogDeg: 1,
              accuracyM: 5,
              timeMs: 1766000000000,
              source: FixSourceDto.device,
            );
            await open(tester, ui: sizeOf(v), mode: v.mode);
            final g = await tester.startGesture(tester.getCenter(handle));
            await g.moveBy(const Offset(0, -40));
            await g.moveBy(const Offset(0, -40));
            await tester.pump();
            if (what == 'alarm') {
              api.emitAnchor(
                const AnchorStateDto(
                  kind: AnchorStateKind.dragging,
                  isAlarm: true,
                  distanceM: 60,
                  bearingDeg: 0,
                ),
              );
            } else {
              final hold = await tester.startGesture(
                tester.getCenter(find.byKey(const Key('mobButton'))),
              );
              await tester.pump(mobHoldDuration);
              await hold.up();
            }
            await tester.pump(const Duration(milliseconds: 100));
            await g.moveBy(const Offset(0, -40));
            await g.up();
            await tester.pump(const Duration(milliseconds: 500));
            expect(find.byKey(const Key('chartPanel')), findsNothing);
            expect(frame, findsNothing);
            expect(tester.takeException(), isNull);
            if (what == 'alarm') {
              api.emitAnchor(
                const AnchorStateDto(
                  kind: AnchorStateKind.disarmed,
                  isAlarm: false,
                  distanceM: 0,
                  bearingDeg: 0,
                ),
              );
              await tester.pump(const Duration(seconds: 1));
              expect(find.byKey(const Key('chartPanel')), findsNothing);
              expect(frame, findsNothing);
            }
          });
        });
      }

      testWidgets('the_same_page_becomes_ordinary [${v.name}]', (tester) async {
        await onPlatform(v, () async {
          await open(tester, ui: sizeOf(v), mode: v.mode);
          final state = tester.state(find.byType(PluginPanelView));
          final half = tester.getRect(sheet);

          Future<void> page(UiNodeDto tree) async {
            api.panels[(_plugin, 'main')] = tree;
            api.emitPluginEvent(
              const PluginEventDto(
                kind: PluginEventKind.panelChanged,
                plugin: _plugin,
                panel: 'main',
                extensions: [],
                names: [],
              ),
            );
            await tester.pumpAndSettle();
          }

          await page(_node('root', UiKindDto.column));
          expect(frame, findsNothing);
          expect(tester.state(find.byType(PluginPanelView)), same(state));
          await tester.fling(handle, const Offset(0, 500), 2000);
          await tester.pumpAndSettle();
          expect(tester.getRect(sheet).height, lessThan(half.height));

          // And back: it takes the area again, and leaves low.
          api.uiActions.clear();
          await page(_tree());
          expect(frame, findsOneWidget);
          expect(tester.state(find.byType(PluginPanelView)), same(state));
          expect(tester.getRect(sheet), half);
          expect(
            tester.getRect(frame).bottom,
            lessThanOrEqualTo(tester.getRect(sheet).top),
          );
          await tester.pump(viewAreaRest * 2);
          expect(sent().single.kind, UiActionKind.setArea);
          await tester.fling(handle, const Offset(0, 500), 2000);
          await tester.pumpAndSettle();
          expect(tester.getRect(sheet), half);
        });
      });
    }

    testWidgets('Back closes it', (tester) async {
      await open(tester);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(sheet, findsNothing);
    });

    testWidgets('MOB closes it', (tester) async {
      await open(tester);
      api.fix = const PositionFixDto(
        pos: LatLonDto(lat: 18.92, lon: 72.83),
        sogKn: 1,
        cogDeg: 1,
        accuracyM: 5,
        timeMs: 1766000000000,
        source: FixSourceDto.device,
      );
      final g = await tester.startGesture(
        tester.getCenter(find.byKey(const Key('mobButton'))),
      );
      await tester.pump(mobHoldDuration);
      await g.up();
      await tester.pumpAndSettle();
      expect(sheet, findsNothing);
    });

    testWidgets('an anchor alarm closes it', (tester) async {
      await open(tester);
      api.emitAnchor(
        const AnchorStateDto(
          kind: AnchorStateKind.dragging,
          isAlarm: true,
          distanceM: 60,
          bearingDeg: 0,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 500));
      expect(sheet, findsNothing);
      expect(frame, findsNothing);
    });

    // While a route is edited there is no menu to open a panel from: what
    // is left is that starting one ends the picking.
    testWidgets('starting a route edit closes it', (tester) async {
      await open(tester, size: const Size(1400, 800));
      api.uiActions.clear();
      await newRouteFromMenu(tester);
      expect(find.byKey(const Key('pluginSidePanel')), findsNothing);
      expect(find.byKey(const Key('doneButton')), findsOneWidget);
      expect(sent(), isEmpty);
    });

    testWidgets('Dusk has the frame and the panel', (tester) async {
      await open(tester, mode: ColourModeDto.dusk);
      expect(sheet, findsOneWidget);
      expect(frame, findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('a chart tap does nothing while it is open', (tester) async {
      await open(tester);
      final asked = api.calls.where((c) => c == 'objectsAt').length;
      await tester.tapAt(tester.getCenter(frame));
      await tester.pump(const Duration(milliseconds: 500));
      expect(api.calls.where((c) => c == 'objectsAt').length, asked);
    });

    testWidgets('without the hint the area field is as today', (tester) async {
      await open(tester, tree: _tree(hint: false));
      expect(frame, findsNothing);
      expect(_pluginPanel, findsOneWidget);
      expect(find.byKey(const Key('areaDraw_area')), findsOneWidget);
      expect(sent(), isEmpty);
    });

    eachVariant('turned on its side the sheet keeps MOB on screen', (
      tester,
      v,
    ) async {
      final map = await open(
        tester,
        size: const Size(500, 900),
        ui: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
        mode: v.mode,
      );
      final before = sent().length;
      tester.view.physicalSize = const Size(600, 420);
      await tester.pumpAndSettle();
      await tester.pump(viewAreaRest * 2);
      final mob = find.descendant(
        of: sheet,
        matching: find.byKey(const Key('mobButton')),
      );
      expect(mob.hitTestable(), findsOneWidget);
      expect(tester.getRect(mob).top, greaterThanOrEqualTo(0));
      expect(tester.getRect(sheet).bottom, lessThanOrEqualTo(420));
      // On its side the panel is at the right, the frame left of it.
      expect(
        tester.getRect(frame).right,
        lessThanOrEqualTo(tester.getRect(sheet).left + 0.5),
      );
      // What is framed now is what the plugin has.
      expect(sent().length, greaterThan(before));
      final box = sent().last.area!;
      final chart = tester.getRect(find.byType(FlutterMap));
      final now = boxUnder(
        map.camera,
        tester.getRect(frame).shift(-chart.topLeft),
      );
      expect(box.north, closeTo(now.north, 0.01));
      expect(box.west, closeTo(now.west, 0.01));
    });

    testWidgets('the keyboard does not change the frame', (tester) async {
      await open(tester, size: const Size(500, 900));
      final was = tester.getRect(frame);
      final before = sent().length;
      tester.view.viewInsets = const FakeViewPadding(bottom: 300);
      addTearDown(tester.view.resetViewInsets);
      await tester.pumpAndSettle();
      await tester.pump(viewAreaRest * 2);
      expect(tester.getRect(frame), was);
      expect(sent().length, before);
      expect(tester.getRect(sheet).top, greaterThanOrEqualTo(0));
    });

    testWidgets('turning to a wide window moves the area beside the chart', (
      tester,
    ) async {
      await open(tester);
      tester.view.physicalSize = const Size(1400, 800);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('chartPanel')), findsNothing);
      expect(find.byKey(const Key('pluginSidePanel')), findsOneWidget);
      expect(tester.getRect(frame), tester.getRect(find.byType(FlutterMap)));
    });

    testWidgets('opened again beside the chart, it still follows the chart', (
      tester,
    ) async {
      await open(tester, size: const Size(1400, 800));
      // The sidebar folded for the panel.
      await tester.tap(find.byKey(const Key('sidebarOpen')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('menuExtra_$_plugin/main')));
      await tester.pumpAndSettle();
      final before = sent().length;
      await tester.dragFrom(
        tester.getCenter(find.byType(FlutterMap)),
        const Offset(-200, 0),
      );
      await tester.pumpAndSettle();
      await tester.pump(viewAreaRest * 2);
      expect(sent().length, greaterThan(before));
    });

    testWidgets('a plugin gone from beside the chart leaves the chart free', (
      tester,
    ) async {
      api.chartButtonList = [
        const ChartButtonDto(
          plugin: 'org.example.other',
          id: 'b',
          label: [
            UiCellDto(kind: UiCellKind.text, text: 'Other', fieldIds: []),
          ],
          level: PluginLevelDto.info,
          outsideOnly: false,
        ),
      ];
      await open(tester, size: const Size(1400, 800));
      final other = find.byKey(const Key('chartButton_org.example.other_b'));
      expect(other, findsNothing);
      api.pluginPanelList = const [];
      api.emitPluginEvent(
        const PluginEventDto(
          kind: PluginEventKind.stateChanged,
          plugin: _plugin,
          extensions: [],
          names: [],
        ),
      );
      await tester.pumpAndSettle();
      expect(other, findsOneWidget);
    });

    testWidgets('beside the chart the frame is the whole chart', (
      tester,
    ) async {
      final map = await open(tester, size: const Size(1400, 800));
      expect(find.byKey(const Key('pluginSidePanel')), findsOneWidget);
      expect(sheet, findsNothing);
      // What will be downloaded is framed on the chart.
      expect(tester.getRect(frame), tester.getRect(find.byType(FlutterMap)));
      final box = sent().single.area!;
      final whole = boxUnder(
        map.camera,
        Offset.zero & map.camera.nonRotatedSize,
      );
      expect(box.north, closeTo(whole.north, 0.01));
      expect(box.west, closeTo(whole.west, 0.01));
    });

    for (final mode in ColourModeDto.values) {
      testWidgets('beside the chart the frame goes with its page ($mode)', (
        tester,
      ) async {
        await open(tester, size: const Size(1400, 800), mode: mode);
        expect(frame, findsOneWidget);
        Future<void> changed() async {
          api.emitPluginEvent(
            const PluginEventDto(
              kind: PluginEventKind.panelChanged,
              plugin: _plugin,
              panel: 'main',
              extensions: [],
              names: [],
            ),
          );
          await tester.pumpAndSettle();
        }

        // Another page of the same panel: no area, no frame.
        api.panels[(_plugin, 'main')] = _node('root', UiKindDto.column);
        await changed();
        expect(frame, findsNothing);
        // Back to the page with the area.
        api.panels[(_plugin, 'main')] = _tree();
        await changed();
        expect(frame, findsOneWidget);
        await tester.tap(find.byKey(const Key('pluginPanelClose')));
        await tester.pumpAndSettle();
        expect(frame, findsNothing);
      });
    }

    /// Whether [lon] is between the box's west and east, going east.
    bool holds(GeoBoxDto b, double lon) =>
        (lon - b.west) % 360 <= (b.east - b.west) % 360;

    // The date line (#225): the camera's own bounds stop at 180°.
    for (final lon in [179.9, -179.9]) {
      testWidgets('the frame opens over a boat at $lon', (tester) async {
        await open(tester, at: LatLng(-18, lon));
        final box = sent().single.area!;
        expect(box.west, greaterThan(box.east));
        expect(holds(box, lon), isTrue);
        expect((box.east - box.west) % 360, lessThan(90));
      });

      testWidgets('Draw on chart starts round a boat at $lon', (tester) async {
        await open(tester, tree: _tree(hint: false), at: LatLng(-18, lon));
        await tester.tap(find.byKey(const Key('areaDraw_area')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('areaDoneButton')));
        await tester.pumpAndSettle();
        final box = sent().single.area!;
        expect(box.west, greaterThan(box.east));
        expect(holds(box, lon), isTrue);
        expect((box.east - box.west) % 360, lessThan(90));
      });
    }

    testWidgets('a box over 180° from the plugin is shown whole', (
      tester,
    ) async {
      const box = GeoBoxDto(south: -23, west: 174, north: -13, east: -174);
      final map = await open(tester, tree: _tree(area: box));
      final framed = boxUnder(map.camera, tester.getRect(frame));
      for (final lon in [box.west, 180.0, box.east]) {
        expect(holds(framed, lon), isTrue, reason: '$lon in $framed');
      }
      expect((framed.east - framed.west) % 360, lessThan(40));
      expect(framed.north, greaterThanOrEqualTo(box.north - 1e-6));
      expect(framed.south, lessThanOrEqualTo(box.south + 1e-6));
      expect(sent(), isEmpty);
    });

    testWidgets('an area just past 180° is in view', (tester) async {
      const box = GeoBoxDto(south: -19, west: -179.5, north: -17, east: -178);
      await open(
        tester,
        tree: _tree(hint: false, area: box),
        at: const LatLng(-18, 179),
        zoom: 6,
      );
      await tester.tap(find.byKey(const Key('areaDraw_area')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('areaDoneButton')));
      await tester.pumpAndSettle();
      final done = sent().single.area!;
      expect(done.west, closeTo(box.west, 1e-6));
      expect(done.east, closeTo(box.east, 1e-6));
    });

    for (final lon in [179.9, -179.9]) {
      testWidgets('a corner dragged at $lon keeps the box narrow', (
        tester,
      ) async {
        await open(
          tester,
          size: const Size(450, 1000),
          tree: _tree(hint: false),
          at: LatLng(-18, lon),
        );
        await tester.tap(find.byKey(const Key('areaDraw_area')));
        await tester.pumpAndSettle();
        for (var i = 0; i < 2; i++) {
          final g = await tester.startGesture(
            tester.getCenter(find.byKey(Key('areaCorner$i'))),
          );
          for (var k = 0; k < 20; k++) {
            await g.moveBy(Offset(i == 0 ? 8 : -8, 0));
            await tester.pump(const Duration(milliseconds: 16));
          }
          await g.up();
          await tester.pumpAndSettle();
        }
        await tester.tap(find.byKey(const Key('areaDoneButton')));
        await tester.pumpAndSettle();
        final box = sent().single.area!;
        expect((box.east - box.west) % 360, lessThan(90));
      });
    }
  });
}

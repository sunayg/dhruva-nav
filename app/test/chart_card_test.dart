// SPDX-License-Identifier: GPL-3.0-or-later

// First start: the card "No charts yet" / "No chart here" at the top of the
// chart. The engine says which (or none); the card can be closed until the
// next start, gives way to the things a person is doing and to alarms, and
// never covers MOB, a strip, a plugin's controls or the map buttons.

import 'package:dhruva/app.dart';
import 'package:dhruva/downloads/downloads_controller.dart';
import 'package:dhruva/downloads/get_charts_screen.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_card.dart';
import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/settings/chart_view.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/instrument_strip.dart';
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_network_state.dart';

import 'fakes/download_fixtures.dart';
import 'fakes/test_view.dart';
import 'plugin_ui_support.dart';
import 'plugins/weather_support.dart' show stepsFrom;

const _plugin = 'org.example.areas';

final _card = find.byKey(const Key('noChartCard'));
final _get = find.byKey(const Key('chartCardGet'));
final _close = find.byKey(const Key('chartCardClose'));

const _mobUp = MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'm1',
      number: 1,
      pressedAtMs: 1766000000000,
      pos: null,
      placedByHand: false,
      movedByHand: false,
      simulated: false,
      lastKnown: LatLonDto(lat: 18.9, lon: 72.8),
      lastKnownAgeS: 60,
    ),
  ],
  targetId: 'm1',
  causes: [],
  sounding: false,
  elapsedS: 700,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

const _dragging = AnchorStateDto(
  kind: AnchorStateKind.dragging,
  isAlarm: true,
  distanceM: 63,
  bearingDeg: 48,
);

UiNodeDto _node(String id, UiKindDto kind, {List<UiNodeDto>? children}) =>
    UiNodeDto(
      id: id,
      kind: kind,
      children: children ?? const [],
      label: kind == UiKindDto.area ? 'Area' : null,
      text: kind == UiKindDto.text ? 'The panel' : null,
      facts: const [],
      columns: const [],
      rows: const [],
      options: const [],
      cells: const [],
      // The chart's view is the area.
      hints: kind == UiKindDto.area
          ? const [UiHintDto(name: 'area', value: 'view')]
          : const [],
      pickRows: const [],
    );

bool _white(Color c) => c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5;

void main() {
  late FakeEngineApi api;
  late DownloadsController downloads;
  late FakeNetworkState network;

  setUp(() {
    api = FakeEngineApi()..sources = fixtureSources();
    downloads = DownloadsController(api: api);
    network = FakeNetworkState();
  });
  tearDown(() async {
    debugDefaultTargetPlatformOverride = null;
    downloads.dispose();
    await network.close();
    await api.close();
  });

  Future<void> settle(WidgetTester tester) async {
    await tester.pump();
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<MapController> pump(
    WidgetTester tester, {
    Size size = const Size(412, 820),
    UiSize ui = UiSize.comfortable,
    ColourModeDto mode = ColourModeDto.day,
    double textScale = 1,
    ValueNotifier<GpsOff?>? gps,
    ChartView view = testView,
    Key? app,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    final map = MapController();
    await tester.pumpWidget(
      DhruvaApp(
        key: app,
        api: api,
        mapController: map,
        initialChartView: view,
        initialSize: ui,
        initialMode: mode,
        gpsOff: gps,
        downloads: downloads,
        networkState: network,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
      ),
    );
    await settle(tester);
    return map;
  }

  testWidgets('no_charts_yet_says_so_with_get_charts_and_close', (
    tester,
  ) async {
    api.card = ChartCardKind.noCharts;
    await pump(tester);
    expect(_card, findsOneWidget);
    expect(find.text('No charts yet'), findsOneWidget);
    expect(find.text('You see only a rough world map.'), findsOneWidget);
    expect(find.widgetWithText(FilledButton, 'Get charts'), findsOneWidget);
    expect(_close, findsOneWidget);
    // At the top of the chart.
    final chart = tester.getRect(find.byType(FlutterMap));
    expect(tester.getRect(_card).top - chart.top, lessThan(40));
  });

  testWidgets('no_chart_here_has_its_own_words', (tester) async {
    api.card = ChartCardKind.noChartHere;
    await pump(tester);
    expect(find.text('No chart here'), findsOneWidget);
    expect(find.text('You see only a rough coastline.'), findsOneWidget);
    expect(_get, findsOneWidget);
  });

  testWidgets('get_charts_opens_the_download_page', (tester) async {
    api.card = ChartCardKind.noCharts;
    await pump(tester);
    await tester.tap(_get);
    await tester.pumpAndSettle();
    expect(find.byType(GetChartsScreen), findsOneWidget);
  });

  testWidgets('asks_the_engine_about_the_middle_of_the_view', (tester) async {
    final map = await pump(tester, view: const ChartView(50.8, -1.1, 12));
    expect(api.cardRequests.last, (50.8, -1.1, 12));
    map.move(const LatLng(10, 20), 10.6);
    await settle(tester);
    final (lat, lon, z) = api.cardRequests.last;
    expect(lat, closeTo(10, 1e-6));
    expect(lon, closeTo(20, 1e-6));
    expect(z, 11);
  });

  testWidgets('a_pan_to_an_empty_place_brings_it_and_back_takes_it', (
    tester,
  ) async {
    final map = await pump(tester);
    expect(_card, findsNothing);
    api.card = ChartCardKind.noChartHere;
    map.move(const LatLng(10, 20), 12);
    await settle(tester);
    expect(_card, findsOneWidget);
    api.card = null;
    map.move(const LatLng(18.92, 72.83), 12);
    await settle(tester);
    expect(_card, findsNothing);
  });

  testWidgets('nothing_while_charts_are_read_then_the_card', (tester) async {
    // The engine answers nothing until the first scan is in.
    await pump(tester);
    expect(_card, findsNothing);
    api.card = ChartCardKind.noCharts;
    api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
    await settle(tester);
    expect(_card, findsOneWidget);
  });

  testWidgets('it_goes_when_a_chart_loads', (tester) async {
    api.card = ChartCardKind.noCharts;
    await pump(tester);
    expect(_card, findsOneWidget);
    api.card = null;
    api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
    await settle(tester);
    expect(_card, findsNothing);
  });

  testWidgets('closed_it_stays_away_until_the_next_start', (tester) async {
    api.card = ChartCardKind.noCharts;
    final map = await pump(tester, app: const Key('first'));
    await tester.tap(_close);
    await settle(tester);
    expect(_card, findsNothing);
    api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
    map.move(const LatLng(10, 20), 12);
    await settle(tester);
    expect(_card, findsNothing);
    // The next start.
    await tester.pumpWidget(const SizedBox.shrink());
    await pump(tester, app: const Key('second'));
    expect(_card, findsOneWidget);
  });

  testWidgets('closing_no_charts_yet_leaves_no_chart_here', (tester) async {
    api.card = ChartCardKind.noCharts;
    await pump(tester);
    await tester.tap(_close);
    await settle(tester);
    api.card = ChartCardKind.noChartHere;
    api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
    await settle(tester);
    expect(find.text('No chart here'), findsOneWidget);
    await tester.tap(_close);
    await settle(tester);
    expect(_card, findsNothing);
  });

  // On Get charts the card would only say what the page is there for.
  group('away while Get charts is open', () {
    final anyCard = find.byKey(const Key('noChartCard'), skipOffstage: false);
    final back = find.byKey(const Key('backButton'));
    const phone = Size(412, 820);
    const wide = Size(1280, 800);

    Future<void> tapKey(WidgetTester tester, String key) async {
      final f = find.byKey(Key(key));
      await tester.ensureVisible(f);
      await tester.pumpAndSettle();
      await tester.tap(f);
      await tester.pumpAndSettle();
    }

    for (final ui in [UiSize.comfortable, UiSize.compact]) {
      for (final linux in [false, true]) {
        final at = '${ui.name}${linux ? '_linux' : ''}';

        void platform() {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
        }

        for (final kind in ChartCardKind.values) {
          for (final size in [phone, wide]) {
            testWidgets(
              'from_the_card_${kind.name}_${size.width.toInt()}_$at',
              (tester) async {
                platform();
                api.card = kind;
                await pump(tester, size: size, ui: ui);
                await tester.tap(_get);
                await tester.pumpAndSettle();
                expect(find.byType(GetChartsScreen), findsOneWidget);
                expect(anyCard, findsNothing);
                // Still away after the chart moves.
                api.emit(
                  const EngineEventDto(kind: EngineEventKind.chartsChanged),
                );
                await settle(tester);
                expect(anyCard, findsNothing);
                await tester.tap(back.last);
                await tester.pumpAndSettle();
                expect(_card, findsOneWidget);
                debugDefaultTargetPlatformOverride = null;
              },
            );
          }
        }

        testWidgets('from_chart_settings_$at', (tester) async {
          platform();
          api.card = ChartCardKind.noCharts;
          await pump(tester, size: wide, ui: ui);
          await tapKey(tester, 'menuPlace_charts');
          await tapKey(tester, 'chartSettingsRow');
          expect(_card, findsOneWidget);
          await tapKey(tester, 'getChartsButton');
          expect(find.byType(GetChartsScreen), findsOneWidget);
          expect(anyCard, findsNothing);
          await tester.tap(back.last);
          await tester.pumpAndSettle();
          expect(_card, findsOneWidget);
          debugDefaultTargetPlatformOverride = null;
        });

        // The page moves between the sidebar and a full page.
        testWidgets('across_the_wide_narrow_cut_off_$at', (tester) async {
          platform();
          api.card = ChartCardKind.noCharts;
          await pump(tester, size: wide, ui: ui);
          await tester.tap(_get);
          await tester.pumpAndSettle();
          for (final size in [phone, wide]) {
            tester.view.physicalSize = size;
            await tester.pumpAndSettle();
            expect(find.byType(GetChartsScreen), findsOneWidget);
            expect(anyCard, findsNothing, reason: '$size');
          }
          await tester.tap(back.last);
          await tester.pumpAndSettle();
          expect(_card, findsOneWidget);
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }

    testWidgets('opened_twice_it_waits_for_both', (tester) async {
      api.card = ChartCardKind.noCharts;
      await pump(tester, size: wide);
      final get = tester.widget<NoChartCard>(find.byType(NoChartCard)).onGet!;
      get();
      get();
      await tester.pumpAndSettle();
      await tester.tap(back.last);
      await tester.pumpAndSettle();
      expect(find.byType(GetChartsScreen), findsOneWidget);
      expect(anyCard, findsNothing);
      await tester.tap(back.last);
      await tester.pumpAndSettle();
      expect(_card, findsOneWidget);
    });

    testWidgets('the_app_taken_down_with_it_open', (tester) async {
      api.card = ChartCardKind.noCharts;
      await pump(tester);
      await tester.tap(_get);
      await tester.pumpAndSettle();
      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pump();
      expect(tester.takeException(), isNull);
    });
  });

  group('one notice, not two', () {
    setUp(() {
      api.groups.add(
        const ChartGroupDto(id: 'sat', name: 'Satellite', elements: []),
      );
      api.coverage = coverageOf(ViewCoverageKind.nothing);
      api.chartList = const [
        ChartInfoDto(
          path: '/c/sat/a.kap',
          name: 'a',
          kind: ChartKindDto.bsb,
          south: 18,
          west: 72,
          north: 20,
          east: 74,
          scale: 50000,
        ),
      ];
    });

    Future<void> switchGroup(WidgetTester tester) async {
      await tester.tap(find.byKey(const Key('groupButton')));
      await tester.pumpAndSettle();
      final row = find.byKey(const Key('showingRow'));
      await tester.ensureVisible(row);
      await tester.pumpAndSettle();
      await tester.tap(row);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('groupChoice_sat')));
      await settle(tester);
    }

    final message = find.text('No charts in Satellite cover this area');

    testWidgets('the_card_replaces_the_no_charts_message', (tester) async {
      api.card = ChartCardKind.noChartHere;
      await pump(tester);
      await switchGroup(tester);
      expect(_card, findsOneWidget);
      expect(message, findsNothing);
    });

    testWidgets('closed_the_message_still_answers_a_group_switch', (
      tester,
    ) async {
      api.card = ChartCardKind.noChartHere;
      await pump(tester);
      await tester.tap(_close);
      await settle(tester);
      await switchGroup(tester);
      expect(message, findsOneWidget);
    });

    testWidgets('switched_off_charts_keep_their_own_message', (tester) async {
      api.coverage = coverageOf(
        ViewCoverageKind.off,
        offFolders: const [ChartFolderDto(path: '/c/s', name: 'Satellite')],
      );
      await pump(tester);
      await switchGroup(tester);
      expect(_card, findsNothing);
      expect(find.text('Your charts here are switched off'), findsOneWidget);
    });
  });

  group('gives way', () {
    setUp(() => api.card = ChartCardKind.noCharts);

    testWidgets('while_a_route_is_drawn', (tester) async {
      await pump(tester);
      expect(_card, findsOneWidget);
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      final item = find.byKey(const Key('menuNewRoute'));
      await tester.ensureVisible(item);
      await tester.pumpAndSettle();
      await tester.tap(item);
      await tester.pumpAndSettle();
      expect(_card, findsNothing);
      await tester.tap(find.byKey(const Key('cancelEditButton')));
      await tester.pumpAndSettle();
      expect(_card, findsOneWidget);
    });

    testWidgets('while_a_mob_is_active_and_placed', (tester) async {
      await pump(tester);
      api.emitMob(_mobUp);
      await settle(tester);
      expect(_card, findsNothing);
      final toChart = find.byKey(const Key('mobChartButton'));
      if (toChart.evaluate().isNotEmpty) {
        await tester.tap(toChart);
        await settle(tester);
      }
      expect(find.byKey(const Key('mobStrip')), findsOneWidget);
      expect(_card, findsNothing);
      final place = find.byKey(const Key('mobStripPlaceButton'));
      await tester.ensureVisible(place);
      await settle(tester);
      await tester.tap(place);
      await settle(tester);
      expect(find.byKey(const Key('pickBar')), findsOneWidget);
      expect(_card, findsNothing);
    });

    testWidgets('while_an_anchor_alarm_shows', (tester) async {
      await pump(tester);
      api.emitAnchor(_dragging);
      await settle(tester);
      expect(_card, findsNothing);
      // Stopped, but the boat is still dragging: still no card.
      await tester.tap(find.byKey(const Key('stopAlarmButton')));
      await tester.pumpAndSettle();
      expect(_card, findsNothing);
    });

    testWidgets('while_an_area_is_picked', (tester) async {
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
      api.panels[(_plugin, 'main')] = _node(
        'root',
        UiKindDto.column,
        children: [_node('a', UiKindDto.area)],
      );
      await pump(tester);
      expect(_card, findsOneWidget);
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      final row = find.byKey(const Key('menuExtra_$_plugin/main'));
      await tester.ensureVisible(row);
      await tester.pumpAndSettle();
      await tester.tap(row);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('viewAreaFrame')), findsOneWidget);
      expect(_card, findsNothing);
    });
  });

  group('room', () {
    /// Without [timeBar]: at double text the time bar itself overflows on
    /// a phone, card or no card.
    Future<void> plugins({required bool timeBar}) async {
      await installInto(
        api,
        offerOf(
          manifest: manifestOf(id: _plugin, name: 'Areas'),
        ),
      );
      api.pluginPanelList = const [
        PluginPanelInfoDto(
          menu: false,
          plugin: _plugin,
          panel: 'main',
          title: '',
        ),
      ];
      api.panels[(_plugin, 'main')] = _node(
        'root',
        UiKindDto.column,
        children: [_node('t', UiKindDto.text)],
      );
      api.chartButtonList = const [
        ChartButtonDto(
          plugin: _plugin,
          id: 'open',
          label: [
            UiCellDto(kind: UiCellKind.text, text: '3 harbours', fieldIds: []),
          ],
          level: PluginLevelDto.info,
          opens: 'main',
          outsideOnly: false,
        ),
      ];
      // A field layer brings the time bar.
      api.fieldLayerList = [
        if (timeBar)
          FieldLayerDto(
            id: 'f',
            plugin: _plugin,
            quantity: FieldQuantityDto.wind,
            source: 'Made up',
            runMs: api.pluginNowMs,
            validTimes: stepsFrom(api.pluginNowMs, 24),
            on_: true,
            look: FieldLookDto.barbs,
            looks: const [FieldLookDto.barbs],
            wash: false,
            marks: false,
            inRangeAtChartTime: true,
            stopped: false,
            generation: 1,
          ),
      ];
    }

    void clearOf(Rect card, Finder what, String name) {
      for (final e in what.evaluate()) {
        final box = e.renderObject! as RenderBox;
        final other = box.localToGlobal(Offset.zero) & box.size;
        expect(card.overlaps(other), isFalse, reason: '$name $other, $card');
      }
    }

    /// The card is on the chart and clear of everything that matters.
    void expectClear(WidgetTester tester, UiSize ui) {
      expect(tester.takeException(), isNull);
      if (_card.evaluate().isEmpty) return;
      final card = tester.getRect(_card);
      final chart = tester.getRect(find.byType(FlutterMap));
      expect(chart.expandToInclude(card), chart, reason: '$card in $chart');
      for (final k in const [
        'mobButton',
        'groupButton',
        'menuButton',
        'centreButton',
        'topStrips',
        'sideStrips',
        'gpsOffBanner',
        'chartButton_${_plugin}_open',
        'timeBar',
        'sidebar',
        'pluginSidePanel',
      ]) {
        clearOf(card, find.byKey(Key(k)), k);
      }
      clearOf(card, find.byType(SimulatorBanner), 'SIMULATOR banner');
      clearOf(card, find.byType(InstrumentStrip), 'instruments');
      final floor = ui == UiSize.compact ? 40.0 : 48.0;
      for (final button in [_get, _close]) {
        final size = tester.getSize(button);
        expect(size.width, greaterThanOrEqualTo(floor), reason: '$button');
        expect(size.height, greaterThanOrEqualTo(floor), reason: '$button');
      }
    }

    for (final ui in [UiSize.comfortable, UiSize.compact]) {
      for (final size in const [
        Size(360, 640),
        Size(412, 820),
        Size(800, 360),
        Size(1280, 800),
      ]) {
        for (final scale in [1.0, 2.0]) {
          final where =
              '${ui.name}_${size.width.toInt()}x${size.height.toInt()}'
              '_x${scale.toInt()}';

          testWidgets('card_is_clear_$where', (tester) async {
            // As the desktop it is, in Compact.
            if (ui == UiSize.compact) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            }
            try {
              await plugins(timeBar: scale == 1);
              // At double text the instruments overflow sideways on a
              // phone, card or no card: not what is tested here.
              final report = FlutterError.onError!;
              if (scale == 2) {
                FlutterError.onError = (d) {
                  if (!d.toString().contains('instrument_strip.dart')) {
                    report(d);
                  }
                };
                addTearDown(() => FlutterError.onError = report);
              }
              api.card = ChartCardKind.noCharts;
              final gps = ValueNotifier<GpsOff?>(GpsOff.locationOff);
              await pump(
                tester,
                size: size,
                ui: ui,
                textScale: scale,
                gps: gps,
              );
              expectClear(tester, ui);
              if (scale == 1) {
                expect(_get.hitTestable(), findsOneWidget);
                expect(_close.hitTestable(), findsOneWidget);
              }
              // The SIMULATOR banner too.
              api.setSimulator(
                const SimConfigDto(
                  start: LatLonDto(lat: 18.92, lon: 72.83),
                  sogKn: 6,
                  cogDeg: 250,
                ),
              );
              gps.value = GpsOff.locationOff;
              await settle(tester);
              expectClear(tester, ui);
              // The plugin's panel: beside the chart, or over its foot.
              final open = find.byKey(const Key('chartButton_${_plugin}_open'));
              if (open.hitTestable().evaluate().isNotEmpty) {
                await tester.tap(open);
                await settle(tester);
                if (find.byKey(const Key('shortSheet')).evaluate().isEmpty) {
                  expectClear(tester, ui);
                }
              }
            } finally {
              debugDefaultTargetPlatformOverride = null;
            }
          });
        }
      }
    }
  });

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    testWidgets('night_has_no_white_${ui.name}', (tester) async {
      api.card = ChartCardKind.noCharts;
      await pump(tester, ui: ui, mode: ColourModeDto.night);
      expect(
        DhruvaSizes.of(tester.element(_card)).isCompact,
        ui == UiSize.compact,
      );
      for (final m in tester.widgetList<Material>(
        find.descendant(of: _card, matching: find.byType(Material)),
      )) {
        if (m.type == MaterialType.transparency) continue;
        expect(_white(m.color ?? const Color(0xFF000000)), isFalse);
      }
      final texts = tester.widgetList<RichText>(
        find.descendant(of: _card, matching: find.byType(RichText)),
      );
      expect(texts, isNotEmpty);
      for (final t in texts) {
        final c = t.text.style?.color;
        expect(c, isNotNull, reason: t.text.toPlainText());
        expect(_white(c!), isFalse, reason: t.text.toPlainText());
      }
    });
  }
}

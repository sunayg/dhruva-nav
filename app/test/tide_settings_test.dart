// SPDX-License-Identifier: GPL-3.0-or-later

// Settings → Tide data and the credits page: the source list, adding
// files (picker and typed path), removing, moving, built-in switches,
// units and zone, the empty state, the Settings entry, credits, and
// layout in both sizes, three modes, on Linux too.

import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_credits_screen.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:dhruva/tides/tide_settings_screen.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_alarm.dart';
import 'fakes/fake_engine_api.dart';
import 'fakes/fake_settings_platform.dart';

TideSourceDto src(
  String key,
  String name, {
  bool builtin = false,
  bool enabled = true,
  bool loading = false,
  int stations = 10,
  String? error,
  List<String> warnings = const [],
}) => TideSourceDto(
  key: key,
  name: name,
  builtin: builtin,
  enabled: enabled,
  loading: loading,
  stations: stations,
  error: error,
  warnings: warnings,
);

final xtide = src('builtin:xtide', 'XTide', builtin: true, stations: 3000);
final ticon = src(
  'builtin:ticon',
  'TICON',
  builtin: true,
  enabled: false,
  stations: 1690,
);
final mine1 = src('/data/user-tides/a.tcd', 'a.tcd', stations: 12);
final mine2 = src(
  '/data/user-tides/b.tcd',
  'b.tcd',
  error: 'b.tcd: record 3 is cut short',
);

/// Night rule: red on black, no white, no blue (0..255 values).
bool nightOk(Color c) {
  final r = c.r * 255;
  final g = c.g * 255;
  final b = c.b * 255;
  return g <= r * 0.2 + 1 && b <= r * 0.2 + 1;
}

/// Every tap target on screen is at least [min] square.
void expectTargetsAtLeast(WidgetTester tester, double min, String where) {
  final view = tester.view.physicalSize / tester.view.devicePixelRatio;
  final screen = Offset.zero & view;
  final targets = [
    ...find.byType(ButtonStyleButton).evaluate(),
    ...find.byType(IconButton).evaluate(),
    ...find.byType(Switch).evaluate(),
    ...find.byType(ListTile).evaluate(),
    ...find.byType(InkWell).evaluate(),
  ];
  expect(targets, isNotEmpty, reason: where);
  for (final e in targets) {
    final rect = tester.getRect(find.byElementPredicate((x) => x == e));
    if (!screen.overlaps(rect)) continue;
    expect(
      rect.width,
      greaterThanOrEqualTo(min),
      reason: '$where: ${e.widget} $rect',
    );
    expect(
      rect.height,
      greaterThanOrEqualTo(min),
      reason: '$where: ${e.widget} $rect',
    );
  }
}

void main() {
  late FakeEngineApi api;
  late FakeSettingsPlatform platform;
  late TidePrefsController prefs;

  setUp(() {
    api = FakeEngineApi();
    platform = FakeSettingsPlatform();
    prefs = TidePrefsController();
    api.tideSourceList = [mine1, mine2, xtide, ticon];
  });
  tearDown(() => api.close());

  Future<void> pumpScreen(
    WidgetTester tester, {
    UiDensity density = UiDensity.comfortable,
    ColourModeDto mode = ColourModeDto.day,
    Size view = const Size(800, 1600),
    Widget? home,
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home:
            home ??
            TideSettingsScreen(api: api, prefs: prefs, platform: platform),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> tapKey(WidgetTester tester, String key) async {
    final f = find.byKey(Key(key));
    await tester.ensureVisible(f);
    await tester.pump();
    await tester.tap(f);
    await tester.pump(const Duration(milliseconds: 100));
  }

  group('source list', () {
    testWidgets('lists_sources_with_kind_and_count', (tester) async {
      await pumpScreen(tester);
      expect(find.text('XTide'), findsOneWidget);
      expect(find.text('TICON'), findsOneWidget);
      expect(find.text('a.tcd'), findsOneWidget);
      expect(find.textContaining('Built in'), findsNWidgets(2));
      expect(find.textContaining('Your file'), findsWidgets);
      expect(find.textContaining('3000 stations'), findsOneWidget);
      expect(find.textContaining('12 stations'), findsOneWidget);
    });

    testWidgets('error_row_shows_file_name_and_error', (tester) async {
      await pumpScreen(tester);
      expect(find.text('b.tcd'), findsOneWidget);
      final err = find.text('b.tcd: record 3 is cut short');
      expect(err, findsOneWidget);
      final style = tester.widget<Text>(err).style;
      final theme = Theme.of(tester.element(err));
      expect(style?.color, theme.colorScheme.error);
    });

    testWidgets('loading_source_says_loading', (tester) async {
      api.tideSourceList = [
        src('builtin:xtide', 'XTide', builtin: true, loading: true),
      ];
      await pumpScreen(tester);
      expect(find.textContaining('Loading'), findsOneWidget);
      expect(find.textContaining('stations'), findsNothing);
    });

    testWidgets('warnings_are_shown', (tester) async {
      api.tideSourceList = [
        src('/u/a', 'a', warnings: const ['HARMONIC file not found for a']),
      ];
      await pumpScreen(tester);
      expect(find.text('HARMONIC file not found for a'), findsOneWidget);
    });

    testWidgets('refreshes_on_tides_changed', (tester) async {
      api.tideSourceList = [
        src('builtin:xtide', 'XTide', builtin: true, loading: true),
      ];
      await pumpScreen(tester);
      expect(find.textContaining('Loading'), findsOneWidget);
      api.tideSourceList = [xtide];
      api.emit(const EngineEventDto(kind: EngineEventKind.tidesChanged));
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.textContaining('Loading'), findsNothing);
      expect(find.textContaining('3000 stations'), findsOneWidget);
    });
  });

  group('built-in sets', () {
    testWidgets('switch_calls_set_builtin', (tester) async {
      await pumpScreen(tester);
      await tapKey(tester, 'tideBuiltinSwitch_builtin:ticon');
      expect(api.tideCalls, ['builtin builtin:ticon on']);
      await tapKey(tester, 'tideBuiltinSwitch_builtin:xtide');
      expect(api.tideCalls.last, 'builtin builtin:xtide off');
    });

    testWidgets('user_files_have_no_builtin_switch', (tester) async {
      await pumpScreen(tester);
      expect(
        find.byKey(const Key('tideBuiltinSwitch_/data/user-tides/a.tcd')),
        findsNothing,
      );
    });

    testWidgets('empty_state_when_nothing_is_on', (tester) async {
      api.tideSourceList = [
        src('builtin:xtide', 'XTide', builtin: true, enabled: false),
        ticon,
      ];
      await pumpScreen(tester);
      expect(
        find.text('No tide data: every set is off and no files are added'),
        findsOneWidget,
      );
    });

    testWidgets('no_empty_text_when_a_set_is_on', (tester) async {
      await pumpScreen(tester);
      expect(find.textContaining('No tide data'), findsNothing);
    });

    testWidgets('no_empty_text_when_only_a_file_is_added', (tester) async {
      api.tideSourceList = [
        mine1,
        src('builtin:xtide', 'XTide', builtin: true, enabled: false),
      ];
      await pumpScreen(tester);
      expect(find.textContaining('No tide data'), findsNothing);
    });
  });

  group('adding files', () {
    testWidgets('picker_paths_go_to_add_tide_files', (tester) async {
      platform.pickedFiles = ['/x/HARMONICS_NO_US', '/x/HARMONICS_NO_US.IDX'];
      await pumpScreen(tester);
      await tapKey(tester, 'tideAddFiles');
      expect(platform.calls, ['pickFiles']);
      expect(api.addedTideFiles, [
        ['/x/HARMONICS_NO_US', '/x/HARMONICS_NO_US.IDX'],
      ]);
    });

    testWidgets('cancelled_picker_adds_nothing', (tester) async {
      platform.pickedFiles = null;
      await pumpScreen(tester);
      await tapKey(tester, 'tideAddFiles');
      expect(api.addedTideFiles, isEmpty);
    });

    testWidgets('picker_missing_shows_path_field', (tester) async {
      platform.pickerMissing = true;
      await pumpScreen(tester);
      expect(find.byKey(const Key('tidePathField')), findsNothing);
      await tapKey(tester, 'tideAddFiles');
      expect(find.byKey(const Key('tidePathField')), findsOneWidget);
      expect(api.addedTideFiles, isEmpty);
      await tester.enterText(
        find.byKey(const Key('tidePathField')),
        ' /home/me/tides/x.tcd ',
      );
      await tapKey(tester, 'tidePathAdd');
      expect(api.addedTideFiles, [
        ['/home/me/tides/x.tcd'],
      ]);
    });

    testWidgets('type_a_path_button_opens_field', (tester) async {
      await pumpScreen(tester);
      await tapKey(tester, 'tideTypePath');
      expect(find.byKey(const Key('tidePathField')), findsOneWidget);
    });

    testWidgets('add_error_is_shown', (tester) async {
      api.addTideError = const BridgeError(
        kind: BridgeErrorKind.store,
        message: 'Cannot write to /data/user-tides',
      );
      platform.pickedFiles = ['/x/a.tcd'];
      await pumpScreen(tester);
      await tapKey(tester, 'tideAddFiles');
      expect(find.text('Cannot write to /data/user-tides'), findsOneWidget);
    });
  });

  group('remove and move', () {
    testWidgets('remove_asks_then_removes', (tester) async {
      await pumpScreen(tester);
      await tapKey(tester, 'tideRemove_/data/user-tides/a.tcd');
      expect(find.textContaining('Remove'), findsWidgets);
      expect(api.tideCalls, isEmpty, reason: 'asks first');
      await tester.tap(find.byKey(const Key('cancelButton')));
      await tester.pump(const Duration(milliseconds: 400));
      expect(api.tideCalls, isEmpty);
      await tapKey(tester, 'tideRemove_/data/user-tides/a.tcd');
      await tester.tap(find.byKey(const Key('confirmDeleteButton')));
      await tester.pump(const Duration(milliseconds: 400));
      expect(api.tideCalls, ['remove /data/user-tides/a.tcd']);
    });

    testWidgets('error_row_can_be_removed', (tester) async {
      await pumpScreen(tester);
      expect(
        find.byKey(const Key('tideRemove_/data/user-tides/b.tcd')),
        findsOneWidget,
      );
    });

    testWidgets('builtin_rows_have_no_remove_or_move', (tester) async {
      await pumpScreen(tester);
      expect(find.byKey(const Key('tideRemove_builtin:xtide')), findsNothing);
      expect(find.byKey(const Key('tideMoveUp_builtin:xtide')), findsNothing);
    });

    testWidgets('move_calls_move_tide_source', (tester) async {
      await pumpScreen(tester);
      await tapKey(tester, 'tideMoveDown_/data/user-tides/a.tcd');
      await tapKey(tester, 'tideMoveUp_/data/user-tides/b.tcd');
      expect(api.tideCalls, [
        'move /data/user-tides/a.tcd down',
        'move /data/user-tides/b.tcd up',
      ]);
    });

    testWidgets('first_cannot_go_up_last_cannot_go_down', (tester) async {
      await pumpScreen(tester);
      final up = tester.widget<IconButton>(
        find.byKey(const Key('tideMoveUp_/data/user-tides/a.tcd')),
      );
      final down = tester.widget<IconButton>(
        find.byKey(const Key('tideMoveDown_/data/user-tides/b.tcd')),
      );
      expect(up.onPressed, isNull);
      expect(down.onPressed, isNull);
    });
  });

  group('units and time zone', () {
    testWidgets('unit_buttons_edit_prefs', (tester) async {
      await pumpScreen(tester);
      await tapKey(tester, 'tideUnitFeet');
      expect(prefs.value.unit, HeightUnit.feet);
      await tapKey(tester, 'tideUnitMetres');
      expect(prefs.value.unit, HeightUnit.metres);
    });

    testWidgets('zone_buttons_edit_prefs', (tester) async {
      await pumpScreen(tester);
      await tapKey(tester, 'tideZoneUtc');
      expect(prefs.value.zone, TideTimeZone.utc);
      await tapKey(tester, 'tideZoneStation');
      expect(prefs.value.zone, TideTimeZone.station);
      await tapKey(tester, 'tideZoneDevice');
      expect(prefs.value.zone, TideTimeZone.device);
    });

    testWidgets('layer_switch_is_not_here', (tester) async {
      await pumpScreen(tester);
      expect(find.byKey(const Key('tidesLayerSwitch')), findsNothing);
      expect(prefs.value.layerOn, isTrue);
    });
  });

  group('credits', () {
    testWidgets('link_opens_credits_page', (tester) async {
      await pumpScreen(tester);
      await tapKey(tester, 'tideCreditsLink');
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.byType(TideCreditsScreen), findsOneWidget);
    });

    testWidgets('credits_text', (tester) async {
      await pumpScreen(tester, home: TideCreditsScreen(api: api));
      final all = find.byType(Text);
      String text() => tester
          .widgetList<Text>(all)
          .map((t) => t.data ?? t.textSpan?.toPlainText() ?? '')
          .join('\n');
      expect(text(), contains('CC BY-SA 4.0'));
      expect(text(), contains('DGFI-TUM'));
      expect(text(), contains('Not official NOAA predictions'));
      expect(
        text(),
        contains(
          "Data from NOAA's National Ocean Service via XTide (David Flater). "
          'Public domain.',
        ),
      );
      expect(text(), contains('NOT FOR NAVIGATION'));
      expect(text(), contains('In no event will David Flater be liable'));
    });
  });

  group('Settings entry', () {
    testWidgets('tide_data_tile_opens_page', (tester) async {
      final watch = AnchorWatch(
        api: api,
        service: FakeAlarmService(),
        player: FakeAlarmPlayer(),
      )..start();
      addTearDown(watch.dispose);
      await pumpScreen(
        tester,
        home: SettingsScreen(
          api: api,
          watch: watch,
          mode: ValueNotifier(ColourModeDto.day),
          onModeChanged: (_) {},
          size: ValueNotifier(UiSize.auto),
          onSizeChanged: (_) {},
          mapCentre: () => const LatLng(10, 70),
          platform: platform,
          tidePrefs: prefs,
        ),
      );
      await tester.scrollUntilVisible(
        find.byKey(const Key('tideDataTile')),
        300,
        scrollable: find.byType(Scrollable).first,
      );
      await tapKey(tester, 'tideDataTile');
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.byType(TideSettingsScreen), findsOneWidget);
      expect(find.text('XTide'), findsOneWidget);
    });
  });

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      for (final mode in ColourModeDto.values) {
        final name = '${density.name}_${mode.name}${linux ? '_on_linux' : ''}';
        final floor = density == UiDensity.compact ? 40.0 : 48.0;

        void asLinux() {
          if (!linux) return;
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }

        for (final credits in [false, true]) {
          final page = credits ? 'credits' : 'settings';
          testWidgets('layout_${page}_$name', (tester) async {
            asLinux();
            platform.pickerMissing = true;
            for (final view in const [Size(800, 1600), Size(360, 640)]) {
              await pumpScreen(
                tester,
                density: density,
                mode: mode,
                view: view,
                home: credits
                    ? TideCreditsScreen(api: api)
                    : TideSettingsScreen(
                        api: api,
                        prefs: prefs,
                        platform: platform,
                      ),
              );
              expect(tester.takeException(), isNull, reason: '$view');
              if (!credits) {
                // Show the path field too.
                final type = find.byKey(const Key('tideTypePath'));
                if (type.evaluate().isNotEmpty) {
                  await tester.ensureVisible(type);
                  await tester.tap(type);
                  await tester.pump(const Duration(milliseconds: 100));
                }
              }
              expect(tester.takeException(), isNull, reason: '$view');
              expectTargetsAtLeast(tester, floor, '$page $view');
              if (mode == ColourModeDto.night) {
                final texts = tester.widgetList<RichText>(
                  find.byType(RichText),
                );
                expect(texts, isNotEmpty);
                for (final t in texts) {
                  final c = t.text.style?.color;
                  if (c != null) {
                    expect(
                      nightOk(c),
                      isTrue,
                      reason: '$c in "${t.text.toPlainText()}"',
                    );
                  }
                }
              }
            }
          });
        }

        testWidgets('rows_scroll_and_targets_$name', (tester) async {
          asLinux();
          // Many files: the list scrolls and every row's buttons keep size.
          api.tideSourceList = [
            for (var i = 0; i < 8; i++) src('/u/f$i.tcd', 'f$i.tcd'),
            xtide,
            ticon,
          ];
          await pumpScreen(
            tester,
            density: density,
            mode: mode,
            view: const Size(360, 640),
          );
          expect(tester.takeException(), isNull);
          final up = find.byKey(const Key('tideMoveUp_/u/f3.tcd'));
          await tester.ensureVisible(up);
          await tester.pump();
          expect(tester.getSize(up).height, greaterThanOrEqualTo(floor));
          expect(tester.getSize(up).width, greaterThanOrEqualTo(floor));
        });
      }
    }
  }
}

// SPDX-License-Identifier: GPL-3.0-or-later

// Settings → Tide data and the credits page: the source list, adding
// files (picker and typed path), removing, moving, built-in switches,
// units and zone, the empty state, the Settings entry, credits, and
// layout in both sizes, three modes, on Linux too.

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/settings_platform.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_credits_screen.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:dhruva/tides/tide_settings_screen.dart';

import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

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

/// An engine whose `addTideFiles` finishes when the test says so.
class SlowAddApi extends FakeEngineApi {
  final adds = <Completer<void>>[];

  @override
  Future<void> addTideFiles(List<String> paths) {
    addedTideFiles.add(List.of(paths));
    final c = Completer<void>();
    adds.add(c);
    return c.future;
  }
}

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
    // A predicate: a page row's ink is an InkWell of its own kind.
    ...find.byWidgetPredicate((w) => w is InkWell).evaluate(),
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

/// A file picker that stays open until [hold] completes.
class _HeldPicker extends FakeSettingsPlatform {
  Completer<void>? hold;

  @override
  Future<List<String>?> pickFiles() async {
    final picked = await super.pickFiles();
    await hold?.future;
    return picked;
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

  /// Press "Add files": the picker opens, or the path box where there is no
  /// picker.
  Future<void> addFiles(WidgetTester tester) async {
    await tapKey(tester, 'tideAddFiles');
    await tester.pumpAndSettle();
  }

  Future<void> removeVia(WidgetTester tester, String key) async {
    await tapKey(tester, 'tideMenu_$key');
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(Key('tideRemove_$key')));
    await tester.pumpAndSettle();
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
        find.text('No tide data. Turn one on or add a file.'),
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
      await addFiles(tester);
      expect(platform.calls, ['pickFiles']);
      expect(api.addedTideFiles, [
        ['/x/HARMONICS_NO_US', '/x/HARMONICS_NO_US.IDX'],
      ]);
    });

    testWidgets('cancelled_picker_adds_nothing', (tester) async {
      platform.pickedFiles = null;
      await pumpScreen(tester);
      await addFiles(tester);
      expect(api.addedTideFiles, isEmpty);
    });

    testWidgets('picker_missing_falls_back_to_path_box', (tester) async {
      platform.pickerMissing = true;
      await pumpScreen(tester);
      expect(find.byKey(const Key('tidePathField')), findsNothing);
      await addFiles(tester);
      expect(find.byKey(const Key('tidePathField')), findsOneWidget);
      expect(find.widgetWithText(TextButton, 'Add'), findsOneWidget);
      expect(find.widgetWithText(OutlinedButton, 'Add files'), findsOneWidget);
      expect(find.text('No file picker here. Type the path.'), findsOneWidget);
      expect(api.addedTideFiles, isEmpty);
      await tester.enterText(
        find.byKey(const Key('tidePathField')),
        ' /home/me/tides/x.tcd ',
      );
      await tapKey(tester, 'tidePathAdd');
      await tester.pumpAndSettle();
      expect(api.addedTideFiles, [
        ['/home/me/tides/x.tcd'],
      ]);
      expect(find.byKey(const Key('tidePathField')), findsNothing);
    });

    for (final density in UiDensity.values) {
      testWidgets('add_files_opens_the_picker_at_once_${density.name}', (
        tester,
      ) async {
        platform.pickedFiles = ['/x/a.tcd'];
        await pumpScreen(tester, density: density);
        await tapKey(tester, 'tideAddFiles');
        expect(platform.calls, ['pickFiles']);
        expect(find.byType(SimpleDialog), findsNothing);
        expect(find.text('Choose files'), findsNothing);
        expect(find.text('Type a path'), findsNothing);
        expect(find.byKey(const Key('tidePathField')), findsNothing);
        expect(api.addedTideFiles, [
          ['/x/a.tcd'],
        ]);
      });
    }

    testWidgets('a_second_tap_opens_no_second_picker', (tester) async {
      final slow = _HeldPicker()..hold = Completer<void>();
      await pumpScreen(
        tester,
        home: TideSettingsScreen(api: api, prefs: prefs, platform: slow),
      );
      await tapKey(tester, 'tideAddFiles');
      await tapKey(tester, 'tideAddFiles');
      expect(slow.calls, ['pickFiles']);
      slow.hold!.complete();
      await tester.pump(const Duration(milliseconds: 100));
      await tapKey(tester, 'tideAddFiles');
      expect(slow.calls, ['pickFiles', 'pickFiles']);
    });

    testWidgets('closing_the_path_box_adds_nothing', (tester) async {
      platform.pickerMissing = true;
      await pumpScreen(tester);
      await addFiles(tester);
      await tester.tap(find.byKey(const Key('tidePathCancel')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('tidePathField')), findsNothing);
      expect(api.addedTideFiles, isEmpty);
    });

    testWidgets('add_error_is_shown', (tester) async {
      api.addTideError = const BridgeError(
        kind: BridgeErrorKind.store,
        message: 'Cannot write to /data/user-tides',
      );
      platform.pickedFiles = ['/x/a.tcd'];
      await pumpScreen(tester);
      await addFiles(tester);
      expect(find.text('Cannot write to /data/user-tides'), findsOneWidget);
    });
  });

  group('remove and move', () {
    testWidgets('remove_asks_then_removes', (tester) async {
      await pumpScreen(tester);
      await removeVia(tester, '/data/user-tides/a.tcd');
      expect(find.textContaining('Remove'), findsWidgets);
      expect(api.tideCalls, isEmpty, reason: 'asks first');
      await tester.tap(find.byKey(const Key('cancelButton')));
      await tester.pump(const Duration(milliseconds: 400));
      expect(api.tideCalls, isEmpty);
      await removeVia(tester, '/data/user-tides/a.tcd');
      await tester.tap(find.byKey(const Key('confirmDeleteButton')));
      await tester.pump(const Duration(milliseconds: 400));
      expect(api.tideCalls, ['remove /data/user-tides/a.tcd']);
    });

    testWidgets('error_row_can_be_removed', (tester) async {
      await pumpScreen(tester);
      await tapKey(tester, 'tideMenu_/data/user-tides/b.tcd');
      await tester.pumpAndSettle();
      expect(
        find.byKey(const Key('tideRemove_/data/user-tides/b.tcd')),
        findsOneWidget,
      );
    });

    testWidgets('builtin_rows_have_no_remove_or_move', (tester) async {
      await pumpScreen(tester);
      expect(find.byKey(const Key('tideMenu_builtin:xtide')), findsNothing);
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

  group('page', () {
    testWidgets('tides_page_headings_and_order', (tester) async {
      await pumpScreen(tester);
      double top(Finder f) {
        expect(f, findsOneWidget);
        return tester.getTopLeft(f).dy;
      }

      final files = top(find.text('Tide files'));
      final add = top(find.byKey(const Key('tideAddFiles')));
      final height = top(find.text('Height'));
      final zone = top(find.text('Time zone'));
      final credits = top(find.byKey(const Key('tideCreditsLink')));
      expect(files < add && add < height, isTrue);
      expect(height < zone && zone < credits, isTrue);
      expect(find.text('Credits'), findsOneWidget);
      for (final old in [
        'Data sets',
        'Height unit',
        'Time zone of the times',
      ]) {
        expect(find.text(old), findsNothing);
      }
      expect(find.text('Metres'), findsOneWidget);
      expect(find.text('Feet'), findsOneWidget);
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

    for (final density in UiDensity.values) {
      testWidgets('tides_on_the_chart_is_first_${density.name}', (
        tester,
      ) async {
        await pumpScreen(tester, density: density);
        final sw = find.byKey(const Key('tidesLayerSwitch'));
        final title = find.text('Tides on the chart');
        expect(title, findsOneWidget);
        expect(
          tester.getTopLeft(title).dy,
          lessThan(tester.getTopLeft(find.text('Tide files')).dy),
        );
        expect(tester.widget<Switch>(sw).value, isTrue);
        expect(
          tester
              .getSize(
                find.ancestor(
                  of: sw,
                  matching: find.byWidgetPredicate((w) => w is InkWell),
                ),
              )
              .height,
          greaterThanOrEqualTo(DhruvaSizes.forDensity(density).tapFloor),
        );
        await tester.tap(sw);
        await tester.pump();
        expect(prefs.value.layerOn, isFalse);
        expect(tester.widget<Switch>(sw).value, isFalse);
      });
    }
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

    testWidgets('ticon_shows_licence_url_and_who_compiled_it', (tester) async {
      await pumpScreen(tester, home: TideCreditsScreen(api: api));
      expect(
        find.textContaining('https://creativecommons.org/licenses/by-sa/4.0/'),
        findsOneWidget,
      );
      expect(
        find.textContaining(
          'compiled by OpenCPN and Dhruva ships it unchanged',
        ),
        findsOneWidget,
      );
    });
  });

  group('Settings entry', () {
    testWidgets('tides_row_opens_page', (tester) async {
      final watch = AnchorWatch(
        api: api,
        hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
      )..start();
      addTearDown(watch.dispose);
      await pumpScreen(
        tester,
        home: SettingsScreen(
          api: api,
          watch: watch,
          mode: ValueNotifier(ColourModeDto.day),
          size: ValueNotifier(UiSize.auto),
          onSizeChanged: (_) {},
          mapCentre: () => const LatLng(10, 70),
          platform: platform,
          tidePrefs: prefs,
        ),
      );
      await tapKey(tester, 'settingsRow_tides');
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.byType(TideSettingsScreen), findsOneWidget);
      expect(find.byKey(const Key('tideSettingsPage')), findsOneWidget);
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
                // Show the path box too.
                await tapKey(tester, 'tideAddFiles');
                await tester.pumpAndSettle();
                expect(find.byKey(const Key('tidePathField')), findsOneWidget);
                expectTargetsAtLeast(tester, floor, '$page $view path box');
                await tester.tap(find.byKey(const Key('tidePathCancel')));
                await tester.pumpAndSettle();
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

  group('round 1', () {
    testWidgets('credits_has_nos_as_is_line', (tester) async {
      await pumpScreen(tester, home: TideCreditsScreen(api: api));
      expect(
        find.textContaining(
          'NOS provides its data "as is", and is not liable for any use of it.',
        ),
        findsOneWidget,
      );
    });

    testWidgets('reload_clears_old_error', (tester) async {
      api.addTideError = const BridgeError(
        kind: BridgeErrorKind.store,
        message: 'Cannot write to /data/user-tides',
      );
      platform.pickedFiles = ['/x/a.tcd'];
      await pumpScreen(tester);
      await addFiles(tester);
      expect(find.text('Cannot write to /data/user-tides'), findsOneWidget);
      api.addTideError = null;
      api.emit(const EngineEventDto(kind: EngineEventKind.tidesChanged));
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.text('Cannot write to /data/user-tides'), findsNothing);
    });

    testWidgets('builtin_switch_disabled_while_busy', (tester) async {
      final slow = SlowAddApi();
      addTearDown(slow.close);
      slow.tideSourceList = [xtide, ticon];
      platform.pickedFiles = ['/x/a.tcd'];
      await pumpScreen(
        tester,
        home: TideSettingsScreen(api: slow, prefs: prefs, platform: platform),
      );
      Switch sw() => tester.widget<Switch>(
        find.byKey(const Key('tideBuiltinSwitch_builtin:xtide')),
      );
      expect(sw().onChanged, isNotNull);
      await addFiles(tester);
      expect(slow.adds, hasLength(1));
      expect(sw().onChanged, isNull, reason: 'busy');
      slow.adds.single.complete();
      await tester.pump(const Duration(milliseconds: 100));
      expect(sw().onChanged, isNotNull);
    });

    test('files_picked_but_none_has_a_path_is_picker_unavailable', () async {
      final p = DefaultSettingsPlatform(
        isAndroid: false,
        filesPicker: (_) async => [null, null],
      );
      await expectLater(p.pickFiles(), throwsA(isA<PickerUnavailable>()));
    });

    test('some_paths_are_returned_cancel_is_null', () async {
      final some = DefaultSettingsPlatform(
        isAndroid: false,
        filesPicker: (_) async => ['/a', null, '/b'],
      );
      expect(await some.pickFiles(), ['/a', '/b']);
      final none = DefaultSettingsPlatform(
        isAndroid: false,
        filesPicker: (_) async => [],
      );
      expect(await none.pickFiles(), isNull);
    });

    test('tide_and_chart_files_have_their_own_titles', () async {
      final titles = <String>[];
      final p = DefaultSettingsPlatform(
        isAndroid: false,
        filesPicker: (title) async {
          titles.add(title);
          return ['/a.KAP', null];
        },
      );
      expect(await p.pickFiles(), ['/a.KAP']);
      expect(await p.pickChartFiles(), ['/a.KAP']);
      expect(titles, ['Tide files', 'Chart files']);
    });

    test('chart_files_cancel_is_null_and_any_failure_is_unavailable', () async {
      DefaultSettingsPlatform platform(Future<List<String?>> Function() pick) =>
          DefaultSettingsPlatform(isAndroid: false, filesPicker: (_) => pick());
      expect(await platform(() async => []).pickChartFiles(), isNull);
      for (final fail in <Future<List<String?>> Function()>[
        () async => [null],
        () async => throw StateError('no portal'),
      ]) {
        await expectLater(
          platform(fail).pickChartFiles(),
          throwsA(isA<PickerUnavailable>()),
        );
      }
    });

    testWidgets('tides_page_title_is_not_a_duplicate_heading', (tester) async {
      final watch = AnchorWatch(
        api: api,
        hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
      )..start();
      addTearDown(watch.dispose);
      await pumpScreen(
        tester,
        home: SettingsScreen(
          api: api,
          watch: watch,
          mode: ValueNotifier(ColourModeDto.day),
          size: ValueNotifier(UiSize.auto),
          onSizeChanged: (_) {},
          mapCentre: () => const LatLng(10, 70),
          platform: platform,
          tidePrefs: prefs,
        ),
      );
      expect(find.text('Tides'), findsOneWidget);
      await tapKey(tester, 'settingsRow_tides');
      // The page's title; the list under it is not shown.
      expect(find.text('Tides'), findsOneWidget);
      expect(find.text('Tide data sets and units'), findsNothing);
    });

    test('no_literal_sizes_in_new_tide_screens', () {
      final literal = RegExp(r'\b\d+(\.\d+)?\b');
      final token = RegExp(
        r'EdgeInsets|SizedBox|height:|width:|spacing:|runSpacing:|circular|'
        r'minHeight|minWidth|fontSize',
      );
      for (final f in [
        'lib/tides/tide_settings_screen.dart',
        'lib/tides/tide_credits_screen.dart',
      ]) {
        final lines = File(f).readAsLinesSync();
        for (var i = 0; i < lines.length; i++) {
          final l = lines[i];
          if (l.trimLeft().startsWith('//')) continue;
          if (token.hasMatch(l) && literal.hasMatch(l)) {
            fail('$f:${i + 1}: literal size: $l');
          }
        }
      }
    });

    for (final linux in [false, true]) {
      for (final density in UiDensity.values) {
        final name = '${density.name}${linux ? '_on_linux' : ''}';
        final sizes = DhruvaSizes.forDensity(density);

        void asLinux() {
          if (!linux) return;
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }

        testWidgets('paddings_come_from_theme_settings_$name', (tester) async {
          asLinux();
          api.tideSourceList = [
            src('builtin:xtide', 'XTide', builtin: true, enabled: false),
          ];
          await pumpScreen(tester, density: density);
          final list = tester.widget<ListView>(find.byType(ListView).first);
          expect(list.padding, EdgeInsets.all(sizes.pagePad));
          final notice = tester.widget<Container>(
            find.byKey(const Key('tideNoData')),
          );
          expect(notice.padding, EdgeInsets.all(sizes.noticePad));
          final deco = notice.decoration! as BoxDecoration;
          expect((deco.border! as Border).top.width, sizes.noticeBorder);
          expect(deco.borderRadius, BorderRadius.circular(sizes.noticeRadius));
          for (final w in tester.widgetList<Wrap>(find.byType(Wrap))) {
            expect(w.spacing, sizes.gap);
            expect(w.runSpacing, sizes.gap);
          }
          // Row padding.
          final rowPads = tester
              .widgetList<Padding>(find.byType(Padding))
              .where(
                (p) =>
                    p.padding == EdgeInsets.symmetric(vertical: sizes.rowPadV),
              );
          expect(rowPads, isNotEmpty);
        });

        testWidgets('paddings_come_from_theme_credits_$name', (tester) async {
          asLinux();
          await pumpScreen(
            tester,
            density: density,
            home: TideCreditsScreen(api: api),
          );
          final list = tester.widget<ListView>(
            find.byKey(const Key('tideCredits')),
          );
          expect(list.padding, EdgeInsets.all(sizes.pagePad));
          final paras = tester
              .widgetList<Padding>(find.byType(Padding))
              .where((p) => p.padding == EdgeInsets.only(top: sizes.gap));
          expect(paras, isNotEmpty);
        });
      }
    }

    for (final linux in [false, true]) {
      testWidgets('night_switch_and_icon_colours${linux ? '_on_linux' : ''}', (
        tester,
      ) async {
        if (linux) {
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }
        await pumpScreen(tester, mode: ColourModeDto.night);
        final ctx = tester.element(find.byType(Switch).first);
        final cs = Theme.of(ctx).colorScheme;
        // The colours a Switch takes from the theme.
        for (final c in [
          cs.primary,
          cs.onPrimary,
          cs.outline,
          cs.surfaceContainerHighest,
          cs.onSurface,
          cs.surface,
          cs.error,
        ]) {
          expect(nightOk(c), isTrue, reason: '$c');
        }
        final sw = Theme.of(ctx).switchTheme;
        for (final states in [
          <WidgetState>{},
          {WidgetState.selected},
          {WidgetState.disabled},
        ]) {
          for (final c in [
            sw.thumbColor?.resolve(states),
            sw.trackColor?.resolve(states),
            sw.trackOutlineColor?.resolve(states),
          ]) {
            if (c != null) expect(nightOk(c), isTrue, reason: '$c $states');
          }
        }
        final icons = find.byType(Icon).evaluate();
        expect(icons, isNotEmpty);
        for (final e in icons) {
          final icon = e.widget as Icon;
          final c = icon.color ?? IconTheme.of(e).color;
          expect(c, isNotNull);
          expect(nightOk(c!), isTrue, reason: '$c ${icon.icon}');
        }
      });
    }
  });
}

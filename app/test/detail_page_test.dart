// SPDX-License-Identifier: GPL-3.0-or-later

// Settings › Charts › Detail, in both UI sizes, as Linux and as Android.

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/detail_page.dart';
import 'package:dhruva/settings/settings_summary.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'chart_groups_size_test.dart' show expectTargetsAtLeast, floorFor;
import 'fakes/settings_deps.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

/// An engine that refuses every save.
class RefusingApi extends FakeEngineApi {
  int attempts = 0;

  Never _refuse() {
    attempts++;
    throw const BridgeError(
      kind: BridgeErrorKind.invalidInput,
      message: 'disk full',
    );
  }

  @override
  Future<void> setS52Settings(S52SettingsDto s) async => _refuse();

  @override
  Future<void> setChartDetail(int d) async => _refuse();
}

const _depths = Key('vectorDepthsSwitch');
const _text = Key('vectorTextSwitch');
const _names = Key('vectorNamesSwitch');
const _lights = Key('vectorLightsSwitch');
const _slider = Key('chartDetailSlider');

Key _category(DisplayCategoryDto c) => Key('vectorCategory_${c.name}');

void main() {
  test('detail_line_says_what_is_shown', () {
    expect(
      detailLine(DisplayCategoryDto.base),
      'Least. Buoys and lights are hidden.',
    );
    expect(detailLine(DisplayCategoryDto.standard), 'Standard');
    expect(detailLine(DisplayCategoryDto.other), 'All');
  });

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      final name = '${density.name}_${linux ? 'linux' : 'android'}';

      group(name, () {
        late FakeEngineApi api;

        setUp(() => api = FakeEngineApi());
        tearDown(() => api.close());

        Future<void> pump(
          WidgetTester tester, {
          FakeEngineApi? engine,
          Size view = const Size(800, 1600),
          ColourModeDto mode = ColourModeDto.day,
          double textScale = 1,
        }) async {
          debugDefaultTargetPlatformOverride = linux
              ? TargetPlatform.linux
              : TargetPlatform.android;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          tester.view.physicalSize = view;
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          final e = engine ?? api;
          // A fresh page each time, not the state of the last one.
          await tester.pumpWidget(const SizedBox());
          final watch = AnchorWatch(
            api: e,
            hub: AlarmHub(
              service: FakeAlarmService(),
              player: FakeAlarmPlayer(),
            ),
          )..start();
          addTearDown(watch.dispose);
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(mode, density: density),
              builder: (context, child) => MediaQuery(
                data: MediaQuery.of(context)
                    .copyWith(textScaler: TextScaler.linear(textScale)),
                child: child!,
              ),
              home: DetailPage(
                deps: settingsDeps(api: e, watch: watch),
              ),
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
        }

        Future<void> tapKey(WidgetTester tester, Key k) async {
          await tester.ensureVisible(find.byKey(k));
          await tester.pump();
          await tester.tap(find.byKey(k));
          await tester.pump();
          await tester.pump();
        }

        bool picked(WidgetTester tester, DisplayCategoryDto c) {
          final m = tester.widget<Material>(find.byKey(_category(c)));
          return m.color ==
              Theme.of(tester.element(find.byKey(_text))).colorScheme.primary;
        }

        Switch sw(WidgetTester tester, Key k) =>
            tester.widget<Switch>(find.byKey(k));

        double slider(WidgetTester tester) =>
            tester.widget<Slider>(find.byKey(_slider)).value;

        testWidgets('shows_engine_settings', (tester) async {
          api.s52 = const S52SettingsDto(
            shallowM: 2,
            safetyM: 3,
            deepM: 6,
            category: DisplayCategoryDto.other,
            text: true,
            showNames: true,
          );
          api.detail = 2;
          await pump(tester);
          expect(tester.takeException(), isNull);
          expect(find.byKey(const Key('detailPage')), findsOneWidget);
          expect(picked(tester, DisplayCategoryDto.other), isTrue);
          expect(picked(tester, DisplayCategoryDto.base), isFalse);
          expect(sw(tester, _text).value, isTrue);
          expect(sw(tester, _names).value, isTrue);
          expect(sw(tester, _lights).value, isFalse);
          expect(slider(tester), 2);
          for (final words in [
            'Detail',
            'Show',
            'Least',
            'Standard',
            'All',
            'Everything on the chart. It can look crowded.',
            'Depth numbers',
            'Text',
            'Names and notes on the chart',
            'Buoy names',
            'Light details',
            'Colour and rhythm, like Fl R 4s',
            'Closer charts appear',
            'Later',
            'Sooner',
            'As you zoom in.',
          ]) {
            expect(find.text(words), findsOneWidget, reason: words);
          }
        });

        testWidgets('category_saves_and_least_warns', (tester) async {
          await pump(tester);
          expect(picked(tester, DisplayCategoryDto.standard), isTrue);
          expect(
            find.text('Buoys, lights and the usual chart marks.'),
            findsOneWidget,
          );
          await tapKey(tester, _category(DisplayCategoryDto.base));
          expect(api.s52.category, DisplayCategoryDto.base);
          expect(picked(tester, DisplayCategoryDto.base), isTrue);
          expect(
            find.text('Buoys, beacons and lights are hidden.'),
            findsOneWidget,
          );
          await tapKey(tester, _category(DisplayCategoryDto.other));
          expect(api.s52.category, DisplayCategoryDto.other);
          expect(
            find.text('Buoys, beacons and lights are hidden.'),
            findsNothing,
          );
          expect(api.s52.safetyM, 3);
        });

        testWidgets('depth_numbers_save_and_stay_saved', (tester) async {
          await pump(tester);
          expect(sw(tester, _depths).value, isFalse);
          await tapKey(tester, _depths);
          expect(api.s52.showSoundings, isTrue);
          expect(sw(tester, _depths).value, isTrue);
          // No other save drops it.
          await tapKey(tester, _names);
          await tapKey(tester, _lights);
          await tapKey(tester, _text);
          await tapKey(tester, _category(DisplayCategoryDto.base));
          expect(api.s52.showSoundings, isTrue);
          await tapKey(tester, _depths);
          expect(api.s52.showSoundings, isFalse);
        });

        testWidgets('depth_numbers_sit_under_the_explanation', (tester) async {
          await pump(tester);
          double top(Finder f) => tester.getTopLeft(f).dy;
          final words = top(
            find.text('Buoys, lights and the usual chart marks.'),
          );
          final numbers = top(find.text('Depth numbers'));
          expect(numbers, greaterThan(words));
          expect(numbers, lessThan(top(find.text('Text'))));
        });

        testWidgets('depth_numbers_are_always_on_at_all', (tester) async {
          await pump(tester);
          await tapKey(tester, _category(DisplayCategoryDto.other));
          expect(sw(tester, _depths).value, isTrue);
          expect(sw(tester, _depths).onChanged, isNull);
          await tester.tap(find.text('Depth numbers'));
          await tester.pump();
          expect(api.s52.showSoundings, isFalse);
          await tapKey(tester, _category(DisplayCategoryDto.standard));
          expect(sw(tester, _depths).value, isFalse);
          expect(sw(tester, _depths).onChanged, isNotNull);
        });

        testWidgets('names_and_lights_save_at_once', (tester) async {
          await pump(tester);
          expect(sw(tester, _names).value, isFalse);
          expect(sw(tester, _lights).value, isFalse);
          await tapKey(tester, _names);
          await tapKey(tester, _lights);
          expect(api.s52.showNames, isTrue);
          expect(api.s52.showLightDescriptions, isTrue);
          // The row's label toggles it too.
          await tester.tap(find.text('Buoy names'));
          await tester.pump();
          expect(api.s52.showNames, isFalse);
          expect(api.s52.text, isTrue);
          expect(api.s52.category, DisplayCategoryDto.standard);
          expect(api.s52.safetyM, 3);
        });

        testWidgets('text_off_turns_names_and_lights_off_for_now', (
          tester,
        ) async {
          await pump(tester);
          await tapKey(tester, _names);
          await tapKey(tester, _text);
          expect(api.s52.text, isFalse);
          for (final k in [_names, _lights]) {
            expect(sw(tester, k).value, isFalse, reason: '$k');
            expect(sw(tester, k).onChanged, isNull, reason: '$k');
          }
          await tester.tap(find.text('Light details'));
          await tester.pump();
          expect(api.s52.showLightDescriptions, isFalse);
          await tapKey(tester, _text);
          // As they were.
          expect(sw(tester, _names).value, isTrue);
          expect(sw(tester, _lights).value, isFalse);
          expect(api.s52.showNames, isTrue);
        });

        testWidgets('changes_apply_but_keep_the_restore_error', (tester) async {
          api.s52RestoreErrorText = 'stored S-52 settings are unreadable';
          await pump(tester);
          await tapKey(tester, _category(DisplayCategoryDto.other));
          await tapKey(tester, _names);
          await tapKey(tester, _lights);
          await tapKey(tester, _text);
          expect(api.s52.category, DisplayCategoryDto.other);
          expect(api.s52.text, isFalse);
          expect(api.s52.showNames, isTrue);
          // Only saved depths confirm the depths.
          expect(api.s52RestoreErrorText, isNotNull);
        });

        testWidgets('a_refused_change_says_why_and_keeps_what_is_in_force', (
          tester,
        ) async {
          final refusing = RefusingApi();
          addTearDown(refusing.close);
          await pump(tester, engine: refusing);
          await tapKey(tester, _names);
          expect(refusing.attempts, 1);
          expect(find.text('disk full'), findsOneWidget);
          expect(sw(tester, _names).value, isFalse);
          await tapKey(tester, _category(DisplayCategoryDto.base));
          expect(picked(tester, DisplayCategoryDto.standard), isTrue);
        });

        testWidgets('the_slider_saves_from_later_to_sooner', (tester) async {
          await pump(tester);
          final f = find.byKey(_slider);
          await tester.drag(f, const Offset(1000, 0));
          await tester.pump();
          expect(api.detail, 5);
          await tester.drag(f, const Offset(-1000, 0));
          await tester.pump();
          expect(api.detail, -5);
          expect(slider(tester), -5);
        });

        testWidgets('a_refused_detail_goes_back', (tester) async {
          final refusing = RefusingApi()..detail = 1;
          addTearDown(refusing.close);
          await pump(tester, engine: refusing);
          await tester.drag(find.byKey(_slider), const Offset(1000, 0));
          await tester.pump();
          await tester.pump();
          expect(find.byKey(const Key('detailError')), findsOneWidget);
          expect(find.text('disk full'), findsOneWidget);
          expect(slider(tester), 1);
        });

        testWidgets('a_change_elsewhere_shows', (tester) async {
          await pump(tester);
          api.setS52Settings(
            const S52SettingsDto(
              shallowM: 2,
              safetyM: 3,
              deepM: 6,
              category: DisplayCategoryDto.base,
              text: false,
            ),
          );
          api.setChartDetail(-3);
          await tester.pump();
          await tester.pump();
          expect(picked(tester, DisplayCategoryDto.base), isTrue);
          expect(sw(tester, _text).value, isFalse);
          expect(slider(tester), -3);
        });

        testWidgets('targets_and_large_text', (tester) async {
          for (final (view, scale) in const [
            (Size(800, 1600), 1.0),
            (Size(360, 640), 1.0),
            (Size(360, 640), 2.0),
          ]) {
            api.s52 = const S52SettingsDto(
              shallowM: 2,
              safetyM: 3,
              deepM: 6,
              category: DisplayCategoryDto.base,
              text: true,
            );
            await pump(tester, view: view, textScale: scale);
            expect(tester.takeException(), isNull, reason: '$view $scale');
            expectTargetsAtLeast(tester, floorFor(density), 'detail $view');
            final sizes = DhruvaSizes.of(tester.element(find.byKey(_text)));
            for (final c in DisplayCategoryDto.values) {
              expect(
                tester.getSize(find.byKey(_category(c))).height,
                greaterThanOrEqualTo(sizes.button),
              );
            }
            expect(tester.getSize(find.byKey(_slider)).height, sizes.button);
            for (final k in [_depths, _text, _names, _lights]) {
              await tester.ensureVisible(find.byKey(k));
              await tester.pump();
              final row = find
                  .ancestor(of: find.byKey(k), matching: find.byType(InkWell))
                  .first;
              expect(
                tester.getSize(row).height,
                greaterThanOrEqualTo(sizes.button),
              );
              expect(
                tester.getRect(find.byKey(k)).right,
                lessThanOrEqualTo(view.width),
              );
            }
          }
        });

        testWidgets('night_has_no_white', (tester) async {
          const white = Color(0xFFFFFFFF);
          final refusing = RefusingApi();
          addTearDown(refusing.close);
          refusing.s52 = const S52SettingsDto(
            shallowM: 2,
            safetyM: 3,
            deepM: 6,
            category: DisplayCategoryDto.base,
            text: true,
          );
          await pump(tester, engine: refusing, mode: ColourModeDto.night);
          await tapKey(tester, _names);
          final root = find.byKey(const Key('detailPage'));
          for (final t in tester.widgetList<RichText>(
            find.descendant(of: root, matching: find.byType(RichText)),
          )) {
            expect(t.text.style?.color, isNot(white), reason: '${t.text}');
          }
          for (final e
              in find
                  .descendant(of: root, matching: find.byType(Icon))
                  .evaluate()) {
            final icon = e.widget as Icon;
            expect(icon.color ?? IconTheme.of(e).color, isNot(white));
          }
        });
      });
    }
  }
}

// SPDX-License-Identifier: GPL-3.0-or-later

// The "Vector charts" section of Settings, in both UI sizes, as Linux and
// as Android.

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/settings/vector_settings_section.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'chart_groups_size_test.dart' show expectTargetsAtLeast, floorFor;

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'helpers/open_settings_row.dart';

/// An engine that refuses every save, as a value over 1000 m would.
class RefusingApi extends FakeEngineApi {
  int attempts = 0;

  @override
  Future<void> setS52Settings(S52SettingsDto s) async {
    attempts++;
    throw const BridgeError(
      kind: BridgeErrorKind.invalidInput,
      message: 'depth over 1000 m',
    );
  }

  @override
  Future<void> saveS52Depths(S52SettingsDto s) => setS52Settings(s);
}

/// Counts the depth saves.
class CountingApi extends FakeEngineApi {
  int depthSaves = 0;

  @override
  Future<void> saveS52Depths(S52SettingsDto s) {
    depthSaves++;
    return super.saveS52Depths(s);
  }
}

const _shallow = Key('vectorShallowField');
const _safety = Key('vectorSafetyField');
const _deep = Key('vectorDeepField');
const _save = Key('vectorSaveButton');
const _error = Key('vectorError');
const _names = Key('vectorNamesSwitch');
const _lights = Key('vectorLightsSwitch');

void main() {
  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      final name = '${density.name}_${linux ? 'linux' : 'android'}';

      group(name, () {
        late FakeEngineApi api;

        setUp(() {
          api = FakeEngineApi();
        });
        tearDown(() => api.close());

        Future<void> pumpSection(
          WidgetTester tester, {
          EngineApi? engine,
          Size view = const Size(800, 1600),
          ColourModeDto mode = ColourModeDto.day,
        }) async {
          debugDefaultTargetPlatformOverride = linux
              ? TargetPlatform.linux
              : TargetPlatform.android;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          tester.view.physicalSize = view;
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(mode, density: density),
              home: Scaffold(
                body: SingleChildScrollView(
                  padding: const EdgeInsets.all(24),
                  child: VectorSettingsSection(api: engine ?? api),
                ),
              ),
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
        }

        String text(WidgetTester tester, Key k) => tester
            .widget<TextField>(
              find.descendant(
                of: find.byKey(k),
                matching: find.byType(TextField),
              ),
            )
            .controller!
            .text;

        /// Leaves the box being edited: the depth saves.
        Future<void> leaveBox(WidgetTester tester) async {
          FocusManager.instance.primaryFocus?.unfocus();
          await tester.pump();
          await tester.pump();
        }

        /// Whether the category [c] is the filled part of the choice.
        bool picked(WidgetTester tester, String c) {
          final m = tester.widget<Material>(
            find.byKey(Key('vectorCategory_$c')),
          );
          return m.color ==
              Theme.of(tester.element(find.byKey(_safety))).colorScheme.primary;
        }

        Future<void> type(WidgetTester tester, Key k, String v) async {
          await tester.enterText(find.byKey(k), v);
          await tester.pump();
        }

        Future<void> tapKey(WidgetTester tester, Key k) async {
          await tester.tap(find.byKey(k));
          await tester.pump();
        }

        testWidgets('shows_engine_settings', (tester) async {
          api.s52 = const S52SettingsDto(
            shallowM: 1.5,
            safetyM: 4,
            deepM: 12.25,
            category: DisplayCategoryDto.other,
            text: false,
            showNames: true,
          );
          await pumpSection(tester);
          expect(tester.takeException(), isNull);
          expect(tester.widget<Switch>(find.byKey(_names)).value, isTrue);
          expect(tester.widget<Switch>(find.byKey(_lights)).value, isFalse);
          expect(text(tester, _shallow), '1.5');
          expect(text(tester, _safety), '4');
          expect(text(tester, _deep), '12.25');
          expect(
            tester
                .widget<Switch>(find.byKey(const Key('vectorTextSwitch')))
                .value,
            isFalse,
          );
          // The current category is the filled button.
          expect(picked(tester, 'other'), isTrue);
          expect(picked(tester, 'base'), isFalse);
        });

        testWidgets('restore_error_notice_shows_until_saved', (tester) async {
          api.s52RestoreErrorText = 'stored S-52 settings are unreadable';
          for (final view in const [Size(800, 1600), Size(360, 640)]) {
            await pumpSection(tester, view: view);
            expect(tester.takeException(), isNull, reason: '$view');
            final notice = find.byKey(const Key('s52RestoreNotice'));
            expect(notice, findsOneWidget);
            expect(find.text(s52RestoreNotice), findsOneWidget);
            // Whole, inside the view.
            final r = tester.getRect(notice);
            expect(r.right, lessThanOrEqualTo(view.width));
            expect(r.height, greaterThan(0));
          }
          // Touching a depth and leaving (even as it is) confirms the
          // defaults and clears it.
          await type(tester, _safety, '3');
          await leaveBox(tester);
          expect(api.s52RestoreErrorText, isNull);
          expect(find.byKey(const Key('s52RestoreNotice')), findsNothing);
        });

        testWidgets('restore_error_survives_category_change', (tester) async {
          api.s52RestoreErrorText = 'stored S-52 settings are unreadable';
          await pumpSection(tester);
          final notice = find.byKey(const Key('s52RestoreNotice'));
          expect(notice, findsOneWidget);
          // Category and text saves send the engine's (default) depths:
          // they do not confirm them.
          await tapKey(tester, const Key('vectorCategory_other'));
          expect(api.s52.category, DisplayCategoryDto.other);
          await tapKey(tester, const Key('vectorTextSwitch'));
          expect(api.s52.text, isFalse);
          expect(api.s52RestoreErrorText, isNotNull);
          expect(notice, findsOneWidget);
          // Leaving a depth box, even unchanged, confirms the depths.
          await type(tester, _safety, '3');
          await leaveBox(tester);
          expect(api.s52RestoreErrorText, isNull);
          expect(notice, findsNothing);
        });

        testWidgets('no_notice_without_restore_error', (tester) async {
          await pumpSection(tester);
          expect(find.byKey(const Key('s52RestoreNotice')), findsNothing);
        });

        testWidgets('names_and_lights_are_off_by_default', (tester) async {
          await pumpSection(tester);
          expect(find.text('Buoy and beacon names'), findsOneWidget);
          expect(find.text('Light descriptions'), findsOneWidget);
          expect(tester.widget<Switch>(find.byKey(_names)).value, isFalse);
          expect(tester.widget<Switch>(find.byKey(_lights)).value, isFalse);
        });

        testWidgets('names_and_lights_switches_save_at_once', (tester) async {
          await pumpSection(tester);
          await tapKey(tester, _names);
          expect(api.s52.showNames, isTrue);
          expect(api.s52.showLightDescriptions, isFalse);
          await tapKey(tester, _lights);
          expect(api.s52.showNames, isTrue);
          expect(api.s52.showLightDescriptions, isTrue);
          expect(tester.widget<Switch>(find.byKey(_names)).value, isTrue);
          expect(tester.widget<Switch>(find.byKey(_lights)).value, isTrue);
          // The row's label toggles it too.
          await tester.tap(find.text('Buoy and beacon names'));
          await tester.pump();
          expect(api.s52.showNames, isFalse);
          // Nothing else changed.
          expect(api.s52.text, isTrue);
          expect(api.s52.category, DisplayCategoryDto.standard);
          expect(api.s52.safetyM, 3);
        });

        testWidgets('other_saves_keep_names_and_lights', (tester) async {
          api.s52 = const S52SettingsDto(
            shallowM: 2,
            safetyM: 3,
            deepM: 6,
            category: DisplayCategoryDto.standard,
            text: true,
            showNames: true,
            showLightDescriptions: true,
          );
          await pumpSection(tester);
          await type(tester, _safety, '4');
          await leaveBox(tester);
          await tapKey(tester, const Key('vectorCategory_other'));
          await tapKey(tester, const Key('vectorTextSwitch'));
          expect(api.s52.safetyM, 4);
          expect(api.s52.showNames, isTrue);
          expect(api.s52.showLightDescriptions, isTrue);
        });

        testWidgets('names_and_lights_apply_but_keep_restore_error', (
          tester,
        ) async {
          api.s52RestoreErrorText = 'stored S-52 settings are unreadable';
          await pumpSection(tester);
          final notice = find.byKey(const Key('s52RestoreNotice'));
          await tapKey(tester, _names);
          await tapKey(tester, _lights);
          // Applied, but not stored: the error stays until depths are saved.
          expect(api.s52.showNames, isTrue);
          expect(api.s52.showLightDescriptions, isTrue);
          expect(api.s52RestoreErrorText, isNotNull);
          expect(notice, findsOneWidget);
        });

        testWidgets('names_and_lights_refused_shows_error', (tester) async {
          final refusing = RefusingApi();
          addTearDown(refusing.close);
          await pumpSection(tester, engine: refusing);
          await tapKey(tester, _names);
          expect(refusing.attempts, 1);
          expect(find.text('depth over 1000 m'), findsOneWidget);
          expect(tester.widget<Switch>(find.byKey(_names)).value, isFalse);
        });

        testWidgets('changing_safety_depth_saves', (tester) async {
          await pumpSection(tester);
          await type(tester, _safety, '5.5');
          await leaveBox(tester);
          expect(api.s52.safetyM, 5.5);
          expect(api.s52.shallowM, 2);
          expect(api.s52.deepM, 6);
          expect(find.byKey(_error), findsNothing);
        });

        testWidgets('wrong_order_is_refused', (tester) async {
          await pumpSection(tester);
          const before = S52SettingsDto(
            shallowM: 2,
            safetyM: 3,
            deepM: 6,
            category: DisplayCategoryDto.standard,
            text: true,
          );
          await type(tester, _safety, '8');
          await leaveBox(tester);
          expect(api.s52, before);
          expect(
            find.text('Safety must be between shallow and deep'),
            findsOneWidget,
          );
          // Typed values stay.
          expect(text(tester, _safety), '8');

          // A word is not a number.
          await type(tester, _safety, 'NaN');
          await leaveBox(tester);
          expect(api.s52, before);
          expect(find.text(depthNumberError), findsOneWidget);
          expect(
            find.text('Safety must be between shallow and deep'),
            findsNothing,
          );
        });

        testWidgets('comma_decimal_accepted', (tester) async {
          await pumpSection(tester);
          await type(tester, _shallow, '1,5');
          await leaveBox(tester);
          await type(tester, _safety, '2,75');
          await leaveBox(tester);
          expect(api.s52.shallowM, 1.5);
          expect(api.s52.safetyM, 2.75);
          expect(find.byKey(_error), findsNothing);
        });

        testWidgets('engine_error_is_shown_and_nothing_saved', (tester) async {
          final refusing = RefusingApi();
          addTearDown(refusing.close);
          await pumpSection(tester, engine: refusing);
          await type(tester, _deep, '2000');
          await leaveBox(tester);
          expect(refusing.attempts, 1);
          // The deep box says why.
          expect(find.text('depth over 1000 m'), findsOneWidget);
          expect(refusing.s52.deepM, 6);
          // The typed value stays for the user to fix.
          expect(text(tester, _deep), '2000');
          expect(tester.takeException(), isNull);

          // A category change that the engine refuses is shown too.
          await tapKey(tester, const Key('vectorCategory_base'));
          expect(refusing.attempts, 2);
          expect(find.byKey(_error), findsOneWidget);
        });

        testWidgets('category_choice_saves', (tester) async {
          await pumpSection(tester);
          await tapKey(tester, const Key('vectorCategory_base'));
          expect(api.s52.category, DisplayCategoryDto.base);
          await tapKey(tester, const Key('vectorCategory_other'));
          expect(api.s52.category, DisplayCategoryDto.other);
          await tapKey(tester, const Key('vectorTextSwitch'));
          expect(api.s52.text, isFalse);
          // Depths were not touched.
          expect(api.s52.safetyM, 3);
        });

        testWidgets('category_change_does_not_undo_a_depth', (tester) async {
          await pumpSection(tester);
          await type(tester, _safety, '5');
          // Typing alone saves nothing.
          expect(api.s52.safetyM, 3);
          await tapKey(tester, const Key('vectorCategory_base'));
          await leaveBox(tester);
          await tester.pump();
          // Both stay, whichever came first.
          expect(api.s52.category, DisplayCategoryDto.base);
          expect(api.s52.safetyM, 5);
        });

        testWidgets('saving_shows_the_tick', (tester) async {
          await pumpSection(tester);
          await type(tester, _safety, '5');
          await leaveBox(tester);
          expect(find.text('Saved'), findsOneWidget);
          await tester.pump(const Duration(seconds: 3));
          expect(find.text('Saved'), findsNothing);
        });

        testWidgets('fields_refresh_when_settings_change_elsewhere', (
          tester,
        ) async {
          await pumpSection(tester);
          api.setS52Settings(
            const S52SettingsDto(
              shallowM: 1,
              safetyM: 2.5,
              deepM: 20,
              category: DisplayCategoryDto.base,
              text: true,
            ),
          );
          await tester.pump();
          await tester.pump();
          expect(text(tester, _shallow), '1');
          expect(text(tester, _safety), '2.5');
          expect(text(tester, _deep), '20');
          expect(picked(tester, 'base'), isTrue);
        });

        testWidgets('typed_depths_survive_outside_change', (tester) async {
          await pumpSection(tester);
          await type(tester, _safety, '4.5');
          api.setS52Settings(
            const S52SettingsDto(
              shallowM: 1,
              safetyM: 2.5,
              deepM: 20,
              category: DisplayCategoryDto.base,
              text: true,
            ),
          );
          await tester.pump();
          await tester.pump();
          // The box being typed in keeps its text; the others follow.
          expect(text(tester, _safety), '4.5');
          expect(text(tester, _shallow), '1');
          expect(picked(tester, 'base'), isTrue);
        });

        testWidgets('editing_clears_the_error', (tester) async {
          await pumpSection(tester);
          await type(tester, _safety, '8');
          await leaveBox(tester);
          expect(
            find.text('Safety must be between shallow and deep'),
            findsOneWidget,
          );
          await type(tester, _safety, '5');
          expect(
            find.text('Safety must be between shallow and deep'),
            findsNothing,
          );
        });

        testWidgets('selected_category_is_marked', (tester) async {
          await pumpSection(tester);
          expect(picked(tester, 'standard'), isTrue);
          expect(picked(tester, 'base'), isFalse);
          expect(picked(tester, 'other'), isFalse);
        });

        testWidgets('safety_deeper_than_deep_is_refused', (tester) async {
          await pumpSection(tester);
          await type(tester, _safety, '8');
          await leaveBox(tester);
          expect(api.s52.safetyM, 3);
          expect(
            find.text('Safety must be between shallow and deep'),
            findsOneWidget,
          );
          await type(tester, _safety, '3');
          await leaveBox(tester);
          await type(tester, _shallow, '4');
          await leaveBox(tester);
          expect(api.s52.shallowM, 2);
          expect(
            find.text("Shallow can't be deeper than safety"),
            findsOneWidget,
          );
          await type(tester, _shallow, '2');
          await leaveBox(tester);
          await type(tester, _deep, '1');
          await leaveBox(tester);
          expect(api.s52.deepM, 6);
          expect(
            find.text("Deep can't be shallower than safety"),
            findsOneWidget,
          );
        });

        testWidgets('depths_typed_left_to_right_save_as_a_set', (tester) async {
          final counting = CountingApi();
          addTearDown(counting.close);
          counting.s52 = const S52SettingsDto(
            shallowM: 2,
            safetyM: 5,
            deepM: 10,
            category: DisplayCategoryDto.standard,
            text: true,
          );
          await pumpSection(tester, engine: counting);
          for (final (k, v) in [
            (_shallow, '10'),
            (_safety, '20'),
            (_deep, '30'),
          ]) {
            await type(tester, k, v);
            await leaveBox(tester);
          }
          expect(counting.s52.shallowM, 10);
          expect(counting.s52.safetyM, 20);
          expect(counting.s52.deepM, 30);
          expect(counting.depthSaves, 1);
          expect(find.textContaining("can't be"), findsNothing);
          expect(find.textContaining('must be between'), findsNothing);
          expect(text(tester, _shallow), '10');
          expect(text(tester, _safety), '20');
        });

        testWidgets('an_invalid_set_saves_nothing', (tester) async {
          final counting = CountingApi();
          addTearDown(counting.close);
          await pumpSection(tester, engine: counting);
          await type(tester, _safety, '40');
          await type(tester, _deep, '30');
          await leaveBox(tester);
          expect(counting.depthSaves, 0);
          expect(counting.s52.shallowM, 2);
          expect(counting.s52.safetyM, 3);
          expect(counting.s52.deepM, 6);
          expect(
            find.text('Safety must be between shallow and deep'),
            findsWidgets,
          );
        });

        testWidgets('set_save_keeps_error_on_a_box_with_bad_text', (
          tester,
        ) async {
          await pumpSection(tester);
          await type(tester, _safety, 'abc');
          await leaveBox(tester);
          expect(find.text(depthNumberError), findsOneWidget);
          // Another box saves the set (shallow 1 is in order: 1 <= 3 <= 6).
          await type(tester, _shallow, '1');
          await leaveBox(tester);
          expect(api.s52.shallowM, 1);
          // The box still shows "abc", so its error stays.
          expect(text(tester, _safety), 'abc');
          expect(find.text(depthNumberError), findsOneWidget);
        });

        testWidgets('no_save_button', (tester) async {
          await pumpSection(tester);
          expect(find.byKey(_save), findsNothing);
          expect(find.text('Save depths'), findsNothing);
          expect(find.text('Not saved'), findsNothing);
          await type(tester, _safety, '5');
          expect(find.text('Not saved'), findsNothing);
          expect(find.textContaining('Shallow ≤'), findsNothing);
        });

        testWidgets('leaving_with_bad_depth_keeps_old_and_says_so', (
          tester,
        ) async {
          await pumpSection(tester);
          await type(tester, _safety, '8');
          // Leave the page with the bad value still in the box.
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(ColourModeDto.day, density: density),
              home: const Scaffold(body: SizedBox()),
            ),
          );
          await tester.pump();
          expect(api.s52.safetyM, 3);
          expect(
            find.text('Not saved: Safety must be between shallow and deep'),
            findsOneWidget,
          );
        });

        testWidgets('two_depths_changed_before_leaving_both_stay', (
          tester,
        ) async {
          await pumpSection(tester);
          await type(tester, _shallow, '1');
          await type(tester, _deep, '9');
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(ColourModeDto.day, density: density),
              home: const Scaffold(body: SizedBox()),
            ),
          );
          await tester.pump();
          expect(api.s52.shallowM, 1);
          expect(api.s52.deepM, 9);
          expect(api.s52.safetyM, 3);
        });

        testWidgets('targets_at_least_40px', (tester) async {
          for (final view in const [Size(800, 1600), Size(360, 640)]) {
            await pumpSection(tester, view: view);
            expect(tester.takeException(), isNull, reason: '$view');
            expectTargetsAtLeast(tester, floorFor(density), 'vector $view');
            final sizes = DhruvaSizes.of(tester.element(find.byKey(_safety)));
            expect(
              tester
                  .getSize(find.byKey(const Key('vectorCategory_base')))
                  .height,
              sizes.button,
            );
            expect(
              tester.getSize(find.byKey(_safety)).height,
              greaterThanOrEqualTo(40),
            );
            for (final k in [_names, _lights]) {
              await tester.ensureVisible(find.byKey(k));
              await tester.pump();
              final r = tester.getRect(find.byKey(k));
              expect(
                r.height,
                greaterThanOrEqualTo(sizes.button),
                reason: '$k',
              );
              expect(r.width, greaterThanOrEqualTo(sizes.button), reason: '$k');
              expect(r.right, lessThanOrEqualTo(view.width), reason: '$k');
            }
          }
        });

        testWidgets('night_has_no_white', (tester) async {
          const white = Color(0xFFFFFFFF);
          final refusing = RefusingApi();
          addTearDown(refusing.close);
          await pumpSection(
            tester,
            engine: refusing,
            mode: ColourModeDto.night,
          );
          await type(tester, _deep, '2000');
          await leaveBox(tester);
          await tapKey(tester, const Key('vectorCategory_base'));
          expect(find.byKey(_error), findsOneWidget);
          await type(tester, _safety, '99');
          await leaveBox(tester);
          final root = find.byType(VectorSettingsSection);
          for (final t in tester.widgetList<RichText>(
            find.descendant(of: root, matching: find.byType(RichText)),
          )) {
            expect(t.text.style?.color, isNot(white), reason: '${t.text}');
          }
          for (final e
              in find
                  .descendant(of: root, matching: find.byType(EditableText))
                  .evaluate()) {
            expect((e.widget as EditableText).style.color, isNot(white));
          }
          for (final e
              in find
                  .descendant(of: root, matching: find.byType(Icon))
                  .evaluate()) {
            final icon = e.widget as Icon;
            expect(icon.color ?? IconTheme.of(e).color, isNot(white));
          }
          final bg = tester
              .widget<Scaffold>(find.byType(Scaffold))
              .backgroundColor;
          expect(bg, isNot(white));
        });
      });
    }
  }

  testWidgets('settings_screen_has_the_section', (tester) async {
    final api = FakeEngineApi();
    addTearDown(api.close);
    final watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
    )..start();
    addTearDown(watch.dispose);
    tester.view.physicalSize = const Size(800, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: SettingsScreen(
          api: api,
          watch: watch,
          mode: ValueNotifier(ColourModeDto.day),
          size: ValueNotifier(UiSize.auto),
          onSizeChanged: (_) {},
          mapCentre: () => const LatLng(10, 70),
          platform: FakeSettingsPlatform(),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await openSettingsRow(tester, 'charts');
    await tester.scrollUntilVisible(
      find.byKey(const Key('vectorChartsButton')),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.tap(find.byKey(const Key('vectorChartsButton')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('vectorChartsPage')), findsOneWidget);
    await tester.scrollUntilVisible(
      find.byKey(_safety),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('Vector charts'), findsWidgets);
    expect(find.byType(VectorSettingsSection), findsOneWidget);
  });
}

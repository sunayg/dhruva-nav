// SPDX-License-Identifier: GPL-3.0-or-later

// Chart settings over the map, in both UI sizes, as Linux and as Android.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/sidebar.dart';
import 'package:dhruva/map/chart_look_panel.dart';
import 'package:dhruva/mob/mob_button.dart';
import 'package:dhruva/settings/s52_settings_store.dart';
import 'package:dhruva/settings/settings_summary.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'helpers/tap_targets.dart' show expectTargetsAtLeast, floorFor;

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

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

/// Holds each depth save until [release], and counts how many run at once.
class SlowApi extends FakeEngineApi {
  final _held = <Completer<void>>[];
  int running = 0;
  int mostRunning = 0;
  bool refuse = false;

  @override
  Future<void> saveS52Depths(S52SettingsDto s) async {
    running++;
    if (running > mostRunning) mostRunning = running;
    final gate = Completer<void>();
    _held.add(gate);
    await gate.future;
    running--;
    if (refuse) {
      throw const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'disk full',
      );
    }
    await super.saveS52Depths(s);
  }

  Future<void> release(WidgetTester tester) async {
    while (_held.isNotEmpty) {
      _held.removeAt(0).complete();
      await tester.pump();
      await tester.pump();
    }
  }
}

const _shallow = Key('depthShallowField');
const _safety = Key('depthSafetyField');
const _deep = Key('depthDeepField');
const _error = Key('depthError');
const _notice = Key('s52RestoreNotice');

Key _minus(String d) => Key('depth${d}Minus');
Key _plus(String d) => Key('depth${d}Plus');

const _start = S52SettingsDto(
  shallowM: 2,
  safetyM: 3,
  deepM: 6,
  category: DisplayCategoryDto.standard,
  text: true,
);

S52SettingsDto _depths(double shallow, double safety, double deep) =>
    S52SettingsDto(
      shallowM: shallow,
      safetyM: safety,
      deepM: deep,
      category: DisplayCategoryDto.standard,
      text: true,
    );

/// An engine that refuses every save.
class NoSaveApi extends FakeEngineApi {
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

const _numbers = Key('vectorDepthsSwitch');
const _text = Key('vectorTextSwitch');
const _names = Key('vectorNamesSwitch');
const _lights = Key('vectorLightsSwitch');
const _slider = Key('chartDetailSlider');

Key _category(DisplayCategoryDto c) => Key('vectorCategory_${c.name}');

const _view = Size(800, 1600);

MapCamera _camera() => MapCamera(
  crs: const Epsg3857(),
  center: const LatLng(10, 70),
  zoom: 10,
  rotation: 0,
  nonRotatedSize: const Size(1, 1),
  bounds: LatLngBounds(const LatLng(9, 69), const LatLng(11, 71)),
);

void _setUp(WidgetTester tester, bool linux, Size view) {
  debugDefaultTargetPlatformOverride = linux
      ? TargetPlatform.linux
      : TargetPlatform.android;
  addTearDown(() => debugDefaultTargetPlatformOverride = null);
  tester.view.physicalSize = view;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
}

/// The panel alone.
Future<void> pumpPanel(
  WidgetTester tester,
  FakeEngineApi api, {
  bool linux = false,
  UiDensity density = UiDensity.comfortable,
  Size view = _view,
  ColourModeDto mode = ColourModeDto.day,
  double textScale = 1,
}) async {
  _setUp(tester, linux, view);
  // A fresh panel each time, not the state of the last one.
  await tester.pumpWidget(const SizedBox());
  final camera = ValueNotifier(_camera());
  addTearDown(camera.dispose);
  await tester.pumpWidget(
    MaterialApp(
      theme: DhruvaTheme.of(mode, density: density),
      builder: (context, child) => MediaQuery(
        data: MediaQuery.of(context)
            .copyWith(textScaler: TextScaler.linear(textScale)),
        child: child!,
      ),
      home: Scaffold(
        body: ChartLookPanel(
          api: api,
          camera: camera,
          onBack: () {},
          onClose: () {},
        ),
      ),
    ),
  );
  await tester.pump(const Duration(milliseconds: 100));
}

ChartHereDto _here(
  String path,
  ChartKindDto kind, {
  ChartHereStateDto state = ChartHereStateDto.on_,
}) => ChartHereDto(
  folder: '/c/Harbour pictures',
  folderName: 'Harbour pictures',
  folderTotal: 1,
  state: state,
  onTop: false,
  info: ChartInfoDto(
    path: path,
    name: path,
    kind: kind,
    south: 9,
    west: 69,
    north: 11,
    east: 71,
    scale: 25000,
  ),
);

void main() {
  test('the_settings_line', () {
    expect(
      chartLookLine(_start),
      'Standard detail · Safety\u00a0depth\u00a03\u00a0m',
    );
    expect(
      chartLookLine(_depths(1, 2.75, 6)),
      'Standard detail · Safety\u00a0depth\u00a02.75\u00a0m',
    );
  });

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      final name = '${density.name}_${linux ? 'linux' : 'android'}';

      group('depths_$name', () {
        late FakeEngineApi api;

        setUp(() => api = FakeEngineApi());
        tearDown(() => api.close());

        Future<void> pump(
          WidgetTester tester, {
          FakeEngineApi? engine,
          Size view = const Size(800, 1600),
          ColourModeDto mode = ColourModeDto.day,
          double textScale = 1,
        }) => pumpPanel(
          tester,
          engine ?? api,
          linux: linux,
          density: density,
          view: view,
          mode: mode,
          textScale: textScale,
        );

        /// Takes the page down, as Back does.
        Future<void> leave(WidgetTester tester) async {
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(ColourModeDto.day, density: density),
              home: const Scaffold(body: SizedBox()),
            ),
          );
          await tester.pump();
          await tester.pump();
        }

        String text(WidgetTester tester, Key k) =>
            tester.widget<TextField>(find.byKey(k)).controller!.text;

        Future<void> leaveBox(WidgetTester tester) async {
          FocusManager.instance.primaryFocus?.unfocus();
          await tester.pump();
          await tester.pump();
        }

        Future<void> type(WidgetTester tester, Key k, String v) async {
          await tester.ensureVisible(find.byKey(k));
          await tester.enterText(find.byKey(k), v);
          await tester.pump();
        }

        Future<void> tapKey(WidgetTester tester, Key k) async {
          await tester.ensureVisible(find.byKey(k));
          await tester.pump();
          await tester.tap(find.byKey(k));
          await tester.pump();
          await tester.pump();
        }

        String errorShown(WidgetTester tester) =>
            tester.widget<Text>(find.byKey(_error)).data!;

        testWidgets('shows_the_depths_in_force', (tester) async {
          api.s52 = _depths(1.5, 4, 12.25);
          await pump(tester);
          expect(tester.takeException(), isNull);
          expect(text(tester, _shallow), '1.5');
          expect(text(tester, _safety), '4');
          expect(text(tester, _deep), '12.25');
          for (final words in [
            'Depths',
            "Your draught plus a margin. The bold line sits at the chart's "
                'next deeper depth line.',
            'The water right by the shore.',
            'Open water, from this depth on.',
          ]) {
            expect(find.text(words), findsOneWidget, reason: words);
          }
          expect(find.byKey(_notice), findsNothing);
          expect(find.byKey(_error), findsNothing);
          expect(find.textContaining('Save'), findsNothing);
        });

        testWidgets('restore_notice_until_depths_are_confirmed_unchanged', (
          tester,
        ) async {
          for (final view in const [Size(800, 1600), Size(360, 640)]) {
            api.s52RestoreErrorText = 'stored S-52 settings are unreadable';
            await pump(tester, view: view);
            expect(tester.takeException(), isNull, reason: '$view');
            expect(
              find.text(
                'Your saved depths could not be read. These are the defaults. '
                'Check all three.',
              ),
              findsOneWidget,
            );
            final r = tester.getRect(find.byKey(_notice));
            expect(r.right, lessThanOrEqualTo(view.width));
            // Touching a depth and leaving it as it is confirms them.
            await type(tester, _safety, '3');
            await leaveBox(tester);
            expect(api.s52RestoreErrorText, isNull);
            expect(find.byKey(_notice), findsNothing);
          }
        });

        testWidgets('a_step_clears_the_restore_notice', (tester) async {
          api.s52RestoreErrorText = 'stored S-52 settings are unreadable';
          await pump(tester);
          await tapKey(tester, _plus('Deep'));
          expect(api.s52RestoreErrorText, isNull);
          expect(find.byKey(_notice), findsNothing);
        });

        testWidgets('steps_are_half_below_ten_and_one_from_ten', (
          tester,
        ) async {
          api.s52 = _depths(2, 2.75, 9);
          await pump(tester);
          Future<void> step(Key k, double safety) async {
            await tapKey(tester, k);
            expect(api.s52.safetyM, safety);
          }

          // To the next multiple of the step.
          await step(_plus('Safety'), 3);
          await step(_plus('Safety'), 3.5);
          await step(_minus('Safety'), 3);
          api.setS52Settings(_depths(2, 9.5, 30));
          await tester.pump();
          await tester.pump();
          await step(_plus('Safety'), 10);
          await step(_plus('Safety'), 11);
          await step(_minus('Safety'), 10);
          await step(_minus('Safety'), 9.5);
          api.setS52Settings(_depths(2, 10.5, 30));
          await tester.pump();
          await tester.pump();
          await step(_minus('Safety'), 10);
          expect(text(tester, _safety), '10');
        });

        testWidgets('steps_never_go_below_zero', (tester) async {
          api.s52 = _depths(0.25, 3, 6);
          await pump(tester);
          await tapKey(tester, _minus('Shallow'));
          expect(api.s52.shallowM, 0);
          expect(text(tester, _shallow), '0');
          await tapKey(tester, _minus('Shallow'));
          expect(api.s52.shallowM, 0);
          expect(find.byKey(_error), findsNothing);
        });

        testWidgets('a_step_past_deep_is_refused_and_pushes_nothing', (
          tester,
        ) async {
          api.s52 = _depths(2, 6, 6);
          await pump(tester);
          await tapKey(tester, _plus('Safety'));
          expect(api.s52, _depths(2, 6, 6));
          expect(
            errorShown(tester),
            "Safety can't be deeper than deep. Still 6 m.",
          );
          expect(text(tester, _safety), '6');
          await tapKey(tester, _plus('Shallow'));
          expect(api.s52.shallowM, 2.5);
          // Another box's save leaves the message.
          expect(find.byKey(_error), findsOneWidget);
          await tapKey(tester, _minus('Safety'));
          expect(api.s52.safetyM, 5.5);
          expect(find.byKey(_error), findsNothing);
        });

        testWidgets('a_typed_value_out_of_order_is_refused', (tester) async {
          await pump(tester);
          for (final (k, v, words) in [
            (_safety, '8', "Safety can't be deeper than deep. Still 3 m."),
            (_safety, '1', "Safety can't be less than shallow. Still 3 m."),
            (_shallow, '4', "Shallow can't be deeper than safety. Still 2 m."),
            (_deep, '1', "Deep can't be less than safety. Still 6 m."),
            (_safety, 'NaN', 'Type a number, like 2.5. Still 3 m.'),
            (_safety, '', 'Type a number, like 2.5. Still 3 m.'),
          ]) {
            await type(tester, k, v);
            await leaveBox(tester);
            expect(api.s52, _start, reason: v);
            expect(errorShown(tester), words);
            // The box shows what is in force, not what was refused.
            expect(double.parse(text(tester, k)), isNot(double.tryParse(v)));
          }
        });

        testWidgets('typing_clears_the_message', (tester) async {
          await pump(tester);
          await type(tester, _safety, '8');
          await leaveBox(tester);
          expect(find.byKey(_error), findsOneWidget);
          await type(tester, _safety, '5');
          expect(find.byKey(_error), findsNothing);
          // Typing alone saves nothing.
          expect(api.s52.safetyM, 3);
        });

        testWidgets('a_comma_works_and_enter_saves', (tester) async {
          await pump(tester);
          await type(tester, _shallow, '1,5');
          await leaveBox(tester);
          expect(api.s52.shallowM, 1.5);
          expect(text(tester, _shallow), '1.5');
          await type(tester, _safety, '2,75');
          await tester.testTextInput.receiveAction(TextInputAction.done);
          await tester.pump();
          await tester.pump();
          expect(api.s52.safetyM, 2.75);
          expect(find.byKey(_error), findsNothing);
        });

        testWidgets('a_step_goes_on_from_the_typed_value', (tester) async {
          await pump(tester);
          await type(tester, _safety, '4');
          await tapKey(tester, _plus('Safety'));
          expect(api.s52.safetyM, 4.5);
          expect(text(tester, _safety), '4.5');
          // A refused typed value is not stepped away from unseen.
          await type(tester, _safety, '8');
          await tapKey(tester, _minus('Safety'));
          expect(api.s52.safetyM, 4.5);
          expect(find.byKey(_error), findsOneWidget);
          expect(text(tester, _safety), '4.5');
        });

        testWidgets('a_step_elsewhere_saves_the_typed_value_first', (
          tester,
        ) async {
          await pump(tester);
          await type(tester, _safety, '5');
          await tapKey(tester, _plus('Deep'));
          expect(api.s52.safetyM, 5);
          expect(api.s52.deepM, 6.5);
        });

        testWidgets('quick_taps_save_one_after_the_other', (tester) async {
          final slow = SlowApi();
          addTearDown(slow.close);
          await pump(tester, engine: slow);
          for (var i = 0; i < 3; i++) {
            await tester.tap(find.byKey(_plus('Safety')));
            await tester.pump();
          }
          await slow.release(tester);
          expect(slow.mostRunning, 1);
          expect(slow.s52.safetyM, 4.5);
          expect(text(tester, _safety), '4.5');
        });

        testWidgets('a_refused_save_says_why_and_what_is_in_force', (
          tester,
        ) async {
          final refusing = RefusingApi();
          addTearDown(refusing.close);
          await pump(tester, engine: refusing);
          await type(tester, _deep, '2000');
          await leaveBox(tester);
          expect(refusing.attempts, 1);
          expect(errorShown(tester), 'depth over 1000 m. Still 6 m.');
          expect(text(tester, _deep), '6');
          await tapKey(tester, _plus('Safety'));
          expect(errorShown(tester), 'depth over 1000 m. Still 3 m.');
          expect(text(tester, _safety), '3');
          expect(tester.takeException(), isNull);
        });

        testWidgets('a_change_elsewhere_shows', (tester) async {
          await pump(tester);
          api.setS52Settings(_depths(1, 2.5, 20));
          await tester.pump();
          await tester.pump();
          expect(text(tester, _shallow), '1');
          expect(text(tester, _safety), '2.5');
          expect(text(tester, _deep), '20');
        });

        testWidgets('a_typed_value_survives_a_change_elsewhere', (
          tester,
        ) async {
          await pump(tester);
          await type(tester, _safety, '4.5');
          api.setS52Settings(_depths(1, 2.5, 20));
          await tester.pump();
          await tester.pump();
          expect(text(tester, _safety), '4.5');
          expect(text(tester, _shallow), '1');
        });

        testWidgets('leaving_with_a_bad_value_says_so', (tester) async {
          await pump(tester);
          await type(tester, _safety, '8');
          await leave(tester);
          expect(api.s52.safetyM, 3);
          expect(
            find.text(
              "Not saved: Safety can't be deeper than deep. Still 3 m.",
            ),
            findsOneWidget,
          );
        });

        testWidgets('leaving_after_a_refusal_says_so', (tester) async {
          await pump(tester);
          await type(tester, _safety, '8');
          await leaveBox(tester);
          await leave(tester);
          expect(find.textContaining('Not saved: Safety'), findsOneWidget);
        });

        testWidgets('a_save_that_fails_after_leaving_says_so', (tester) async {
          final slow = SlowApi()..refuse = true;
          addTearDown(slow.close);
          await pump(tester, engine: slow);
          await tester.tap(find.byKey(_plus('Safety')));
          await tester.pump();
          await leave(tester);
          await slow.release(tester);
          await tester.pump();
          expect(tester.takeException(), isNull);
          expect(find.text('Not saved: disk full. Still 3 m.'), findsOneWidget);
        });

        testWidgets('leaving_saves_a_good_value', (tester) async {
          await pump(tester);
          await type(tester, _shallow, '1');
          await type(tester, _deep, '9');
          await leave(tester);
          expect(api.s52.shallowM, 1);
          expect(api.s52.deepM, 9);
          expect(api.s52.safetyM, 3);
          expect(find.textContaining('Not saved'), findsNothing);
        });

        testWidgets('targets_and_large_text', (tester) async {
          for (final view in const [Size(800, 1600), Size(360, 640)]) {
            await pump(tester, view: view);
            expect(tester.takeException(), isNull, reason: '$view');
            expectTargetsAtLeast(tester, floorFor(density), 'depths $view');
            final sizes = DhruvaSizes.of(tester.element(find.byKey(_safety)));
            for (final d in ['Shallow', 'Safety', 'Deep']) {
              for (final k in [_minus(d), _plus(d)]) {
                expect(
                  tester.getSize(find.byKey(k)),
                  Size.square(sizes.button),
                  reason: '$k',
                );
              }
              expect(
                tester.getSize(find.byKey(Key('depth${d}Field'))).height,
                greaterThanOrEqualTo(sizes.button),
              );
            }
          }
        });

        testWidgets('no_overflow_with_text_at_200_percent', (tester) async {
          api.s52RestoreErrorText = 'stored S-52 settings are unreadable';
          api.s52 = _depths(10.25, 12.75, 100);
          await pump(tester, view: const Size(360, 640), textScale: 2);
          await type(tester, _safety, '200');
          await leaveBox(tester);
          expect(find.byKey(_error), findsOneWidget);
          expect(tester.takeException(), isNull);
          for (final k in [_plus('Safety'), _plus('Deep'), _safety]) {
            await tester.ensureVisible(find.byKey(k));
            await tester.pump();
            expect(tester.getRect(find.byKey(k)).right, lessThanOrEqualTo(360));
          }
        });

        testWidgets('night_has_no_white', (tester) async {
          const white = Color(0xFFFFFFFF);
          api.s52RestoreErrorText = 'stored S-52 settings are unreadable';
          await pump(tester, mode: ColourModeDto.night);
          await type(tester, _safety, '99');
          await leaveBox(tester);
          final root = find.byKey(const Key('chartLookPanel'));
          for (final t in tester.widgetList<RichText>(
            find.descendant(of: root, matching: find.byType(RichText)),
          )) {
            expect(t.text.style?.color, isNot(white), reason: '${t.text}');
          }
          for (final t in tester.widgetList<EditableText>(
            find.descendant(of: root, matching: find.byType(EditableText)),
          )) {
            expect(t.style.color, isNot(white));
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

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      final name = '${density.name}_${linux ? 'linux' : 'android'}';

      group('look_$name', () {
        late FakeEngineApi api;

        setUp(() => api = FakeEngineApi());
        tearDown(() => api.close());

        Future<void> pump(
          WidgetTester tester, {
          FakeEngineApi? engine,
          Size view = const Size(800, 1600),
          ColourModeDto mode = ColourModeDto.day,
          double textScale = 1,
        }) => pumpPanel(
          tester,
          engine ?? api,
          linux: linux,
          density: density,
          view: view,
          mode: mode,
          textScale: textScale,
        );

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

        testWidgets('all_nine_in_order_with_the_defaults', (tester) async {
          await pump(tester);
          expect(tester.takeException(), isNull);
          double top(Finder f) => tester.getTopLeft(f).dy;
          final order = [
            find.byKey(_category(DisplayCategoryDto.standard)),
            find.byKey(const Key('depthSafetyField')),
            find.byKey(const Key('depthShallowField')),
            find.byKey(const Key('depthDeepField')),
            find.byKey(_numbers),
            find.byKey(_text),
            find.byKey(_names),
            find.byKey(_lights),
            find.byKey(_slider),
          ];
          for (var i = 1; i < order.length; i++) {
            expect(order[i], findsOneWidget, reason: '$i');
            expect(top(order[i]), greaterThan(top(order[i - 1])), reason: '$i');
          }
          expect(picked(tester, DisplayCategoryDto.standard), isTrue);
          expect(sw(tester, _numbers).value, api.s52.showSoundings);
          expect(sw(tester, _text).value, api.s52.text);
          expect(sw(tester, _names).value, api.s52.showNames);
          expect(sw(tester, _lights).value, api.s52.showLightDescriptions);
          expect(slider(tester), api.detail);
        });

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
          expect(picked(tester, DisplayCategoryDto.other), isTrue);
          expect(picked(tester, DisplayCategoryDto.base), isFalse);
          expect(sw(tester, _text).value, isTrue);
          expect(sw(tester, _names).value, isTrue);
          expect(sw(tester, _lights).value, isFalse);
          expect(slider(tester), 2);
          for (final words in [
            'Chart settings',
            'Level of detail',
            'Least',
            'Standard',
            'All',
            'Everything. Can look crowded.',
            'Depth numbers',
            'Always on when detail is All',
            'Names and notes',
            'All text',
            'Buoy names',
            'Light details',
            'Like Fl R 4s',
            'Preferred charts',
            'Wide area',
            'Close-up',
          ]) {
            expect(find.text(words), findsOneWidget, reason: words);
          }
          for (final words in [
            'Closer charts appear',
            'Later',
            'Sooner',
            'As you zoom in.',
            'Names and notes on the chart',
          ]) {
            expect(find.text(words), findsNothing, reason: words);
          }
        });

        testWidgets('category_saves_and_least_warns', (tester) async {
          await pump(tester);
          expect(picked(tester, DisplayCategoryDto.standard), isTrue);
          expect(find.text('Buoys, lights and main marks.'), findsOneWidget);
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
          expect(sw(tester, _numbers).value, isFalse);
          await tapKey(tester, _numbers);
          expect(api.s52.showSoundings, isTrue);
          expect(sw(tester, _numbers).value, isTrue);
          // No other save drops it.
          await tapKey(tester, _names);
          await tapKey(tester, _lights);
          await tapKey(tester, _text);
          await tapKey(tester, _category(DisplayCategoryDto.base));
          expect(api.s52.showSoundings, isTrue);
          await tapKey(tester, _numbers);
          expect(api.s52.showSoundings, isFalse);
        });

        testWidgets('depth_numbers_sit_under_the_explanation', (tester) async {
          await pump(tester);
          double top(Finder f) => tester.getTopLeft(f).dy;
          final words = top(find.text('Buoys, lights and main marks.'));
          final numbers = top(find.text('Depth numbers'));
          expect(numbers, greaterThan(words));
          expect(
            numbers,
            greaterThan(top(find.byKey(const Key('depthDeepField')))),
          );
          expect(numbers, lessThan(top(find.text('All text'))));
        });

        testWidgets('depth_numbers_are_always_on_at_all', (tester) async {
          await pump(tester);
          await tapKey(tester, _category(DisplayCategoryDto.other));
          expect(sw(tester, _numbers).value, isTrue);
          expect(sw(tester, _numbers).onChanged, isNull);
          await tester.tap(find.text('Depth numbers'));
          await tester.pump();
          expect(api.s52.showSoundings, isFalse);
          await tapKey(tester, _category(DisplayCategoryDto.standard));
          expect(sw(tester, _numbers).value, isFalse);
          expect(sw(tester, _numbers).onChanged, isNotNull);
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
          final refusing = NoSaveApi();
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
          await tester.ensureVisible(f);
          await tester.pump();
          await tester.drag(f, const Offset(1000, 0));
          await tester.pump();
          expect(api.detail, 5);
          await tester.drag(f, const Offset(-1000, 0));
          await tester.pump();
          expect(api.detail, -5);
          expect(slider(tester), -5);
        });

        testWidgets('a_refused_detail_goes_back', (tester) async {
          final refusing = NoSaveApi()..detail = 1;
          addTearDown(refusing.close);
          await pump(tester, engine: refusing);
          await tester.ensureVisible(find.byKey(_slider));
          await tester.pump();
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
            for (final k in [_numbers, _text, _names, _lights]) {
              await tester.ensureVisible(find.byKey(k));
              await tester.pump();
              final row = find
                  .ancestor(
                    of: find.byKey(k),
                    matching: find.byWidgetPredicate((w) => w is InkWell),
                  )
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
          final refusing = NoSaveApi();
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
          final root = find.byKey(const Key('chartLookPanel'));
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
  test('a_category_change_does_not_undo_a_depth', () async {
    final api = SlowApi();
    addTearDown(api.close);
    final store = S52SettingsStore(api);
    addTearDown(store.dispose);
    final depth = store.setDepth(Depth.safety, (_) => 5);
    final category = store.setCategory(DisplayCategoryDto.base);
    while (api._held.isEmpty) {
      await Future<void>.delayed(Duration.zero);
    }
    api._held.removeAt(0).complete();
    await depth;
    await category;
    expect(api.s52.safetyM, 5);
    expect(api.s52.category, DisplayCategoryDto.base);
  });

  group('what_shows_here', () {
    late FakeEngineApi api;
    setUp(() => api = FakeEngineApi());
    tearDown(() => api.close());
    final line = find.byKey(const Key('chartLookUnchanged'));
    String words(WidgetTester tester) => tester.widget<Text>(line).data!;

    testWidgets('only_the_world_map', (tester) async {
      api.chartsHereList = [
        _here('/c/world', ChartKindDto.basemap),
        _here('/c/off.kap', ChartKindDto.bsb, state: ChartHereStateDto.off),
      ];
      await pumpPanel(tester, api);
      expect(words(tester), "These settings don't change the world map.");
    });

    testWidgets('only_pictures', (tester) async {
      api.chartsHereList = [
        _here('/c/a.kap', ChartKindDto.bsb),
        _here('/c/under.000', ChartKindDto.enc),
      ];
      api.chartsUnderMap = {'/c/under.000': '/c/Harbour pictures'};
      await pumpPanel(tester, api);
      expect(
        words(tester),
        "These settings don't change picture charts like Harbour pictures.",
      );
    });

    testWidgets('a_vector_chart_says_nothing', (tester) async {
      api.chartsHereList = [
        _here('/c/a.kap', ChartKindDto.bsb),
        _here('/c/b.000', ChartKindDto.enc),
      ];
      await pumpPanel(tester, api);
      expect(line, findsNothing);
    });
  });

  group('in_the_app', () {
    late FakeEngineApi api;
    setUp(() => api = FakeEngineApi());
    tearDown(() => api.close());

    final panel = find.byKey(const Key('chartLookPanel'));
    final settings = find.byKey(const Key('settingsPage'));
    final row = find.byKey(const Key('settingsRow_chartLook'));
    final safety = find.byKey(const Key('depthSafetyField'));

    Future<void> app(
      WidgetTester tester, {
      bool linux = false,
      UiSize size = UiSize.comfortable,
      Size view = const Size(412, 915),
      ColourModeDto mode = ColourModeDto.day,
      double textScale = 1,
    }) async {
      _setUp(tester, linux, view);
      tester.platformDispatcher.textScaleFactorTestValue = textScale;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      await tester.pumpWidget(
        DhruvaApp(
          api: api,
          initialSize: size,
          initialMode: mode,
          alarmService: FakeAlarmService(),
          alarmPlayer: FakeAlarmPlayer(),
        ),
      );
      await tester.pumpAndSettle();
    }

    Future<void> openFromSettings(WidgetTester tester) async {
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('menuPlace_settings')));
      await tester.pumpAndSettle();
      await tester.tap(row);
      await tester.pumpAndSettle();
    }

    Future<void> typeSafety(WidgetTester tester, String v) async {
      await tester.ensureVisible(safety);
      await tester.enterText(safety, v);
      await tester.pump();
    }

    for (final linux in [false, true]) {
      for (final size in [UiSize.compact, UiSize.comfortable]) {
        final name = '${size.name}_${linux ? 'linux' : 'android'}';

        testWidgets('a_sheet_over_the_map_$name', (tester) async {
          await app(tester, linux: linux, size: size);
          await openFromSettings(tester);
          expect(panel, findsOneWidget);
          expect(settings, findsNothing);
          expect(tester.getRect(panel).top, greaterThanOrEqualTo(915 / 2 - 1));
          final sizes = DhruvaSizes.of(tester.element(panel));
          for (final k in ['backButton', 'closeButton']) {
            expect(
              tester.getSize(find.byKey(Key(k))),
              Size.square(sizes.button),
            );
          }
          expect(find.byType(MobButton).hitTestable(), findsOneWidget);
          await tester.tap(find.byKey(const Key('backButton')));
          await tester.pumpAndSettle();
          expect(panel, findsNothing);
          expect(settings, findsOneWidget);
        });

        testWidgets('a_tall_keyboard_on_a_short_screen_$name', (tester) async {
          await app(
            tester,
            linux: linux,
            size: size,
            view: const Size(412, 640),
          );
          await openFromSettings(tester);
          // More than the sheet's four fifths of the screen.
          tester.view.viewInsets = const FakeViewPadding(bottom: 520);
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          expect(find.byKey(const Key('backButton')), findsOneWidget);
        });

        testWidgets('large_text_on_a_small_phone_$name', (tester) async {
          api.s52RestoreErrorText = 'bad';
          await app(
            tester,
            linux: linux,
            size: size,
            view: const Size(360, 640),
            textScale: 2,
          );
          // The instrument strip under the chart is too wide at this size
          // without the panel: not this panel's.
          tester.takeException();
          await tester.tap(find.byKey(const Key('s52RestoreDepths')));
          await tester.pumpAndSettle();
          expect(panel, findsOneWidget);
          expect(tester.takeException(), isNull);
          final scroll = find
              .descendant(of: panel, matching: find.byType(Scrollable))
              .first;
          await tester.scrollUntilVisible(
            find.text('Close-up'),
            100,
            scrollable: scroll,
          );
          expect(tester.takeException(), isNull);
          // The strip about the depths stays in view over the sheet.
          expect(find.byKey(const Key('s52RestoreStrip')), findsOneWidget);
        });
      }
    }

    testWidgets('each_change_saves_at_once_and_the_chart_stays', (
      tester,
    ) async {
      await app(tester);
      await openFromSettings(tester);
      await tester.tap(find.byKey(const Key('vectorCategory_other')));
      await tester.pumpAndSettle();
      expect(api.s52.category, DisplayCategoryDto.other);
      expect(panel, findsOneWidget);
      expect(find.byType(FlutterMap), findsOneWidget);
    });

    testWidgets('back_saves_a_typed_depth', (tester) async {
      await app(tester);
      await openFromSettings(tester);
      await typeSafety(tester, '4');
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(api.s52.safetyM, 4);
      expect(settings, findsOneWidget);
      expect(find.textContaining('Not saved'), findsNothing);
    });

    testWidgets('back_with_a_bad_depth_says_not_saved', (tester) async {
      await app(tester);
      await openFromSettings(tester);
      await typeSafety(tester, '80');
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      expect(api.s52.safetyM, 3);
      expect(
        find.text("Not saved: Safety can't be deeper than deep. Still 3 m."),
        findsOneWidget,
      );
    });

    testWidgets('a_tap_on_the_map_closes_to_the_map_and_saves', (tester) async {
      await app(tester);
      await openFromSettings(tester);
      await typeSafety(tester, '4');
      await tester.tapAt(const Offset(200, 150));
      await tester.pumpAndSettle();
      expect(panel, findsNothing);
      expect(settings, findsNothing);
      expect(api.s52.safetyM, 4);
    });

    testWidgets('a_tap_on_the_map_with_a_bad_depth_says_not_saved', (
      tester,
    ) async {
      await app(tester);
      await openFromSettings(tester);
      await typeSafety(tester, '1');
      await tester.tapAt(const Offset(200, 150));
      await tester.pumpAndSettle();
      expect(panel, findsNothing);
      expect(api.s52.safetyM, 3);
      expect(find.textContaining('Not saved: Safety'), findsOneWidget);
    });

    testWidgets('close_goes_to_the_map', (tester) async {
      await app(tester);
      await openFromSettings(tester);
      await tester.tap(find.byKey(const Key('closeButton')));
      await tester.pumpAndSettle();
      expect(panel, findsNothing);
      expect(settings, findsNothing);
    });

    for (final (typed, saved) in const [('4', 4.0), ('80', 3.0)]) {
      testWidgets('mob_saves_or_says_so_$typed', (tester) async {
        await app(tester);
        await openFromSettings(tester);
        await typeSafety(tester, typed);
        final mob = find.byType(MobButton).hitTestable();
        final gesture = await tester.startGesture(tester.getCenter(mob));
        await tester.pump(const Duration(seconds: 3));
        await gesture.up();
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('mobScreen')), findsOneWidget);
        // Silence, then to the chart, as a crew does.
        final silence = find.byKey(const Key('mobSilenceButton'));
        if (silence.evaluate().isNotEmpty) {
          await tester.tap(silence);
          await tester.pumpAndSettle();
        }
        await tester.tap(find.byKey(const Key('mobChartButton')));
        await tester.pumpAndSettle();
        expect(panel, findsNothing);
        expect(settings, findsNothing);
        expect(api.s52.safetyM, saved);
        expect(
          find.textContaining('Not saved: Safety'),
          saved == 3 ? findsOneWidget : findsNothing,
        );
      });
    }

    testWidgets('the_settings_row_says_what_is_in_force', (tester) async {
      api.s52RestoreErrorText = 'bad';
      await app(tester);
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('menuPlace_settings')));
      await tester.pumpAndSettle();
      final line = find.byKey(const Key('settingsRowLine_chartLook'));
      Text words() => tester.widget<Text>(line);
      final warning = Theme.of(tester.element(row))
          .extension<DhruvaColors>()!
          .warning;
      expect(words().data, 'Back to the defaults. Check them.');
      expect(words().style?.color, warning);
      api.saveS52Depths(api.s52);
      await tester.pumpAndSettle();
      expect(words().data, 'Standard detail · Safety\u00a0depth\u00a03\u00a0m');
      expect(words().style?.color, isNot(warning));
      await tester.tap(row);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('vectorCategory_base')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      expect(words().data, 'Least detail · Safety\u00a0depth\u00a03\u00a0m');
      expect(words().style?.color, warning);
      expect(
        tester.getTopLeft(row).dy,
        lessThan(
          tester.getTopLeft(find.byKey(const Key('settingsRow_charts'))).dy,
        ),
      );
    });

    testWidgets('the_strip_opens_the_panel_and_a_depth_clears_it', (
      tester,
    ) async {
      api.s52RestoreErrorText = 'bad';
      await app(tester);
      await tester.tap(find.byKey(const Key('s52RestoreStrip')));
      await tester.pumpAndSettle();
      expect(panel, findsOneWidget);
      expect(find.byKey(const Key('s52RestoreNotice')), findsOneWidget);
      api.saveS52Depths(api.s52);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('s52RestoreStrip')), findsNothing);
      // Back from the strip's panel is the map, not Settings.
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      expect(panel, findsNothing);
      expect(settings, findsNothing);
    });

    testWidgets('night_sheet_has_no_white', (tester) async {
      const white = Color(0xFFFFFFFF);
      await app(tester, mode: ColourModeDto.night);
      await openFromSettings(tester);
      for (final t in tester.widgetList<RichText>(
        find.descendant(of: panel, matching: find.byType(RichText)),
      )) {
        expect(t.text.style?.color, isNot(white), reason: '${t.text}');
      }
    });

    testWidgets('wide_opens_beside_the_chart_and_back_is_settings', (
      tester,
    ) async {
      await app(
        tester,
        linux: true,
        size: UiSize.compact,
        view: const Size(1280, 800),
      );
      await tester.tap(find.byKey(const Key('menuPlace_settings')));
      await tester.pumpAndSettle();
      await tester.tap(row);
      await tester.pumpAndSettle();
      final side = find.byType(Sidebar);
      expect(find.descendant(of: side, matching: panel), findsOneWidget);
      expect(find.byKey(const Key('closeButton')), findsNothing);
      await typeSafety(tester, '4');
      await tester.tap(find.byKey(const Key('backButton')));
      await tester.pumpAndSettle();
      expect(panel, findsNothing);
      expect(settings, findsOneWidget);
      expect(api.s52.safetyM, 4);
    });
  });
}

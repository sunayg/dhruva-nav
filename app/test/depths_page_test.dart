// SPDX-License-Identifier: GPL-3.0-or-later

// Settings › Charts › Depths, in both UI sizes, as Linux and as Android.

import 'dart:async';

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/depth_picture.dart';
import 'package:dhruva/settings/depths_page.dart';
import 'package:dhruva/settings/s52_settings_store.dart';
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

void main() {
  test('depths_line_shows_the_safety_depth', () {
    expect(depthsLine(_start), 'Safety depth 3 m');
    expect(depthsLine(_depths(1, 2.75, 6)), 'Safety depth 2.75 m');
  });

  group('depth_picture_lines', () {
    /// Where the three depth lines are drawn, shallow first.
    Future<List<double>> lines(
      WidgetTester tester,
      double shallow,
      double safety,
      double deep,
    ) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(ColourModeDto.day),
          home: DepthPicture(shallowM: shallow, safetyM: safety, deepM: deep),
        ),
      );
      final paint = tester.widget<CustomPaint>(
        find.descendant(
          of: find.byType(DepthPicture),
          matching: find.byType(CustomPaint),
        ),
      );
      final canvas = TestRecordingCanvas();
      paint.painter!.paint(canvas, const Size(360, 150));
      return [
        for (final c in canvas.invocations)
          if (c.invocation.memberName == #drawLine)
            (c.invocation.positionalArguments[0] as Offset).dx,
      ];
    }

    testWidgets('the_defaults_keep_their_places', (tester) async {
      final x = await lines(tester, 2, 3, 6);
      expect(x[0], closeTo(180.3, 0.1));
      expect(x[1], closeTo(205.1, 0.1));
      expect(x[2], closeTo(261.1, 0.1));
    });

    testWidgets('different_depths_stay_apart_and_in_order', (tester) async {
      for (final (a, b, c) in const [
        (10.0, 15.0, 30.0),
        (2.0, 3.0, 1000.0),
        (0.0, 0.5, 1.0),
        (998.0, 999.0, 1000.0),
        (2.0, 29.9, 30.0),
        (20.0, 30.0, 50.0),
      ]) {
        final x = await lines(tester, a, b, c);
        final why = '$a $b $c: $x';
        expect(x, hasLength(3), reason: why);
        expect(x[0], greaterThanOrEqualTo(70), reason: why);
        expect(x[1] - x[0], greaterThanOrEqualTo(10), reason: why);
        expect(x[2] - x[1], greaterThanOrEqualTo(10), reason: why);
        expect(x[2], lessThanOrEqualTo(330), reason: why);
      }
    });

    testWidgets('equal_depths_share_a_line', (tester) async {
      final x = await lines(tester, 5, 5, 1000);
      expect(x[0], x[1]);
      final all = await lines(tester, 0, 0, 0);
      expect(all, [70, 70, 70]);
    });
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
              home: DepthsPage(
                deps: settingsDeps(api: e, watch: watch),
              ),
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
        }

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

        testWidgets('shows_the_depths_in_the_order_of_the_page', (
          tester,
        ) async {
          api.s52 = _depths(1.5, 4, 12.25);
          await pump(tester);
          expect(tester.takeException(), isNull);
          expect(find.byKey(const Key('depthsPage')), findsOneWidget);
          expect(find.text('Depths'), findsOneWidget);
          expect(text(tester, _shallow), '1.5');
          expect(text(tester, _safety), '4');
          expect(text(tester, _deep), '12.25');
          double top(Finder f) => tester.getRect(f).top;
          expect(
            top(find.byType(DepthPicture)),
            lessThan(top(find.byKey(_safety))),
          );
          expect(top(find.byKey(_safety)), lessThan(top(find.byKey(_shallow))));
          expect(top(find.byKey(_shallow)), lessThan(top(find.byKey(_deep))));
          for (final words in [
            "The bold line. Set it to your boat's draught plus a margin. The "
                'line follows the next depth line on your chart, so it can sit '
                'a little deeper.',
            'The water right by the shore.',
            'Open water, from this depth on.',
            'For charts that hold depth data. Picture charts keep their own '
                'colours.',
          ]) {
            expect(find.text(words), findsOneWidget);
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

        for (final (mode, vs, ms, md, dw, land) in [
          (
            ColourModeDto.day,
            0xFF73B6EF,
            0xFF98C5F2,
            0xFFBAD5E1,
            0xFFD4EAEE,
            0xFFC9B97A,
          ),
          (
            ColourModeDto.dusk,
            0xFF16232F,
            0xFF151B21,
            0xFF0C0E0F,
            0xFF070707,
            0xFF2C291B,
          ),
          (
            ColourModeDto.night,
            0xFF0E2644,
            0xFF0A1B2F,
            0xFF07101A,
            0xFF040507,
            0xFF261D11,
          ),
        ]) {
          testWidgets('picture_uses_the_s52_colours_${mode.name}', (
            tester,
          ) async {
            await pump(tester, mode: mode);
            expect(
              find.descendant(
                of: find.byType(DepthPicture),
                matching: find.byType(CustomPaint),
              ),
              paints
                ..path(color: Color(vs))
                ..path(color: Color(ms))
                ..path(color: Color(md))
                ..path(color: Color(dw))
                ..path(color: Color(land)),
            );
            expect(
              tester.getSemantics(find.byType(DepthPicture)).label,
              'The shore from the side: darkest blue to 2 m, bold line at '
              '3 m, palest from 6 m',
            );
          });
        }

        testWidgets('night_has_no_white', (tester) async {
          const white = Color(0xFFFFFFFF);
          api.s52RestoreErrorText = 'stored S-52 settings are unreadable';
          await pump(tester, mode: ColourModeDto.night);
          await type(tester, _safety, '99');
          await leaveBox(tester);
          final root = find.byKey(const Key('depthsPage'));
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
}

// SPDX-License-Identifier: GPL-3.0-or-later

// AutoSaveField: saves on leaving the box or Enter, only a changed and
// valid text; a "Saved" tick for 2 s; a red message for a bad value.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/auto_save_field.dart';

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

const _field = Key('testField');

void main() {
  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      group('${density.name}_${linux ? 'linux' : 'android'}', () {
        final saves = <String>[];
        final left = <String>[];
        var show = true;
        var initial = '3';
        late StateSetter rebuild;

        Future<void> pumpField(
          WidgetTester tester, {
          String? Function(String)? validate,
          Future<void> Function(String)? save,
          ColourModeDto mode = ColourModeDto.day,
        }) async {
          debugDefaultTargetPlatformOverride = linux
              ? TargetPlatform.linux
              : TargetPlatform.android;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          saves.clear();
          left.clear();
          show = true;
          initial = '3';
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(mode, density: density),
              home: Scaffold(
                body: StatefulBuilder(
                  builder: (context, setState) {
                    rebuild = setState;
                    return Column(
                      children: [
                        if (show)
                          AutoSaveField(
                            key: _field,
                            label: 'Depth',
                            unit: 'm',
                            initial: initial,
                            validate:
                                validate ??
                                (t) => double.tryParse(t) == null
                                    ? 'Not a number'
                                    : null,
                            save: save ?? (t) async => saves.add(t),
                            onLeftInvalid: left.add,
                          ),
                        const TextField(key: Key('other')),
                      ],
                    );
                  },
                ),
              ),
            ),
          );
        }

        Future<void> type(WidgetTester tester, String t) async {
          await tester.enterText(find.byKey(_field), t);
          await tester.pump();
        }

        Future<void> leave(WidgetTester tester) async {
          FocusManager.instance.primaryFocus?.unfocus();
          await tester.pump();
        }

        testWidgets('saves_once_on_leave', (tester) async {
          await pumpField(tester);
          await type(tester, '5');
          await type(tester, '50');
          expect(saves, isEmpty);
          await leave(tester);
          expect(saves, ['50']);
          // Leaving again, or going away, does not save a second time.
          rebuild(() => show = false);
          await tester.pump();
          expect(saves, ['50']);
        });

        testWidgets('enter_saves', (tester) async {
          await pumpField(tester);
          await type(tester, '4');
          await tester.testTextInput.receiveAction(TextInputAction.done);
          await tester.pump();
          expect(saves, ['4']);
        });

        testWidgets('unchanged_text_is_not_saved', (tester) async {
          await pumpField(tester);
          await type(tester, '3');
          await leave(tester);
          expect(saves, isEmpty);
          expect(find.text('Saved'), findsNothing);
        });

        testWidgets('invalid_shows_message_and_does_not_save', (tester) async {
          await pumpField(tester);
          await type(tester, 'abc');
          await leave(tester);
          expect(saves, isEmpty);
          expect(find.text('Not a number'), findsOneWidget);
          // Editing clears the message.
          await type(tester, '4');
          expect(find.text('Not a number'), findsNothing);
        });

        testWidgets('saved_tick_shows_then_goes', (tester) async {
          await pumpField(tester);
          await type(tester, '4');
          await leave(tester);
          expect(find.text('Saved'), findsOneWidget);
          await tester.pump(const Duration(milliseconds: 1900));
          expect(find.text('Saved'), findsOneWidget);
          await tester.pump(const Duration(milliseconds: 200));
          expect(find.text('Saved'), findsNothing);
        });

        testWidgets('left_invalid_reports', (tester) async {
          await pumpField(tester);
          await type(tester, 'abc');
          rebuild(() => show = false);
          await tester.pump();
          expect(saves, isEmpty);
          expect(left, ['Not a number']);
        });

        testWidgets('a_good_value_is_saved_when_leaving_the_screen', (
          tester,
        ) async {
          await pumpField(tester);
          await type(tester, '7');
          rebuild(() => show = false);
          await tester.pump();
          expect(saves, ['7']);
          expect(left, isEmpty);
        });

        testWidgets('a_refused_save_shows_its_message', (tester) async {
          await pumpField(
            tester,
            save: (t) async => throw const BridgeError(
              kind: BridgeErrorKind.invalidInput,
              message: 'over 1000 m',
            ),
          );
          await type(tester, '2000');
          await leave(tester);
          expect(find.text('over 1000 m'), findsOneWidget);
          expect(find.text('Saved'), findsNothing);
          expect(tester.takeException(), isNull);
        });

        testWidgets('a_refused_save_after_leaving_is_reported', (tester) async {
          final done = Completer<void>();
          await pumpField(tester, save: (t) => done.future);
          await type(tester, '2000');
          await leave(tester);
          rebuild(() => show = false);
          await tester.pump();
          done.completeError(
            const BridgeError(
              kind: BridgeErrorKind.invalidInput,
              message: 'over 1000 m',
            ),
          );
          await tester.pump();
          expect(left, ['over 1000 m']);
        });

        testWidgets('a_new_initial_clears_the_old_error', (tester) async {
          await pumpField(tester);
          await type(tester, 'abc');
          await leave(tester);
          expect(find.text('Not a number'), findsOneWidget);
          rebuild(() => initial = '8');
          await tester.pump();
          expect(find.text('Not a number'), findsNothing);
          expect(
            tester
                .widget<TextField>(find.byType(TextField).first)
                .controller!
                .text,
            '8',
          );
        });

        testWidgets('box_is_tall_enough_and_shows_unit', (tester) async {
          await pumpField(tester);
          final sizes = DhruvaSizes.of(tester.element(find.byKey(_field)));
          expect(
            tester.getSize(find.byKey(_field)).height,
            greaterThanOrEqualTo(sizes.tapFloor),
          );
          expect(find.text('m'), findsOneWidget);
        });

        testWidgets('night_has_no_white', (tester) async {
          const white = Color(0xFFFFFFFF);
          await pumpField(tester, mode: ColourModeDto.night);
          await type(tester, 'abc');
          await leave(tester);
          for (final t in tester.widgetList<RichText>(
            find.descendant(
              of: find.byKey(_field),
              matching: find.byType(RichText),
            ),
          )) {
            expect(t.text.style?.color, isNot(white), reason: '${t.text}');
          }
        });
      });
    }
  }
}

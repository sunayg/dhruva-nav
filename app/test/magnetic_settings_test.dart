// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/bearing_text.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'helpers/segment_chosen.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'helpers/open_settings_row.dart';

VariationDto var_({
  double varDeg = 0,
  MagZoneDto zone = MagZoneDto.normal,
  bool manual = false,
  bool expired = false,
  bool dateSuspect = false,
}) => VariationDto(
  varDeg: varDeg,
  annualChangeDeg: 0,
  zone: zone,
  uncertaintyDeg: 0.5,
  manual: manual,
  expired: expired,
  dateSuspect: dateSuspect,
  modelName: 'WMM-2025',
);

void main() {
  group('bearingLabel', () {
    test('three_modes', () {
      expect(bearingLabel(247, 251, BearingMode.trueOnly), '247°T');
      expect(bearingLabel(247, 251, BearingMode.magnetic), '251°M');
      expect(bearingLabel(247, 251, BearingMode.both), '247°T / 251°M');
    });
    test('wraps_and_rounds', () {
      expect(bearingLabel(359.6, null, BearingMode.trueOnly), '000°T');
      expect(bearingLabel(-10, 725, BearingMode.both), '350°T / 005°M');
      expect(bearingLabel(360, 0, BearingMode.magnetic), '000°M');
    });
    test('three_digits', () {
      expect(bearingLabel(45, 5, BearingMode.both), '045°T / 005°M');
    });
    test('null_magnetic', () {
      expect(bearingLabel(247, null, BearingMode.magnetic), '—°M');
      expect(bearingLabel(247, null, BearingMode.both), '247°T / —°M');
      expect(bearingLabel(247, null, BearingMode.trueOnly), '247°T');
    });
  });

  group('formatVariation', () {
    test('west_and_east', () {
      expect(formatVariation(-1.2), '1°12′ W');
      expect(formatVariation(0.5), '0°30′ E');
      expect(formatVariation(0), '0°00′ E');
      expect(formatVariation(12.999), '13°00′ E');
    });
  });

  group('magneticNote', () {
    test('none_when_nothing_applies', () {
      expect(magneticNote(var_()), isNull);
    });
    test('texts', () {
      expect(
        magneticNote(var_(expired: true)),
        'Magnetic model out of date (WMM-2025, valid to 31 Dec 2029). '
        'Update it in Settings, Display.',
      );
      expect(
        magneticNote(var_(zone: MagZoneDto.blackout)),
        'Compass unreliable near the magnetic pole',
      );
      expect(
        magneticNote(var_(dateSuspect: true)),
        'Device date looks wrong — magnetic values may be off',
      );
      expect(magneticNote(var_(manual: true)), 'Manual variation');
      expect(
        magneticNote(var_(zone: MagZoneDto.caution)),
        '⚠ Compass may be unreliable here',
      );
    });
    test('uses_the_model_dates_when_given', () {
      const model = ModelInfoDto(
        name: 'WMM-2030',
        epoch: 2030.0,
        coefDate: '',
        validToYear: 2035.0,
        fromFile: true,
      );
      expect(
        magneticNote(var_(expired: true), model: model),
        contains('(WMM-2030, valid to 31 Dec 2034)'),
      );
    });
    test('blackout_wins_and_nan_uncertainty_is_fine', () {
      final v = VariationDto(
        varDeg: 3,
        annualChangeDeg: 0,
        zone: MagZoneDto.blackout,
        uncertaintyDeg: double.nan,
        manual: false,
        expired: true,
        dateSuspect: false,
        modelName: 'WMM-2025',
      );
      expect(magneticNote(v), 'Compass unreliable near the magnetic pole');
    });
  });

  group('settings', () {
    late FakeEngineApi api;
    late FakeSettingsPlatform platform;
    late AnchorWatch watch;
    late ValueNotifier<BearingMode> bearings;
    final bearingsSet = <BearingMode>[];

    setUp(() {
      api = FakeEngineApi();
      platform = FakeSettingsPlatform();
      watch = AnchorWatch(
        api: api,
        hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
      )..start();
      bearings = ValueNotifier(BearingMode.trueOnly);
      bearingsSet.clear();
    });
    tearDown(() {
      watch.dispose();
      api.close();
    });

    Future<void> pump(
      WidgetTester tester, {
      ColourModeDto mode = ColourModeDto.day,
      UiDensity density = UiDensity.comfortable,
      BearingMode bearing = BearingMode.magnetic,
    }) async {
      bearings.value = bearing;
      tester.view.physicalSize = const Size(800, 3000);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(mode, density: density),
          home: SettingsScreen(
            api: api,
            watch: watch,
            mode: ValueNotifier(mode),
            size: ValueNotifier(UiSize.auto),
            onSizeChanged: (_) {},
            bearings: bearings,
            onBearingsChanged: (b) {
              bearingsSet.add(b);
              bearings.value = b;
            },
            mapCentre: () => const LatLng(10.5, 70.25),
            platform: platform,
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await openSettingsRow(tester, 'display');
    }

    Future<void> show(WidgetTester tester, Finder f) async {
      await tester.ensureVisible(f);
      await tester.pump();
    }

    for (final density in UiDensity.values) {
      for (final linux in [false, true]) {
        final name = '${density.name}${linux ? '_linux' : ''}';

        testWidgets('section_shows_defaults_$name', (tester) async {
          if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
          await pump(tester, density: density, bearing: BearingMode.trueOnly);
          expect(find.text('Bearings'), findsOneWidget);
          for (final k in ['trueOnly', 'magnetic', 'both']) {
            expect(find.byKey(Key('bearings_$k')), findsOneWidget);
          }
          expect(segmentChosen(tester, 'bearings_trueOnly'), isTrue);
          expect(segmentChosen(tester, 'bearings_both'), isFalse);
          // True bearings: no Variation yet.
          expect(find.byKey(const Key('variation_manual')), findsNothing);
          expect(find.byKey(const Key('loadModelFile')), findsNothing);
          final magnetic = find.byKey(const Key('bearings_magnetic'));
          await tester.tap(magnetic);
          await tester.pump();
          expect(find.text('Variation'), findsOneWidget);
          expect(find.byKey(const Key('modelLine')), findsOneWidget);
          expect(find.byKey(const Key('variation_manual')), findsOneWidget);
          expect(
            find.text('Magnetic model, valid to 31 Dec 2029'),
            findsOneWidget,
          );
          expect(find.byKey(const Key('removeModelFile')), findsNothing);
          expect(find.text('Automatic'), findsOneWidget);
          expect(find.textContaining('(WMM)'), findsNothing);
          expect(find.text('Update'), findsOneWidget);
          // The model line is beside the button, or just above it.
          final line = tester.getRect(find.byKey(const Key('modelLine')));
          final update = tester.getRect(find.byKey(const Key('loadModelFile')));
          final beside =
              line.right <= update.left &&
              line.center.dy > update.top &&
              line.center.dy < update.bottom;
          final above =
              line.bottom <= update.top && update.top - line.bottom < 24;
          expect(beside || above, isTrue, reason: '$line $update');
          final min = density == UiDensity.comfortable ? 48.0 : 40.0;
          for (final k in [
            'bearings_trueOnly',
            'bearings_magnetic',
            'bearings_both',
            'variation_auto',
            'variation_manual',
            'loadModelFile',
          ]) {
            final r = tester.getRect(find.byKey(Key(k)));
            expect(r.height, greaterThanOrEqualTo(min), reason: k);
            expect(r.width, greaterThanOrEqualTo(min), reason: k);
          }
          expect(tester.takeException(), isNull);
        });
      }
    }

    testWidgets('variation_hidden_for_true_bearings', (tester) async {
      api.manual = 2;
      await pump(tester, bearing: BearingMode.trueOnly);
      expect(find.byKey(const Key('variation_auto')), findsNothing);
      expect(find.byKey(const Key('manualVarField')), findsNothing);
      expect(find.byKey(const Key('modelLine')), findsNothing);
      expect(find.byKey(const Key('loadModelFile')), findsNothing);
      for (final b in [BearingMode.magnetic, BearingMode.both]) {
        bearings.value = b;
        await tester.pump();
        expect(find.byKey(const Key('variation_auto')), findsOneWidget);
        expect(find.byKey(const Key('manualVarField')), findsOneWidget);
        // Manual: the model and file buttons are only under Automatic.
        expect(find.byKey(const Key('modelLine')), findsNothing);
        expect(find.byKey(const Key('loadModelFile')), findsNothing);
      }
      bearings.value = BearingMode.trueOnly;
      await tester.pump();
      expect(find.byKey(const Key('variation_auto')), findsNothing);
    });

    testWidgets('choosing_a_bearing_mode_calls_back', (tester) async {
      await pump(tester);
      final both = find.byKey(const Key('bearings_both'));
      await show(tester, both);
      await tester.tap(both);
      await tester.pump();
      expect(bearingsSet, [BearingMode.both]);
      expect(segmentChosen(tester, 'bearings_both'), isTrue);
    });

    testWidgets('shows_a_saved_manual_value', (tester) async {
      api.manual = -3.5;
      await pump(tester);
      expect(find.text('Variation'), findsOneWidget);
      // Manual: no model line and no file buttons.
      expect(find.byKey(const Key('modelLine')), findsNothing);
      expect(find.byKey(const Key('loadModelFile')), findsNothing);
      expect(
        tester
            .widget<TextField>(
              find.descendant(
                of: find.byKey(const Key('manualVarField')),
                matching: find.byType(TextField),
              ),
            )
            .controller!
            .text,
        '3.5 W',
      );
    });

    testWidgets('file_error_is_shown', (tester) async {
      api.modelInfo = const ModelInfoDto(
        name: 'WMM-2025',
        epoch: 2025.0,
        coefDate: '',
        validToYear: 2030.0,
        fromFile: false,
        fileError: '/data/WMM.COF: not a WMM file',
      );
      await pump(tester);
      expect(find.text('/data/WMM.COF: not a WMM file'), findsOneWidget);
    });

    for (final (text, want) in [
      ('3.5 W', -3.5),
      ('3.5W', -3.5),
      ('-3.5', -3.5),
      ('2 E', 2.0),
      ('2.0E', 2.0),
      ('2,5 e', 2.5),
    ]) {
      testWidgets('manual_variation_saves_on_leave_${text}_$want', (
        tester,
      ) async {
        await pump(tester);
        final manual = find.byKey(const Key('variation_manual'));
        await show(tester, manual);
        await tester.tap(manual);
        await tester.pump();
        await tester.enterText(find.byKey(const Key('manualVarField')), text);
        await tester.testTextInput.receiveAction(TextInputAction.done);
        await tester.pump();
        expect(api.manualVarSet, [want]);
        expect(find.text('Variation'), findsOneWidget);
        expect(find.text('Saved'), findsOneWidget);
        expect(find.byKey(const Key('manualVarSet')), findsNothing);
      });
    }

    testWidgets('unreadable_manual_value_calls_nothing', (tester) async {
      await pump(tester);
      final manual = find.byKey(const Key('variation_manual'));
      await show(tester, manual);
      await tester.tap(manual);
      await tester.pump();
      for (final bad in [
        'abc',
        '3.5 N',
        '1e2 E',
        '200 E',
        '3..5 W',
        '-3.5 W',
      ]) {
        await tester.enterText(find.byKey(const Key('manualVarField')), bad);
        await tester.testTextInput.receiveAction(TextInputAction.done);
        await tester.pump();
        expect(
          find.text(
            'Type the variation in degrees, like 3.5 W or 2 E (0 to 180).',
          ),
          findsOneWidget,
          reason: bad,
        );
      }
      expect(api.manualVarSet, isEmpty);
    });

    testWidgets('engine_refusal_of_manual_value_is_shown', (tester) async {
      api.failSetManualVar = const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'variation must be a number from -180 to 180',
      );
      await pump(tester);
      final manual = find.byKey(const Key('variation_manual'));
      await show(tester, manual);
      await tester.tap(manual);
      await tester.pump();
      await tester.enterText(find.byKey(const Key('manualVarField')), '3 E');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(
        find.text('variation must be a number from -180 to 180'),
        findsOneWidget,
      );
    });

    testWidgets('unexpected_error_on_set_is_shown_not_thrown', (tester) async {
      api.failSetManualVar = StateError('boom');
      await pump(tester);
      final manual = find.byKey(const Key('variation_manual'));
      await show(tester, manual);
      await tester.tap(manual);
      await tester.pump();
      await tester.enterText(find.byKey(const Key('manualVarField')), '3 E');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(tester.takeException(), isNull);
      expect(find.byType(TextField), findsWidgets);
      expect(api.manualVarSet, isEmpty);
      expect(find.text('Saved'), findsNothing);
      expect(find.textContaining('boom'), findsOneWidget);
    });

    testWidgets('unexpected_error_on_automatic_is_shown_not_thrown', (
      tester,
    ) async {
      api.manual = 2;
      api.failSetManualVar = StateError('boom');
      await pump(tester);
      final auto = find.byKey(const Key('variation_auto'));
      await show(tester, auto);
      await tester.tap(auto);
      await tester.pump();
      expect(tester.takeException(), isNull);
      expect(find.byKey(const Key('manualVarError')), findsOneWidget);
    });

    testWidgets('automatic_clears_the_manual_value', (tester) async {
      api.manual = 2;
      await pump(tester);
      final auto = find.byKey(const Key('variation_auto'));
      await show(tester, auto);
      await tester.tap(auto);
      await tester.pump();
      expect(api.manualVarSet, [null]);
      expect(find.text('Variation'), findsOneWidget);
      expect(find.byKey(const Key('modelLine')), findsOneWidget);
    });

    testWidgets('load_file_passes_the_picked_path', (tester) async {
      platform.pickedFile = '/home/me/WMM.COF';
      await pump(tester);
      final load = find.byKey(const Key('loadModelFile'));
      await show(tester, load);
      await tester.tap(load);
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.loadedModels, ['/home/me/WMM.COF']);
      expect(find.byKey(const Key('removeModelFile')), findsOneWidget);
    });

    testWidgets('cancelled_picker_loads_nothing', (tester) async {
      platform.pickedFile = null;
      await pump(tester);
      final load = find.byKey(const Key('loadModelFile'));
      await show(tester, load);
      await tester.tap(load);
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.loadedModels, isEmpty);
    });

    testWidgets('missing_picker_says_so', (tester) async {
      platform.pickerMissing = true;
      await pump(tester);
      final load = find.byKey(const Key('loadModelFile'));
      await show(tester, load);
      await tester.tap(load);
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.byKey(const Key('modelError')), findsOneWidget);
      expect(api.loadedModels, isEmpty);
    });

    testWidgets('bad_file_shows_its_message', (tester) async {
      platform.pickedFile = '/x/bad.COF';
      api.failLoadModel = const BridgeError(
        kind: BridgeErrorKind.badFile,
        message: '/x/bad.COF: not a WMM file',
      );
      await pump(tester);
      final load = find.byKey(const Key('loadModelFile'));
      await show(tester, load);
      await tester.tap(load);
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.text('/x/bad.COF: not a WMM file'), findsOneWidget);
      expect(find.text('Magnetic model, valid to 31 Dec 2029'), findsOneWidget);
    });

    testWidgets('remove_file_only_when_a_file_is_in_use', (tester) async {
      api.modelInfo = const ModelInfoDto(
        name: 'WMM-2025',
        epoch: 2025.0,
        coefDate: '',
        validToYear: 2030.0,
        fromFile: true,
      );
      await pump(tester);
      final remove = find.byKey(const Key('removeModelFile'));
      await show(tester, remove);
      expect(find.text('From your own file'), findsOneWidget);
      await tester.tap(remove);
      await tester.pump(const Duration(milliseconds: 100));
      expect(api.removedModels, 1);
      expect(find.byKey(const Key('removeModelFile')), findsNothing);
    });

    testWidgets('night_section_has_no_white', (tester) async {
      api.modelInfo = const ModelInfoDto(
        name: 'WMM-2025',
        epoch: 2025.0,
        coefDate: '',
        validToYear: 2030.0,
        fromFile: true,
        fileError: 'x',
      );
      api.manual = 1;
      await pump(tester, mode: ColourModeDto.night);
      const white = Color(0xFFFFFFFF);
      final section = find.byKey(const Key('magneticSection'));
      expect(section, findsOneWidget);
      for (final t in tester.widgetList<RichText>(
        find.descendant(of: section, matching: find.byType(RichText)),
      )) {
        expect(t.text.style?.color, isNot(white), reason: '${t.text}');
      }
      for (final e
          in find
              .descendant(of: section, matching: find.byType(Icon))
              .evaluate()) {
        final icon = e.widget as Icon;
        expect(icon.color ?? IconTheme.of(e).color, isNot(white));
      }
      for (final e
          in find
              .descendant(of: section, matching: find.byType(Material))
              .evaluate()) {
        expect((e.widget as Material).color, isNot(white));
      }
    });
  });

  group('warning colour', () {
    test('night_is_red_only', () {
      final c = DhruvaTheme.of(ColourModeDto.night).extension<DhruvaColors>()!;
      expect(c.warning.g, 0);
      expect(c.warning.b, 0);
      expect(c.warning.r, greaterThan(nightRed.r));
    });
    test('day_and_dusk_differ_from_text', () {
      for (final m in [ColourModeDto.day, ColourModeDto.dusk]) {
        final t = DhruvaTheme.of(m);
        expect(
          t.extension<DhruvaColors>()!.warning,
          isNot(t.colorScheme.onSurface),
        );
      }
    });
  });
}

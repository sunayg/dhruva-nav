// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/app.dart';
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';
import 'fakes/test_view.dart';

/// Records every setActiveChartGroup call.
class _Api extends FakeEngineApi {
  final setCalls = <String?>[];
  BridgeError? failSet;

  @override
  Future<void> setActiveChartGroup(String? id) async {
    setCalls.add(id);
    if (failSet != null) throw failSet!;
    await super.setActiveChartGroup(id);
  }
}

ChartGroupDto group(String id, String name) =>
    ChartGroupDto(id: id, name: name, elements: const []);

ChartInfoDto chartAround(String path, double lat, double lon) => ChartInfoDto(
  path: path,
  name: path.split('/').last,
  kind: ChartKindDto.bsb,
  south: lat - 1,
  west: lon - 1,
  north: lat + 1,
  east: lon + 1,
  scale: 50000,
);

void main() {
  late _Api api;

  setUp(() {
    api = _Api();
    api.groups.addAll([group('g1', 'West coast'), group('g2', 'Islands')]);
  });
  tearDown(() => api.close());

  Future<void> pumpApp(WidgetTester tester) async {
    await tester.pumpWidget(DhruvaApp(initialChartView: testView, api: api));
    await tester.pump(const Duration(milliseconds: 100));
  }

  final button = find.byKey(const Key('groupButton'));

  Future<void> openSheet(WidgetTester tester) async {
    await tester.tap(button);
    await tester.pumpAndSettle();
  }

  testWidgets('button_shows_current_group', (tester) async {
    api.activeGroup = 'g1';
    await pumpApp(tester);
    expect(
      find.descendant(of: button, matching: find.text('West coast')),
      findsOneWidget,
    );
    expect(tester.getSize(button).height, greaterThanOrEqualTo(48));

    api.activeGroup = null;
    api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      find.descendant(of: button, matching: find.text('All charts')),
      findsOneWidget,
    );
  });

  testWidgets('choosing_group_sets_engine', (tester) async {
    await pumpApp(tester);
    await openSheet(tester);
    expect(find.text('All charts'), findsWidgets);
    expect(find.byKey(const Key('groupChoice_all')), findsOneWidget);
    expect(find.byKey(const Key('groupCurrent_all')), findsOneWidget);

    // With no chart here, "All charts" also shows a "Get charts" button, so
    // the rows below it start off the 800 x 600 test screen: scroll first,
    // as a person would.
    await tester.ensureVisible(find.byKey(const Key('groupChoice_g2')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('groupChoice_g2')));
    await tester.pumpAndSettle();
    expect(api.setCalls, ['g2']);
    expect(api.activeGroup, 'g2');
    expect(
      find.descendant(of: button, matching: find.text('Islands')),
      findsOneWidget,
    );

    // The group already active: nothing is sent.
    await openSheet(tester);
    expect(find.byKey(const Key('groupCurrent_g2')), findsOneWidget);
    await tester.tap(find.byKey(const Key('groupChoice_g2')));
    await tester.pumpAndSettle();
    expect(api.setCalls, ['g2']);
  });

  testWidgets('switch_to_group_with_no_cover_shows_message', (tester) async {
    // Home (Mumbai) is covered by "All charts" but not by Islands.
    api.chartList = [
      chartAround('/c/west/a.kap', 18.92, 72.83),
      chartAround('/c/isl/b.kap', -4, 55),
    ];
    api.groups[0] = ChartGroupDto(
      id: 'g1',
      name: 'West coast',
      elements: [GroupElementDto(path: '/c/west', excluded: const [])],
    );
    api.groups[1] = ChartGroupDto(
      id: 'g2',
      name: 'Islands',
      elements: [GroupElementDto(path: '/c/isl', excluded: const [])],
    );
    await pumpApp(tester);

    await openSheet(tester);
    await tester.tap(find.byKey(const Key('groupChoice_g1')));
    await tester.pumpAndSettle();
    expect(find.textContaining('No charts in'), findsNothing);

    await openSheet(tester);
    await tester.tap(find.byKey(const Key('groupChoice_g2')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('No charts in Islands cover this area'), findsOneWidget);
    final bar = tester.widget<SnackBar>(find.byType(SnackBar));
    expect(bar.duration, const Duration(seconds: 4));
  });

  testWidgets('number_keys_switch_group', (tester) async {
    await pumpApp(tester);
    await tester.sendKeyEvent(LogicalKeyboardKey.digit2);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.activeGroup, 'g2');

    await tester.sendKeyEvent(LogicalKeyboardKey.numpad1);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.activeGroup, 'g1');

    // No group 5: nothing happens.
    api.setCalls.clear();
    await tester.sendKeyEvent(LogicalKeyboardKey.digit5);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.setCalls, isEmpty);
    expect(api.activeGroup, 'g1');

    await tester.sendKeyEvent(LogicalKeyboardKey.digit0);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.activeGroup, isNull);

    // Already "All charts": no engine call.
    api.setCalls.clear();
    await tester.sendKeyEvent(LogicalKeyboardKey.numpad0);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.setCalls, isEmpty);
  });

  testWidgets('number_keys_ignored_while_sheet_is_open', (tester) async {
    await pumpApp(tester);
    await openSheet(tester);
    await tester.sendKeyEvent(LogicalKeyboardKey.digit1);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.setCalls, isEmpty);
  });

  testWidgets('button_shows_all_after_active_group_deleted', (tester) async {
    api.activeGroup = 'g1';
    await pumpApp(tester);
    expect(
      find.descendant(of: button, matching: find.text('West coast')),
      findsOneWidget,
    );
    api.deleteChartGroup('g1'); // As Settings does; sends chartsChanged.
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      find.descendant(of: button, matching: find.text('All charts')),
      findsOneWidget,
    );

    // A rename, too.
    api.saveChartGroup(group('g2', 'Atolls'));
    api.activeGroup = 'g2';
    api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      find.descendant(of: button, matching: find.text('Atolls')),
      findsOneWidget,
    );
  });

  testWidgets('engine_error_on_switch_rereads_and_does_not_crash', (
    tester,
  ) async {
    await pumpApp(tester);
    await openSheet(tester);
    // The group is deleted behind the sheet's back.
    api.groups.removeWhere((g) => g.id == 'g2');
    await tester.tap(find.byKey(const Key('groupChoice_g2')));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(api.activeGroup, isNull);
    await openSheet(tester);
    expect(find.byKey(const Key('groupChoice_g2')), findsNothing);
  });

  testWidgets('night_mode_group_sheet_has_no_white', (tester) async {
    const white = Color(0xFFFFFFFF);
    api.activeGroup = 'g1';
    await pumpApp(tester);
    final mode = find.byKey(const Key('colourModeButton'));
    await tester.tap(mode);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    await tester.tap(mode);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));

    await openSheet(tester);
    final sheet = find.byKey(const Key('groupSheet'));
    expect(sheet, findsOneWidget);
    final texts = tester.widgetList<RichText>(
      find.descendant(of: sheet, matching: find.byType(RichText)),
    );
    expect(texts, isNotEmpty);
    for (final t in texts) {
      expect(t.text.style?.color, isNot(white), reason: '"${t.text}"');
    }
    for (final e
        in find.descendant(of: sheet, matching: find.byType(Icon)).evaluate()) {
      final icon = e.widget as Icon;
      expect(icon.color ?? IconTheme.of(e).color, isNot(white));
    }
    final material = tester.widget<Material>(
      find
          .descendant(
            of: find.byType(BottomSheet),
            matching: find.byType(Material),
          )
          .first,
    );
    expect(material.color, isNot(white));
    // The button itself.
    for (final t in tester.widgetList<RichText>(
      find.descendant(of: button, matching: find.byType(RichText)),
    )) {
      expect(t.text.style?.color, isNot(white));
    }
  });

  for (final ui in const [UiSize.comfortable, UiSize.compact]) {
    testWidgets('short_screen_group_button_drops_name_${ui.name}', (
      tester,
    ) async {
      api.activeGroup = 'g2';
      tester.view.physicalSize = const Size(320, 480);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      api.simulating.value = true;
      final gps = ValueNotifier<String?>('Location is off');
      await tester.pumpWidget(
        DhruvaApp(
          initialChartView: testView,
          api: api,
          gpsOff: gps,
          initialSize: ui,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      if (ui == UiSize.comfortable) {
        // Too short for one column: the name moves to the tooltip.
        expect(find.byTooltip('Chart group: Islands'), findsOneWidget);
        expect(
          find.descendant(of: button, matching: find.text('Islands')),
          findsNothing,
        );
      }
      await openSheet(tester);
      // The sheet is at most half the screen: scroll to the current row.
      await tester.scrollUntilVisible(
        find.byKey(const Key('groupCurrent_g2')),
        50,
        scrollable: find
            .descendant(
              of: find.byKey(const Key('groupSheet')),
              matching: find.byType(Scrollable),
            )
            .first,
      );
      expect(find.byKey(const Key('groupCurrent_g2')), findsOneWidget);

      // On a tall screen the name shows on the button.
      tester.view.physicalSize = const Size(800, 1200);
      await tester.tapAt(const Offset(10, 10));
      await tester.pumpAndSettle();
      expect(
        find.descendant(of: button, matching: find.text('Islands')),
        findsOneWidget,
      );
    });
  }

  for (final ui in const [UiSize.comfortable, UiSize.compact]) {
    for (final linux in const [false, true]) {
      for (final size in const [
        Size(360, 640),
        Size(640, 360),
        Size(320, 480),
      ]) {
        testWidgets('small_viewport_${size.width.toInt()}x'
            '${size.height.toInt()}_${ui.name}${linux ? '_on_linux' : ''}_'
            'with_banners_does_not_overflow', (tester) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
          }
          tester.view.physicalSize = size;
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          api.simulating.value = true;
          final gps = ValueNotifier<String?>('Location is off');
          await tester.pumpWidget(
            DhruvaApp(
              initialChartView: testView,
              api: api,
              gpsOff: gps,
              initialSize: ui,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          expect(tester.takeException(), isNull);
          // The SIMULATOR banner and the GPS-off strip still show.
          expect(find.byType(SimulatorBanner), findsOneWidget);
          expect(find.byKey(const Key('gpsOffBanner')), findsOneWidget);
          final min = ui == UiSize.compact ? 40.0 : 48.0;
          final screen = Offset.zero & size;
          for (final k in const [
            'groupButton',
            'menuButton',
            'colourModeButton',
            'centreButton',
          ]) {
            final f = find.byKey(Key(k));
            expect(f, findsOneWidget, reason: k);
            final r = tester.getRect(f);
            expect(r.shortestSide, greaterThanOrEqualTo(min), reason: k);
            // Wholly on screen, not only below the top edge.
            expect(
              screen.contains(r.topLeft) &&
                  r.right <= size.width &&
                  r.bottom <= size.height,
              isTrue,
              reason: '$k $r',
            );
          }
          await openSheet(tester);
          expect(tester.takeException(), isNull);
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }
  }
}

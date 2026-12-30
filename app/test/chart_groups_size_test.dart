// SPDX-License-Identifier: GPL-3.0-or-later

// The chart group pages, the chart list, the Settings rows and the group
// button and sheet in both UI sizes: they render without overflow, every
// tap target meets the floor (40 in Compact, 48 in Comfortable), and the
// sizes come from DhruvaSizes.

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_group_edit_screen.dart';
import 'package:dhruva/settings/chart_groups_screen.dart';
import 'package:dhruva/settings/charts_list_screen.dart';
import 'package:dhruva/settings/chart_settings_page.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/settings_deps.dart';

ChartInfoDto chartAt(String path, {int scale = 50000}) => ChartInfoDto(
  path: path,
  name: path.split('/').last.split('.').first,
  kind: ChartKindDto.bsb,
  south: 0,
  west: 0,
  north: 1,
  east: 1,
  scale: scale,
);

double floorFor(UiDensity d) => d == UiDensity.compact ? 40 : 48;

UiSize sizeFor(UiDensity d) =>
    d == UiDensity.compact ? UiSize.compact : UiSize.comfortable;

/// Every tap target on screen is at least [min] square.
void expectTargetsAtLeast(WidgetTester tester, double min, String where) {
  final view = tester.view.physicalSize / tester.view.devicePixelRatio;
  final screen = Offset.zero & view;
  final targets = [
    ...find.byType(ButtonStyleButton).evaluate(),
    ...find.byType(IconButton).evaluate(),
    ...find.byType(FloatingActionButton).evaluate(),
    ...find.byType(Checkbox).evaluate(),
    ...find.byType(Switch).evaluate(),
    ...find.byType(Slider).evaluate(),
    ...find.byType(ListTile).evaluate(),
    ...find.byType(InkWell).evaluate(),
  ];
  expect(targets, isNotEmpty, reason: where);
  for (final e in targets) {
    final rect = tester.getRect(find.byElementPredicate((x) => x == e));
    // Rows scrolled out of a list are not targets just now.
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

  setUp(() {
    api = FakeEngineApi();
    api.dirs = ['/c'];
    api.chartList = [
      chartAt('/c/A/a1.kap'),
      chartAt('/c/A/B/b1.kap'),
      chartAt(
        '/c/A/B/a_chart_with_a_really_very_long_name_that_will_not_fit.kap',
        scale: 1234567890,
      ),
      chartAt('/c/one.kap'),
    ];
    api.groups.addAll([
      const ChartGroupDto(
        id: 'g1',
        name: 'A group with a name too long for one line on a phone',
        elements: [GroupElementDto(path: '/c', excluded: [])],
      ),
      const ChartGroupDto(id: 'g2', name: 'Islands', elements: []),
    ]);
  });
  tearDown(() => api.close());

  Future<void> pumpIn(
    WidgetTester tester,
    UiDensity density,
    Widget home, {
    Size view = const Size(800, 1600),
    ColourModeDto mode = ColourModeDto.day,
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: home,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      final name = '${density.name}${linux ? '_on_linux' : ''}';
      final min = floorFor(density);

      void asLinux() {
        if (!linux) return;
        debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        addTearDown(() => debugDefaultTargetPlatformOverride = null);
      }

      testWidgets('groups_page_$name', (tester) async {
        asLinux();
        for (final view in const [Size(800, 1600), Size(360, 640)]) {
          await pumpIn(
            tester,
            density,
            ChartGroupsScreen(api: api),
            view: view,
          );
          expect(tester.takeException(), isNull, reason: '$view');
          expectTargetsAtLeast(tester, min, 'groups $view');
          final sizes = DhruvaSizes.of(
            tester.element(find.byKey(const Key('newGroupButton'))),
          );
          expect(sizes, DhruvaSizes.forDensity(density));
          expect(
            tester.getSize(find.byKey(const Key('newGroupButton'))).height,
            sizes.button,
          );
          expect(
            tester.getSize(find.byKey(const Key('renameGroup_g2'))),
            Size(sizes.button, sizes.button),
          );
          expect(
            tester.getSize(find.byKey(const Key('editGroup_g2'))).height,
            greaterThanOrEqualTo(sizes.tile),
          );
        }
        // The name dialog's buttons.
        await tester.tap(find.byKey(const Key('renameGroup_g2')));
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        final sizes = DhruvaSizes.forDensity(density);
        for (final k in ['cancelButton', 'okButton']) {
          final s = tester.getSize(find.byKey(Key(k)));
          expect(s.height, greaterThanOrEqualTo(min), reason: k);
          // Comfortable on Linux keeps the desktop's visual density, which
          // takes 8 px off a dialog button (as in main's own dialogs).
          if (!linux || density == UiDensity.compact) {
            if (k == 'chartDetailSlider') {
              expect(s.height, sizes.button, reason: k);
            } else {
              expect(s.height, greaterThanOrEqualTo(sizes.button), reason: k);
            }
            expect(s.width, greaterThanOrEqualTo(sizes.buttonMinWidth));
          }
        }
        debugDefaultTargetPlatformOverride = null;
      });

      testWidgets('groups_page_auto_$name', (tester) async {
        asLinux();
        api.autoGroups = [
          const ChartGroupDto(
            id: 'auto:/c/A',
            name: 'A',
            elements: [GroupElementDto(path: '/c/A', excluded: [])],
          ),
          const ChartGroupDto(
            id: 'auto:/c/long',
            name: 'A folder with a name far too long for one line on a phone',
            elements: [GroupElementDto(path: '/c/long', excluded: [])],
          ),
        ];
        for (final view in const [Size(800, 1600), Size(360, 640)]) {
          await pumpIn(
            tester,
            density,
            ChartGroupsScreen(api: api),
            view: view,
          );
          await tester.scrollUntilVisible(
            find.byKey(const Key('copyAutoGroup_auto:/c/long')),
            100,
            scrollable: find.byType(Scrollable).first,
          );
          expect(tester.takeException(), isNull, reason: '$view');
          expectTargetsAtLeast(tester, min, 'auto groups $view');
          final sizes = DhruvaSizes.forDensity(density);
          for (final id in ['auto:/c/A', 'auto:/c/long']) {
            expect(
              tester.getSize(find.byKey(Key('copyAutoGroup_$id'))).height,
              // Linux keeps the desktop's visual density (8 px off).
              greaterThanOrEqualTo(linux ? min : sizes.button),
              reason: id,
            );
            expect(
              tester.getSize(find.byKey(Key('copyAutoGroup_$id'))).width,
              greaterThanOrEqualTo(min),
              reason: id,
            );
          }
          expect(
            tester.getSize(find.byKey(const Key('autoGroupsSwitch'))).height,
            // Comfortable on Linux keeps the desktop's visual density,
            // which takes 8 px off a tile: the floor is what holds.
            greaterThanOrEqualTo(min),
          );
        }
        debugDefaultTargetPlatformOverride = null;
      });

      testWidgets('group_editor_$name', (tester) async {
        asLinux();
        for (final view in const [Size(800, 1600), Size(360, 640)]) {
          await pumpIn(
            tester,
            density,
            ChartGroupEditScreen(api: api, group: api.groups.first),
            view: view,
          );
          // Open every folder, so the deepest rows show too.
          for (final path in ['/c', '/c/A', '/c/A/B']) {
            final open = find.byKey(Key('open_$path'));
            if (open.evaluate().isEmpty) continue;
            final icon = tester.widget<IconButton>(open);
            if ((icon.tooltip ?? '').startsWith('Open')) {
              await tester.tap(open);
              await tester.pump();
            }
          }
          expect(tester.takeException(), isNull, reason: '$view');
          expectTargetsAtLeast(tester, min, 'editor $view');
          final sizes = DhruvaSizes.forDensity(density);
          final tick = find.byKey(const Key('tick_/c/A/B'));
          expect(tick, findsOneWidget);
          final box = tester.getSize(
            find.ancestor(of: tick, matching: find.byType(SizedBox)).first,
          );
          expect(box, Size(sizes.smallButton, sizes.smallButton));
          final row = tester.getSize(
            find.ancestor(of: tick, matching: find.byType(InkWell)).first,
          );
          expect(row.height, greaterThanOrEqualTo(sizes.treeRow));
          // One indent per level.
          final a = tester.getTopLeft(find.byKey(const Key('tick_/c/A')));
          final b = tester.getTopLeft(tick);
          expect(b.dx - a.dx, sizes.treeIndent);
        }
        debugDefaultTargetPlatformOverride = null;
      });

      testWidgets('chart_list_$name', (tester) async {
        asLinux();
        for (final view in const [Size(800, 1600), Size(360, 640)]) {
          await pumpIn(tester, density, ChartsListScreen(api: api), view: view);
          expect(tester.takeException(), isNull, reason: '$view');
          expectTargetsAtLeast(tester, min, 'chart list $view');
          final sizes = DhruvaSizes.forDensity(density);
          final sw = find.byKey(const Key('show_/c/one.kap'));
          final item = find.ancestor(of: sw, matching: find.byType(InkWell));
          expect(tester.getSize(item.first).height, sizes.chartListItem);
        }
        debugDefaultTargetPlatformOverride = null;
      });

      testWidgets('settings_chart_rows_$name', (tester) async {
        asLinux();
        final watch = AnchorWatch(
          api: api,
          hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
        )..start();
        addTearDown(watch.dispose);
        for (final view in const [Size(800, 1600), Size(360, 1600)]) {
          await pumpIn(
            tester,
            density,
            ChartSettingsPage(
              deps: settingsDeps(
                api: api,
                watch: watch,
                size: ValueNotifier(sizeFor(density)),
              ),
            ),
            view: view,
          );
          // The page keeps its scroll offset from the last view: start at
          // the top, as the rows below are looked for by scrolling down.
          tester
              .state<ScrollableState>(find.byType(Scrollable).first)
              .position
              .jumpTo(0);
          await tester.pump();
          final sizes = DhruvaSizes.forDensity(density);
          for (final k in [
            'chartGroupsButton',
            'chartListButton',
            'chartDetailSlider',
          ]) {
            final f = find.byKey(Key(k));
            await tester.scrollUntilVisible(
              f,
              200,
              scrollable: find.byType(Scrollable).first,
            );
            final s = tester.getSize(f);
            if (k == 'chartDetailSlider') {
              expect(s.height, sizes.button, reason: k);
            } else {
              expect(s.height, greaterThanOrEqualTo(sizes.button), reason: k);
            }
            expect(s.height, greaterThanOrEqualTo(min), reason: k);
            expect(s.width, greaterThanOrEqualTo(min), reason: k);
          }
          // Only this branch's rows: the rest of Settings is main's.
          expect(tester.takeException(), isNull, reason: '$view');
        }
        debugDefaultTargetPlatformOverride = null;
      });

      testWidgets('group_button_and_sheet_$name', (tester) async {
        asLinux();
        api.activeGroup = 'g1';
        for (final mode in ColourModeDto.values) {
          tester.view.physicalSize = const Size(800, 600);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            DhruvaApp(
              api: api,
              initialSize: sizeFor(density),
              initialMode: mode,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          final button = find.byKey(const Key('groupButton'));
          final sizes = DhruvaSizes.of(tester.element(button));
          expect(sizes, DhruvaSizes.forDensity(density));
          final r = tester.getRect(button);
          expect(r.height, greaterThanOrEqualTo(min), reason: mode.name);
          if (sizes.isCompact) {
            // As tall as the toolbar is wide.
            expect(r.height, sizes.fab);
          }
          expect(tester.takeException(), isNull);
          expectTargetsAtLeast(tester, min, 'chart ${mode.name}');

          await tester.tap(button);
          await tester.pumpAndSettle();
          final sheet = find.byKey(const Key('groupSheet'));
          expect(sheet, findsOneWidget);
          expect(tester.takeException(), isNull);
          // The groups are one tap down.
          final showing = find.byKey(const Key('showingRow'));
          expect(tester.getSize(showing).height, greaterThanOrEqualTo(min));
          await tester.tap(showing);
          await tester.pumpAndSettle();
          for (final k in ['all', 'g1', 'g2']) {
            final row = find.byKey(Key('groupChoice_$k'));
            expect(
              tester.getSize(row).height,
              greaterThanOrEqualTo(sizes.sheetRow),
              reason: k,
            );
            expect(tester.getSize(row).height, greaterThanOrEqualTo(min));
          }
          if (mode == ColourModeDto.night) {
            const white = Color(0xFFFFFFFF);
            for (final scope in [sheet, button]) {
              for (final t in tester.widgetList<RichText>(
                find.descendant(of: scope, matching: find.byType(RichText)),
              )) {
                expect(t.text.style?.color, isNot(white), reason: '${t.text}');
              }
              for (final e
                  in find
                      .descendant(of: scope, matching: find.byType(Icon))
                      .evaluate()) {
                final icon = e.widget as Icon;
                expect(icon.color ?? IconTheme.of(e).color, isNot(white));
              }
            }
            for (final e
                in find
                    .descendant(of: button, matching: find.byType(Material))
                    .evaluate()) {
              expect((e.widget as Material).color, isNot(white));
            }
          }
          await tester.ensureVisible(find.byKey(const Key('groupChoice_g2')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('groupChoice_g2')));
          await tester.pumpAndSettle();
          expect(api.activeGroup, 'g2');
          api.activeGroup = 'g1';
        }
        debugDefaultTargetPlatformOverride = null;
      });
    }
  }
}

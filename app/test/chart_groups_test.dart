// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/alarm/alarm_hub.dart';
import 'package:dhruva/anchor/anchor_watch.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/chart_group_edit_screen.dart';
import 'package:dhruva/settings/settings_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'helpers/open_settings_row.dart';

ChartInfoDto chartAt(
  String path, {
  ChartKindDto kind = ChartKindDto.bsb,
  int scale = 50000,
}) => ChartInfoDto(
  path: path,
  name: path.split('/').last.split('.').first,
  kind: kind,
  south: 0,
  west: 0,
  north: 1,
  east: 1,
  scale: scale,
);

GroupElementDto el(String path, [List<String> excluded = const []]) =>
    GroupElementDto(path: path, excluded: excluded);

/// Elements as [path, excluded] lists, which `equals` compares deeply.
List<List<Object>> shape(List<GroupElementDto> es) => [
  for (final e in es) [e.path, List.of(e.excluded)],
];

void main() {
  late FakeEngineApi api;
  late AnchorWatch watch;

  setUp(() {
    api = FakeEngineApi();
    watch = AnchorWatch(
      api: api,
      hub: AlarmHub(service: FakeAlarmService(), player: FakeAlarmPlayer()),
    )..start();
  });
  tearDown(() {
    watch.dispose();
    api.close();
  });

  Future<void> pumpSettings(
    WidgetTester tester, {
    ColourModeDto theme = ColourModeDto.day,
    UiDensity density = UiDensity.comfortable,
  }) async {
    tester.view.physicalSize = const Size(800, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(theme, density: density),
        home: SettingsScreen(
          api: api,
          watch: watch,
          mode: ValueNotifier(theme),
          size: ValueNotifier(UiSize.auto),
          onSizeChanged: (_) {},
          mapCentre: () => const LatLng(10.5, 70.25),
          platform: FakeSettingsPlatform(),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await openSettingsRow(tester, 'charts');
  }

  Future<void> tapKey(WidgetTester tester, Key key) async {
    await tester.ensureVisible(find.byKey(key));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(key));
    await tester.pumpAndSettle();
  }

  /// The Groups row shows once there is a chart.
  Future<void> openGroups(WidgetTester tester) async {
    if (api.chartList.isEmpty) {
      api
        ..dirs = ['/c']
        ..chartList = [chartAt('/c/A/a1.kap')];
      api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
      await tester.pumpAndSettle();
    }
    await tapKey(tester, const Key('chartGroupsButton'));
  }

  Future<void> back(WidgetTester tester) =>
      tapKey(tester, const Key('backButton'));

  bool ticked(WidgetTester tester, String path) =>
      tester.widget<Checkbox>(find.byKey(Key('tick_$path'))).value ?? false;

  testWidgets('create_group_and_add_folder', (tester) async {
    api.dirs = ['/c'];
    api.chartList = [
      chartAt('/c/base.shp', kind: ChartKindDto.basemap),
      chartAt('/c/A/a1.kap'),
      chartAt('/c/A/a2.kap'),
      chartAt('/c/B/b1.kap'),
    ];
    await pumpSettings(tester);
    await openGroups(tester);
    expect(
      find.text(
        'A group shows only some of your charts, for one trip or area.',
      ),
      findsOneWidget,
    );

    await tapKey(tester, const Key('newGroupButton'));
    expect(find.text('Create'), findsOneWidget);
    await tester.enterText(find.byKey(const Key('nameField')), 'Coast');
    await tapKey(tester, const Key('okButton'));

    // The new group opens in the editor.
    expect(api.groups.single.name, 'Coast');
    expect(find.text('0 charts in this group'), findsOneWidget);
    // Base maps are not in the tree.
    expect(find.byKey(const Key('tick_/c/base.shp')), findsNothing);

    await tapKey(tester, const Key('tick_/c/A'));
    expect(ticked(tester, '/c/A'), isTrue);
    expect(ticked(tester, '/c/A/a1.kap'), isTrue);
    expect(ticked(tester, '/c/B/b1.kap'), isFalse);
    expect(find.text('2 charts in this group'), findsOneWidget);

    await back(tester);
    expect(shape(api.groups.single.elements), [
      ['/c/A', <String>[]],
    ]);
    // Back on the list, the group is there.
    expect(find.text('Coast'), findsOneWidget);
  });

  testWidgets('untick_subfolder_adds_exclusion', (tester) async {
    api.dirs = ['/c'];
    api.chartList = [
      chartAt('/c/A/a1.kap'),
      chartAt('/c/A/B/b1.kap'),
      chartAt('/c/A/B/b2.kap'),
      chartAt('/c/one.kap'),
    ];
    api.groups.add(const ChartGroupDto(id: 'g1', name: 'West', elements: []));
    await pumpSettings(tester);
    await openGroups(tester);
    await tapKey(tester, const Key('editGroup_g1'));

    await tapKey(tester, const Key('tick_/c'));
    expect(find.text('4 charts in this group'), findsOneWidget);
    await tapKey(tester, const Key('tick_/c/A/B'));
    expect(ticked(tester, '/c/A/B'), isFalse);
    expect(ticked(tester, '/c/A/B/b1.kap'), isFalse);
    expect(ticked(tester, '/c/A/a1.kap'), isTrue);
    await tapKey(tester, const Key('tick_/c/one.kap'));
    expect(find.text('1 chart in this group'), findsOneWidget);
    // Re-ticking an excluded item removes the exclusion.
    await tapKey(tester, const Key('tick_/c/one.kap'));
    expect(find.text('2 charts in this group'), findsOneWidget);

    await back(tester);
    expect(shape(api.groups.single.elements), [
      [
        '/c',
        ['/c/A/B'],
      ],
    ]);
  });

  testWidgets('delete_group_asks_first', (tester) async {
    api.groups.add(const ChartGroupDto(id: 'g1', name: 'West', elements: []));
    await pumpSettings(tester);
    await openGroups(tester);

    await tapKey(tester, const Key('deleteGroup_g1'));
    expect(find.text('Delete group West?'), findsOneWidget);
    await tapKey(tester, const Key('cancelButton'));
    expect(api.groups, hasLength(1));

    await tapKey(tester, const Key('deleteGroup_g1'));
    await tapKey(tester, const Key('confirmDeleteButton'));
    expect(api.groups, isEmpty);
    expect(find.text('West'), findsNothing);
  });

  const auto = ChartGroupDto(
    id: 'auto:/c/Coast',
    name: 'Coast',
    elements: [GroupElementDto(path: '/c/Coast', excluded: [])],
  );

  testWidgets('auto_groups_have_copy_not_rename_or_delete', (tester) async {
    api.autoGroups = [auto];
    await pumpSettings(tester);
    await openGroups(tester);
    await tester.ensureVisible(find.text('From chart folders'));
    expect(find.text('From chart folders'), findsOneWidget);
    expect(find.text('Coast'), findsOneWidget);
    expect(find.text('Copy'), findsOneWidget);
    expect(
      find.byKey(const Key('copyAutoGroup_auto:/c/Coast')),
      findsOneWidget,
    );
    expect(find.byKey(const Key('renameGroup_auto:/c/Coast')), findsNothing);
    expect(find.byKey(const Key('deleteGroup_auto:/c/Coast')), findsNothing);
    expect(find.byKey(const Key('editGroup_auto:/c/Coast')), findsNothing);
    expect(find.byTooltip('Rename'), findsNothing);
    expect(find.byTooltip('Delete'), findsNothing);
  });

  testWidgets('switch_off_hides_auto_rows', (tester) async {
    api.autoGroups = [auto];
    await pumpSettings(tester);
    await openGroups(tester);
    final sw = find.byKey(const Key('autoGroupsSwitch'));
    expect(find.text('Folder groups'), findsOneWidget);
    expect(find.text('Also make a group for each folder'), findsOneWidget);
    expect(
      tester
          .widget<Switch>(
            find.descendant(of: sw, matching: find.byType(Switch)),
          )
          .value,
      isTrue,
    );

    await tapKey(tester, const Key('autoGroupsSwitch'));
    // Saved at once.
    expect(api.autoOn, isFalse);
    expect(
      tester
          .widget<Switch>(
            find.descendant(of: sw, matching: find.byType(Switch)),
          )
          .value,
      isFalse,
    );
    expect(find.text('From chart folders'), findsNothing);
    expect(find.text('Coast'), findsNothing);
    expect(find.text('Copy'), findsNothing);

    await tapKey(tester, const Key('autoGroupsSwitch'));
    expect(api.autoOn, isTrue);
    expect(find.text('Coast'), findsOneWidget);
  });

  testWidgets('copy_adds_hand_made_group', (tester) async {
    api.autoGroups = [auto];
    api.groups.add(const ChartGroupDto(id: 'g1', name: 'Coast', elements: []));
    await pumpSettings(tester);
    await openGroups(tester);
    await tapKey(tester, const Key('copyAutoGroup_auto:/c/Coast'));
    expect(api.groups, hasLength(2));
    final copy = api.groups.last;
    expect(copy.name, 'Coast 2');
    // At once in the hand-made list, with Rename and Delete; and named.
    expect(find.byKey(Key('editGroup_${copy.id}')), findsOneWidget);
    expect(find.byKey(Key('renameGroup_${copy.id}')), findsOneWidget);
    expect(find.byKey(Key('deleteGroup_${copy.id}')), findsOneWidget);
    expect(find.byType(SnackBar), findsOneWidget);
    expect(
      find.descendant(
        of: find.byType(SnackBar),
        matching: find.textContaining('Coast 2'),
      ),
      findsOneWidget,
    );
    // The auto group stays, still without Rename or Delete.
    expect(
      find.byKey(const Key('copyAutoGroup_auto:/c/Coast')),
      findsOneWidget,
    );
  });

  testWidgets('copy_failure_shows_error', (tester) async {
    // The auto group is gone by the time the copy is asked for.
    api.autoGroups = [auto];
    await pumpSettings(tester);
    await openGroups(tester);
    api.autoGroups = [];
    await tapKey(tester, const Key('copyAutoGroup_auto:/c/Coast'));
    expect(tester.takeException(), isNull);
    expect(api.groups, isEmpty);
    expect(find.byType(SnackBar), findsOneWidget);
    expect(
      find.descendant(
        of: find.byType(SnackBar),
        matching: find.textContaining('no automatic chart group'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('duplicate_name_shows_error', (tester) async {
    api.groups.add(const ChartGroupDto(id: 'g1', name: 'Coast', elements: []));
    api.groups.add(const ChartGroupDto(id: 'g2', name: 'West', elements: []));
    await pumpSettings(tester);
    await openGroups(tester);

    await tapKey(tester, const Key('newGroupButton'));
    await tester.enterText(find.byKey(const Key('nameField')), ' coast ');
    await tapKey(tester, const Key('okButton'));
    // Shown inline; the dialog stays open.
    expect(find.text('a group named Coast already exists'), findsOneWidget);
    expect(find.byKey(const Key('nameField')), findsOneWidget);
    expect(api.groups, hasLength(2));

    // Rename uses the same dialog.
    await tapKey(tester, const Key('cancelButton'));
    await tapKey(tester, const Key('renameGroup_g2'));
    await tester.enterText(find.byKey(const Key('nameField')), 'COAST');
    await tapKey(tester, const Key('okButton'));
    expect(find.text('a group named Coast already exists'), findsOneWidget);
    await tester.enterText(find.byKey(const Key('nameField')), 'North');
    await tapKey(tester, const Key('okButton'));
    expect(find.byKey(const Key('nameField')), findsNothing);
    expect(api.groups.map((g) => g.name), ['Coast', 'North']);
    expect(find.text('North'), findsOneWidget);
  });

  for (final density in UiDensity.values) {
    testWidgets('night_mode_pages_have_no_white_${density.name}', (
      tester,
    ) async {
      const white = Color(0xFFFFFFFF);
      api.dirs = ['/c'];
      api.chartList = [chartAt('/c/A/a1.kap'), chartAt('/c/A/a2.kap')];
      api.hidden.add('/c/A/a2.kap');
      api.groups.add(
        ChartGroupDto(id: 'g1', name: 'West', elements: [el('/c/A')]),
      );
      await pumpSettings(tester, theme: ColourModeDto.night, density: density);

      void check(String where) {
        final page = find.byType(Scaffold).last;
        final texts = tester.widgetList<RichText>(
          find.descendant(of: page, matching: find.byType(RichText)),
        );
        expect(texts, isNotEmpty, reason: where);
        for (final t in texts) {
          final c = t.text.style?.color;
          expect(c, isNot(white), reason: '$where: "${t.text}" is white');
        }
        for (final e
            in find
                .descendant(of: page, matching: find.byType(EditableText))
                .evaluate()) {
          final c = (e.widget as EditableText).style.color;
          expect(c, isNot(white), reason: '$where: text field is white');
        }
        for (final e
            in find
                .descendant(of: page, matching: find.byType(Icon))
                .evaluate()) {
          final icon = e.widget as Icon;
          final c = icon.color ?? IconTheme.of(e).color;
          expect(c, isNot(white), reason: '$where: icon is white');
        }
        final bg = tester.widget<Scaffold>(page).backgroundColor;
        expect(bg, const Color(0xFF000000), reason: where);
      }

      check('settings');
      await openGroups(tester);
      check('groups');
      await tapKey(tester, const Key('newGroupButton'));
      final dialog = find.byType(AlertDialog);
      for (final t in tester.widgetList<RichText>(
        find.descendant(of: dialog, matching: find.byType(RichText)),
      )) {
        expect(t.text.style?.color, isNot(white), reason: 'name dialog');
      }
      await tapKey(tester, const Key('cancelButton'));
      await tapKey(tester, const Key('editGroup_g1'));
      check('editor');
    });
  }

  testWidgets('editor_save_error_stays_on_page', (tester) async {
    api.dirs = ['/c'];
    api.chartList = [chartAt('/c/a1.kap')];
    // Two groups the engine would refuse to save as they are.
    api.groups.add(const ChartGroupDto(id: 'g1', name: 'West', elements: []));
    api.groups.add(const ChartGroupDto(id: 'g2', name: 'west', elements: []));
    await pumpSettings(tester);
    await openGroups(tester);
    await tapKey(tester, const Key('editGroup_g2'));
    await tapKey(tester, const Key('tick_/c'));
    await back(tester);
    expect(find.byKey(const Key('groupError')), findsOneWidget);
    expect(find.textContaining('already exists'), findsOneWidget);
    expect(find.byKey(const Key('tick_/c')), findsOneWidget);
  });

  testWidgets('big_folder_starts_closed', (tester) async {
    api.dirs = ['/c'];
    api.chartList = [
      for (var i = 0; i < 1400; i++) chartAt('/c/CMAP/c$i.kap'),
      chartAt('/c/CMAP2/x.kap'),
    ];
    api.groups.add(
      ChartGroupDto(id: 'g1', name: 'All', elements: [el('/c/CMAP')]),
    );
    await pumpSettings(tester);
    await openGroups(tester);
    await tapKey(tester, const Key('editGroup_g1'));
    expect(find.text('1400 charts in this group'), findsOneWidget);
    expect(ticked(tester, '/c/CMAP'), isTrue);
    expect(ticked(tester, '/c/CMAP2'), isFalse);
    expect(find.byKey(const Key('tick_/c/CMAP/c0.kap')), findsNothing);
    await tapKey(tester, const Key('open_/c/CMAP'));
    expect(find.byKey(const Key('tick_/c/CMAP/c0.kap')), findsOneWidget);
  });

  testWidgets('nested_chart_folders_show_each_chart_once', (tester) async {
    api.dirs = ['/c/A/', '/c'];
    api.chartList = [chartAt('/c/A/a1.kap')];
    api.groups.add(const ChartGroupDto(id: 'g1', name: 'West', elements: []));
    await pumpSettings(tester);
    await openGroups(tester);
    await tapKey(tester, const Key('editGroup_g1'));
    expect(find.byKey(const Key('tick_/c/A/a1.kap')), findsOneWidget);
    expect(find.byKey(const Key('tick_/c/A')), findsOneWidget);
    expect(find.text('1 chart'), findsNWidgets(2)); // /c and /c/A
    await tapKey(tester, const Key('tick_/c'));
    expect(find.text('1 chart in this group'), findsOneWidget);
  });

  group('tick logic', () {
    test('component-wise paths', () {
      expect(pathUnder('/x/CMAP2/a.kap', '/x/CMAP'), isFalse);
      expect(pathUnder('/x/CMAP/a.kap', '/x/CMAP'), isTrue);
      expect(pathUnder('/x/CMAP', '/x/CMAP'), isTrue);
      expect(isTicked([el('/x/CMAP')], '/x/CMAP2/a.kap'), isFalse);
    });

    test('ticking a folder absorbs its single charts', () {
      final es = tickPath([el('/c/A/a1.kap'), el('/d/x.kap')], '/c/A');
      expect(shape(es), [
        ['/d/x.kap', <String>[]],
        ['/c/A', <String>[]],
      ]);
    });

    test('ticking a covered path changes nothing', () {
      final es = [el('/c')];
      expect(shape(tickPath(es, '/c/A/a1.kap')), shape(es));
    });

    test('re-ticking an exclusion removes it and those under it', () {
      final es = tickPath([
        el('/c', ['/c/A', '/c/A/B', '/c/D']),
      ], '/c/A');
      expect(shape(es), [
        [
          '/c',
          ['/c/D'],
        ],
      ]);
    });

    test('ticking inside an excluded folder adds its own element', () {
      final es = tickPath([
        el('/c', ['/c/A']),
      ], '/c/A/a1.kap');
      expect(shape(es), [
        [
          '/c',
          ['/c/A'],
        ],
        ['/c/A/a1.kap', <String>[]],
      ]);
      expect(isTicked(es, '/c/A/a1.kap'), isTrue);
      expect(isTicked(es, '/c/A/a2.kap'), isFalse);
    });

    test('unticking an element removes it and those under it', () {
      final es = untickPath([el('/c/A'), el('/c/A/B/b.kap')], '/c/A');
      expect(es, isEmpty);
    });

    test('unticking inside an element adds an exclusion', () {
      final es = untickPath([
        el('/c', ['/c/A/B/x.kap']),
      ], '/c/A/B');
      expect(shape(es), [
        [
          '/c',
          ['/c/A/B'],
        ],
      ]);
    });
  });
}

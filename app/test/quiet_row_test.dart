// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/quiet_row.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

bool _isWhite(Color c) => c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5;

/// Every colour the widgets under [root] draw with.
List<Color> _coloursUnder(Element root) {
  final found = <Color>[];
  void walk(Element e) {
    final w = e.widget;
    if (w is Material) found.add(w.color ?? const Color(0x00000000));
    if (w is DecoratedBox && w.decoration is BoxDecoration) {
      final d = w.decoration as BoxDecoration;
      if (d.color != null) found.add(d.color!);
      final b = d.border;
      if (b is Border) found.add(b.top.color);
    }
    if (w is RichText) {
      final c = w.text.style?.color;
      if (c != null) found.add(c);
    }
    if (w is Icon) found.add(w.color ?? IconTheme.of(e).color!);
    if (w is ButtonStyleButton) {
      final bg = w.style?.backgroundColor?.resolve({});
      final fg = w.style?.foregroundColor?.resolve({});
      if (bg != null) found.add(bg);
      if (fg != null) found.add(fg);
    }
    e.visitChildren(walk);
  }

  root.visitChildren(walk);
  return found;
}

void main() {
  var calls = <String>[];

  Widget host({
    required bool open,
    ColourModeDto mode = ColourModeDto.day,
    UiDensity density = UiDensity.comfortable,
    List<QuietAction> actions = const [],
    List<QuietAction> more = const [],
    VoidCallback? onTap,
  }) {
    return MaterialApp(
      theme: DhruvaTheme.of(mode, density: density),
      home: Scaffold(
        body: QuietRow(
          key: const Key('row'),
          leading: const Icon(Icons.place),
          title: 'Rock',
          tag: const Text('Anchorage'),
          detail: '50° 12.3′ N  004° 5.6′ W',
          open: open,
          onTap: onTap ?? () => calls.add('tap'),
          body: const Text('Body text'),
          actions: actions,
          more: more,
        ),
      ),
    );
  }

  List<QuietAction> acts() => [
    QuietAction(
      key: const Key('go'),
      label: 'Go to',
      onPressed: () => calls.add('go'),
    ),
    QuietAction(
      key: const Key('edit'),
      label: 'Edit',
      onPressed: () => calls.add('edit'),
    ),
  ];
  List<QuietAction> moreActs() => [
    QuietAction(
      key: const Key('delete'),
      label: 'Delete',
      onPressed: () => calls.add('delete'),
    ),
  ];

  setUp(() => calls = []);

  testWidgets('closed_row_shows_no_buttons', (tester) async {
    await tester.pumpWidget(
      host(open: false, actions: acts(), more: moreActs()),
    );
    expect(find.text('Rock'), findsOneWidget);
    expect(find.text('Anchorage'), findsOneWidget);
    expect(find.text('50° 12.3′ N  004° 5.6′ W'), findsOneWidget);
    expect(find.text('Body text'), findsNothing);
    expect(find.byKey(const Key('go')), findsNothing);
    expect(find.byTooltip('More'), findsNothing);
    await tester.tap(find.text('Rock'));
    expect(calls, ['tap']);
  });

  testWidgets('open_row_shows_actions_and_more', (tester) async {
    await tester.pumpWidget(
      host(open: true, actions: acts(), more: moreActs()),
    );
    expect(find.text('Body text'), findsOneWidget);
    expect(find.byKey(const Key('go')), findsOneWidget);
    expect(find.byKey(const Key('edit')), findsOneWidget);
    expect(find.byKey(const Key('delete')), findsNothing);
    await tester.tap(find.byTooltip('More'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('delete')));
    await tester.pumpAndSettle();
    expect(calls, ['delete']);
    await tester.tap(find.byKey(const Key('go')));
    expect(calls, ['delete', 'go']);
  });

  for (final open in [false, true]) {
    testWidgets('header_is_a_button_that_says_if_open_$open', (tester) async {
      await tester.pumpWidget(host(open: open));
      final header = tester.widget<Semantics>(
        find.descendant(
          of: find.byKey(const Key('row')),
          matching: find.byWidgetPredicate(
            (w) => w is Semantics && w.properties.button == true,
          ),
        ),
      );
      expect(header.properties.expanded, open);
    });
  }

  testWidgets('no_more_menu_when_nothing_in_it', (tester) async {
    await tester.pumpWidget(host(open: true, actions: acts()));
    expect(find.byTooltip('More'), findsNothing);
  });

  for (final mode in ColourModeDto.values) {
    testWidgets('first_action_is_filled_except_at_night_${mode.name}', (
      tester,
    ) async {
      await tester.pumpWidget(host(open: true, mode: mode, actions: acts()));
      final go = find.byKey(const Key('go'));
      expect(go, findsOneWidget);
      final night = mode == ColourModeDto.night;
      // At Night filled red is for MOB only: the main button is outlined.
      expect(
        find.descendant(of: go, matching: find.byType(FilledButton)),
        night ? findsNothing : findsOneWidget,
      );
      expect(
        find.descendant(of: go, matching: find.byType(OutlinedButton)),
        night ? findsOneWidget : findsNothing,
      );
      expect(
        tester.widget(find.byKey(const Key('edit'))),
        isA<OutlinedButton>(),
      );
    });
  }

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      testWidgets('buttons_meet_floor_${density.name}_linux$linux', (
        tester,
      ) async {
        if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        addTearDown(() => debugDefaultTargetPlatformOverride = null);
        await tester.pumpWidget(
          host(open: true, density: density, actions: acts(), more: moreActs()),
        );
        final sizes = DhruvaSizes.of(
          tester.element(find.byKey(const Key('row'))),
        );
        for (final f in [
          find.byKey(const Key('go')),
          find.byKey(const Key('edit')),
          find.byTooltip('More'),
        ]) {
          final s = tester.getSize(f.first);
          expect(s.height, greaterThanOrEqualTo(sizes.tapFloor), reason: '$f');
        }
        // The whole closed row is at least a tap floor tall.
        expect(
          tester.getSize(find.byKey(const Key('row'))).height,
          greaterThanOrEqualTo(sizes.tapFloor),
        );
      });
    }
  }

  for (final open in [false, true]) {
    testWidgets('night_no_white_open$open', (tester) async {
      await tester.pumpWidget(
        host(
          open: open,
          mode: ColourModeDto.night,
          actions: acts(),
          more: moreActs(),
        ),
      );
      final cs = _coloursUnder(tester.element(find.byKey(const Key('row'))));
      expect(cs, isNotEmpty);
      expect(cs.where(_isWhite), isEmpty, reason: '$cs');
      if (open) {
        await tester.tap(find.byTooltip('More'));
        await tester.pumpAndSettle();
        final menu = _coloursUnder(tester.element(find.byType(Scaffold)));
        expect(menu.where(_isWhite), isEmpty, reason: '$menu');
        final overlay = _coloursUnder(
          tester.element(find.byKey(const Key('delete'))),
        );
        expect(overlay.where(_isWhite), isEmpty, reason: '$overlay');
      }
    });
  }

  testWidgets('tag_is_outlined_not_filled', (tester) async {
    await tester.pumpWidget(host(open: false));
    final box = tester.widget<DecoratedBox>(
      find
          .ancestor(
            of: find.text('Anchorage'),
            matching: find.byType(DecoratedBox),
          )
          .first,
    );
    final d = box.decoration as BoxDecoration;
    expect(d.color, isNull);
    expect(d.border, isNotNull);
  });

  testWidgets('an_action_can_be_off_and_the_first_outlined', (tester) async {
    calls = [];
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(ColourModeDto.day),
        home: Scaffold(
          body: QuietRow(
            key: const Key('row'),
            title: 'Rock',
            detailLead: 'Following',
            detail: '2 points',
            mainFirst: false,
            open: true,
            onTap: () {},
            actions: [
              QuietAction(
                key: const Key('a'),
                label: 'Stop',
                onPressed: () => calls.add('a'),
              ),
              const QuietAction(key: Key('b'), label: 'Skip', onPressed: null),
            ],
          ),
        ),
      ),
    );
    expect(find.byType(FilledButton), findsNothing);
    expect(
      tester.widget<OutlinedButton>(find.byKey(const Key('b'))).enabled,
      isFalse,
    );
    await tester.tap(find.byKey(const Key('a')));
    expect(calls, ['a']);
    expect(find.text('Following · 2 points'), findsOneWidget);
  });

  // Phone and sidebar widths. The test font is wider than the real one, so
  // the words here are short.
  for (final density in UiDensity.values) {
    testWidgets('three_buttons_and_more_fit_one_line_${density.name}', (
      tester,
    ) async {
      tester.view.physicalSize = Size(
        density == UiDensity.compact ? 290 : 350,
        640,
      );
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      QuietAction action(String label) =>
          QuietAction(key: Key(label), label: label, onPressed: () {});
      await tester.pumpWidget(
        host(
          open: true,
          density: density,
          actions: [action('Sto'), action('Ski'), action('Edi')],
          more: [action('Delete')],
        ),
      );
      final y = tester.getCenter(find.byKey(const Key('Sto'))).dy;
      expect(tester.getCenter(find.byKey(const Key('Edi'))).dy, y);
      expect(tester.getCenter(find.byTooltip('More')).dy, y);
      final least = density == UiDensity.compact ? 40.0 : 48.0;
      expect(
        tester.getSize(find.byKey(const Key('Edi'))).width,
        greaterThanOrEqualTo(least),
      );
    });
  }

  for (final density in [UiDensity.comfortable, UiDensity.compact]) {
    testWidgets(
      'a row opened at the bottom shows its buttons (${density.name})',
      (tester) async {
        var open = false;
        await tester.pumpWidget(
          MaterialApp(
            theme: DhruvaTheme.of(ColourModeDto.day, density: density),
            home: Scaffold(
              body: StatefulBuilder(
                builder: (context, set) => ListView(
                  children: [
                    // The row's first line stands just above the bottom.
                    SizedBox(height: 600 - DhruvaSizes.of(context).sheetRow),
                    QuietRow(
                      key: const Key('row'),
                      title: 'Rock',
                      detail: 'd',
                      open: open,
                      onTap: () => set(() => open = !open),
                      actions: [
                        QuietAction(
                          key: const Key('show'),
                          label: 'Show',
                          onPressed: () {},
                        ),
                      ],
                    ),
                  ],
                ),
              ),
            ),
          ),
        );
        await tester.tap(find.text('Rock'));
        await tester.pumpAndSettle();
        expect(tester.getRect(find.byKey(const Key('row'))).bottom, 600);
        expect(find.byKey(const Key('show')).hitTestable(), findsOneWidget);
      },
    );
  }
}

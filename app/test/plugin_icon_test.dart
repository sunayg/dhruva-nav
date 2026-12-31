// SPDX-License-Identifier: GPL-3.0-or-later

// Each plugin shows its own icon (#342): the set of names, the puzzle piece
// for none or an unknown one, and the five places that show it, in both
// sizes, with Linux and Android density, in Day, Dusk and Night.

import 'dart:io';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/main_menu.dart';
import 'package:dhruva/mob/mob_scope.dart';
import 'package:dhruva/plugins/install_screen.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/plugins/plugin_icon.dart';
import 'package:dhruva/plugins/plugin_settings_page.dart';
import 'package:dhruva/plugins/plugins_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'plugin_ui_support.dart';

/// Every variant of the plugin screens, and Dusk.
final _variants = [
  ...variants,
  for (final linux in [false, true])
    for (final density in UiDensity.values)
      Variant(density, linux, ColourModeDto.dusk),
];

void _each(
  String name,
  Future<void> Function(WidgetTester tester, Variant v) body,
) {
  for (final v in _variants) {
    testWidgets('$name [${v.name}]', (tester) async {
      if (v.linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      try {
        await body(tester, v);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });
  }
}

/// The one [icon] under [place] is the theme's size and colour, red only at
/// Night, and says nothing to a screen reader.
void _expectIcon(WidgetTester tester, Variant v, Finder place, IconData icon) {
  final found = find.descendant(of: place, matching: find.byIcon(icon));
  expect(found, findsOneWidget);
  final element = tester.element(found);
  final widget = element.widget as Icon;
  final theme = Theme.of(element);
  final colour = widget.color ?? IconTheme.of(element).color!;
  expect(colour, theme.iconTheme.color);
  expect(tester.getSize(found).width, theme.extension<DhruvaSizes>()!.icon);
  expect(widget.semanticLabel, isNull);
  if (v.night) {
    expect(colour.g, 0);
    expect(colour.b, 0);
    expect(colour.r, greaterThan(0));
  }
}

const _rows = [
  (null, Icons.extension),
  ('no-such-icon', Icons.extension),
  ('wind', Icons.air),
];

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> install(String? icon, {String version = '1.2.0'}) => installInto(
    api,
    offerOf(
      manifest: manifestOf(icon: icon, version: version),
      trust: version == '1.2.0' ? TrustDto.newPlugin : TrustDto.sameKey,
    ),
  );

  group('the set', () {
    test('a known name gives its icon', () {
      expect(pluginIcon('wind'), Icons.air);
      expect(pluginIcon('fork'), Icons.alt_route);
    });

    test('none or an unknown name gives the puzzle piece', () {
      expect(pluginIcon(null), Icons.extension);
      expect(pluginIcon(''), Icons.extension);
      expect(pluginIcon('Wind'), Icons.extension);
      expect(pluginIcon('anchor'), Icons.extension);
      expect(pluginIcon('warning'), Icons.extension);
    });

    test('it holds no icon of the app\'s places or of safety', () {
      // The man overboard button draws its own sign: no icon to keep out.
      const kept = [
        Icons.map,
        Icons.place,
        Icons.route,
        Icons.timeline,
        Icons.settings,
        Icons.anchor,
        Icons.warning,
        Icons.warning_amber,
        Icons.add_location_alt,
      ];
      for (final icon in pluginIcons.values) {
        expect(kept.map((i) => i.codePoint), isNot(contains(icon.codePoint)));
      }
    });

    test('the plugin guide lists exactly these names', () {
      final guide = File('../docs/plugins/writing-a-plugin.md')
          .readAsStringSync();
      final start = guide.indexOf('The icon names:');
      expect(start, isNonNegative);
      final list = guide.substring(start, guide.indexOf('.\n', start));
      final names = [
        for (final m in RegExp('`([^`]+)`').allMatches(list)) m.group(1)!,
      ];
      expect(names, unorderedEquals(pluginIcons.keys));
    });
  });

  group('each place', () {
    for (final (name, icon) in _rows) {
      _each('menu row, $name', (tester, v) async {
        await pumpPage(
          tester,
          v,
          Scaffold(
            body: SingleChildScrollView(
              child: MainMenu(
                mode: v.mode,
                onSetMode: (_) {},
                recording: false,
                showAnchor: false,
                anchorArmed: false,
                showCharts: false,
                onPlace: (_) {},
                extras: [
                  (
                    id: 'p',
                    label: 'Range rings',
                    icon: pluginIcon(name),
                    onTap: () {},
                  ),
                ],
              ),
            ),
          ),
          view: const Size(360, 900),
        );
        _expectIcon(tester, v, find.byKey(const Key('menuExtra_p')), icon);
        await expectNoWhite(tester, v);
      });

      _each('installed list, $name', (tester, v) async {
        await install(name);
        await pumpPage(
          tester,
          v,
          PluginsScreen(api: api, platform: FakeSettingsPlatform()),
        );
        final row = find.byKey(const Key('pluginRow_$ringsId'));
        _expectIcon(tester, v, row, icon);
        expect(
          tester
              .getRect(find.descendant(of: row, matching: find.byIcon(icon)))
              .right,
          lessThan(tester.getRect(find.text('Range rings')).left),
        );
        expect(tester.takeException(), isNull);
        await expectNoWhite(tester, v);
      });

      _each('the plugin\'s page, $name', (tester, v) async {
        await install(name);
        await pumpPage(tester, v, PluginSettingsPage(api: api, id: ringsId));
        final page = find.byType(DhruvaPage);
        _expectIcon(tester, v, page, icon);
        expect(
          tester.getRect(find.byIcon(icon)).right,
          lessThan(tester.getRect(find.text('Range rings')).left),
        );
        expect(tester.takeException(), isNull);
        await expectNoWhite(tester, v);
      });

      _each('install screen, $name', (tester, v) async {
        final offer = offerOf(manifest: manifestOf(icon: name));
        await pumpPage(tester, v, InstallScreen(api: api, offer: offer));
        _expectIcon(tester, v, find.byType(DhruvaPage), icon);
        expect(
          tester.getRect(find.byIcon(icon)).right,
          lessThan(tester.getRect(find.text('Range rings')).left),
        );
        expect(tester.takeException(), isNull);
        await expectNoWhite(tester, v);
      });

      _each('panel header, $name', (tester, v) async {
        await pumpPage(
          tester,
          v,
          Scaffold(
            body: PluginPanelView(
              api: api,
              plugin: ringsId,
              pluginName: 'Range rings',
              icon: name,
              panel: 'main',
              title: 'Rings',
              onClose: () {},
            ),
          ),
        );
        _expectIcon(tester, v, find.byType(PluginPanelView), icon);
        expect(
          tester.getRect(find.byIcon(icon)).right,
          lessThan(
            tester.getRect(find.byKey(const Key('pluginPanelName'))).left,
          ),
        );
        await expectNoWhite(tester, v);
      });
    }
  });

  // The chart screen fills the menu rows and the panels from its own read.
  for (final (where, size) in [
    ('phone', const Size(500, 900)),
    ('wide window', const Size(1400, 900)),
  ]) {
    for (final ui in [UiSize.compact, UiSize.comfortable]) {
      testWidgets('chart screen on a $where: menu row and open panel follow '
          'the plugin\'s icon [${ui.name}]', (tester) async {
        tester.view.physicalSize = size;
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await install('wind');
        api.pluginPanelList = [
          const PluginPanelInfoDto(
            menu: true,
            plugin: ringsId,
            panel: 'main',
            title: 'Rings',
          ),
        ];
        await tester.pumpWidget(DhruvaApp(api: api, initialSize: ui));
        await tester.pumpAndSettle();

        const rowKey = Key('menuExtra_$ringsId/main');
        Future<void> openMenu() async {
          final menu = find.byKey(const Key('menuButton')).hitTestable();
          if (menu.evaluate().isNotEmpty) {
            await tester.tap(menu);
            await tester.pumpAndSettle();
          }
          await tester.ensureVisible(find.byKey(rowKey));
          await tester.pumpAndSettle();
        }

        Finder inRow(IconData i) =>
            find.descendant(of: find.byKey(rowKey), matching: find.byIcon(i));
        Finder inPanel(IconData i) => find.descendant(
          of: find.byType(PluginPanelView),
          matching: find.byIcon(i),
        );

        await openMenu();
        expect(inRow(Icons.air), findsOneWidget);
        await tester.tap(find.byKey(rowKey));
        await tester.pumpAndSettle();
        expect(inPanel(Icons.air), findsOneWidget);

        // An update with no icon: back to the puzzle piece.
        await tester.tap(find.byKey(const Key('pluginPanelClose')));
        await tester.pumpAndSettle();
        await install(null, version: '1.3.0');
        await tester.pumpAndSettle();
        await openMenu();
        expect(inRow(Icons.extension), findsOneWidget);
        await tester.tap(find.byKey(rowKey));
        await tester.pumpAndSettle();
        expect(inPanel(Icons.extension), findsOneWidget);
      });
    }
  }

  // The menu of a place: the plugin's row lines up with Dhruva's own.
  for (final ui in [UiSize.compact, UiSize.comfortable]) {
    testWidgets('a place button in the menu of a place has the plugin\'s '
        'icon [${ui.name}]', (tester) async {
      tester.view.physicalSize = const Size(1400, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await install('wind');
      api.placeButtonList = [
        const PlaceButtonDto(plugin: ringsId, command: 'go', title: 'Go there'),
      ];
      await tester.pumpWidget(DhruvaApp(api: api, initialSize: ui));
      await tester.pumpAndSettle();
      await tester.tapAt(
        tester.getCenter(find.byType(FlutterMap)),
        buttons: kSecondaryButton,
        kind: PointerDeviceKind.mouse,
      );
      await tester.pumpAndSettle();

      final row = find.byKey(const Key('placeButton_${ringsId}_go'));
      final icon = find.descendant(of: row, matching: find.byIcon(Icons.air));
      expect(icon, findsOneWidget);
      final own = find.descendant(
        of: find.byKey(const Key('placeInfo')),
        matching: find.byType(Icon),
      );
      expect(tester.getRect(icon).left, tester.getRect(own).left);
    });
  }

  // The narrowest phone with text twice the size: the title and the buttons
  // come first, and the icon gives way.
  for (final density in UiDensity.values) {
    for (final title in [
      'Rig',
      'Rings panel',
      'Weather routing',
      'Weather routing: passage planning',
      'Supercalifragilistic',
    ]) {
      testWidgets('panel header at 320 px with 2x text: "$title" wraps as it '
          'did without the icon [${density.name}]', (tester) async {
        tester.view.physicalSize = const Size(320, 700);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          MaterialApp(
            theme: DhruvaTheme.of(ColourModeDto.day, density: density),
            builder: (context, child) => MediaQuery(
              data: MediaQuery.of(context)
                  .copyWith(textScaler: const TextScaler.linear(2)),
              child: child!,
            ),
            home: MobScope(
              onPress: () {},
              child: Scaffold(
                body: PluginPanelView(
                  api: api,
                  plugin: ringsId,
                  pluginName: 'Range rings',
                  icon: 'wind',
                  panel: 'main',
                  title: title,
                  mobInHeader: true,
                  onClose: () {},
                ),
              ),
            ),
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        expect(tester.takeException(), isNull);
        final name = find.byKey(const Key('pluginPanelName'));
        final element = tester.element(name);
        final sizes = DhruvaSizes.of(element);
        // All the room the title had before there was an icon.
        final room =
            tester.getRect(find.byKey(const Key('mobButton'))).left - sizes.gap;
        final painter = TextPainter(
          text: TextSpan(
            text: title,
            style: DefaultTextStyle.of(element).style
                .merge((element.widget as Text).style),
          ),
          textDirection: TextDirection.ltr,
          textScaler: const TextScaler.linear(2),
        )..layout(maxWidth: room);
        expect(tester.getSize(name).height, painter.height);
        painter.dispose();
        // A short title has room for both; a long word needs it all.
        final icon = find.byIcon(Icons.air);
        if (title == 'Rig') expect(icon, findsOneWidget);
        if (title == 'Supercalifragilistic') expect(icon, findsNothing);
        expect(
          tester.getSize(find.byKey(const Key('pluginPanelClose'))).width,
          greaterThanOrEqualTo(sizes.tapFloor),
        );
      });
    }
  }
}

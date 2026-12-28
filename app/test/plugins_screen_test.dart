// SPDX-License-Identifier: GPL-3.0-or-later

// Settings → Plugins: the master and internet switches, the list with each
// plugin's state, version, author and switch, and the way to the install
// screen. Every case runs in both sizes, with Linux and Android density, in
// Day and Night.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/plugins_screen.dart';
import 'package:dhruva/settings/settings_platform.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_settings_platform.dart';

import 'plugin_ui_support.dart';

void main() {
  late FakeEngineApi api;
  late FakeSettingsPlatform platform;

  setUp(() {
    api = FakeEngineApi();
    platform = FakeSettingsPlatform();
  });
  tearDown(() => api.close());

  Widget screen() => PluginsScreen(api: api, platform: platform);

  Future<void> fourPlugins() async {
    await installInto(api, offerOf());
    await installInto(
      api,
      offerOf(
        manifest: manifestOf(
          id: 'org.example.tides',
          name: 'Tide helper',
          version: '0.3.1',
          author: 'Bo Builder',
        ),
      ),
      turnOn: false,
    );
    await installInto(
      api,
      offerOf(
        manifest: manifestOf(
          id: 'org.example.wx',
          name: 'Weather',
          version: '2.0.0',
          author: 'Cy Coder',
        ),
      ),
    );
    api.setPluginState(
      'org.example.wx',
      PluginStateDto.stopped,
      reason: 'its panel was too big',
    );
    await installInto(
      api,
      offerOf(
        manifest: manifestOf(
          id: 'org.example.bad',
          name: 'Flaky',
          version: '1.0.0',
          author: 'Di Dev',
        ),
      ),
    );
    api.setPluginState(
      'org.example.bad',
      PluginStateDto.turnedOff,
      reason: 'it crashed 3 times',
    );
  }

  eachVariant('plugins list shows state, version, author and switch', (
    tester,
    v,
  ) async {
    await fourPlugins();
    await pumpPage(tester, v, screen());
    expect(tester.takeException(), isNull);

    expect(find.text('Range rings'), findsOneWidget);
    expect(find.textContaining('1.2.0'), findsWidgets);
    expect(find.textContaining('Ana Author'), findsWidgets);
    expect(find.text('Running'), findsOneWidget);
    expect(find.text('Off'), findsOneWidget);
    expect(find.text('Stopped: its panel was too big'), findsOneWidget);
    expect(
      find.text('Turned off: crashed 3 times. Turn on again?'),
      findsOneWidget,
    );
    expect(find.textContaining('0.3.1'), findsWidgets);
    expect(find.textContaining('Bo Builder'), findsWidgets);

    Switch sw(String id) =>
        tester.widget<Switch>(find.byKey(Key('pluginSwitch_$id')));
    expect(sw(ringsId).value, isTrue);
    expect(sw('org.example.tides').value, isFalse);
    expect(sw('org.example.wx').value, isTrue);
    expect(sw('org.example.bad').value, isFalse);

    // The switch turns a plugin on and off.
    await tester.tap(find.byKey(const Key('pluginSwitch_org.example.tides')));
    await tester.pumpAndSettle();
    expect(
      (await api.plugins())
          .firstWhere((p) => p.id == 'org.example.tides')
          .state,
      PluginStateDto.running,
    );
    expect(find.text('Off'), findsNothing);
    await tester.tap(find.byKey(const Key('pluginSwitch_$ringsId')));
    await tester.pumpAndSettle();
    expect(
      (await api.plugins()).firstWhere((p) => p.id == ringsId).state,
      PluginStateDto.off,
    );

    // "Turn on again" starts a plugin the engine turned off.
    final again = find.byKey(const Key('turnOnAgain_org.example.bad'));
    await tester.ensureVisible(again);
    await tester.pumpAndSettle();
    await tester.tap(again);
    await tester.pumpAndSettle();
    expect(
      (await api.plugins()).firstWhere((p) => p.id == 'org.example.bad').state,
      PluginStateDto.running,
    );
    expect(find.textContaining('Turned off'), findsNothing);

    expect(tester.takeException(), isNull);
    expectFloor(tester, v.floor, 'plugins list');
    await expectNoWhite(tester, v);
  });

  eachVariant('master off greys every row', (tester, v) async {
    await fourPlugins();
    await pumpPage(tester, v, screen());
    final master = find.byKey(const Key('pluginsMasterSwitch'));
    expect(tester.widget<Switch>(master).value, isTrue);
    expect(find.text('Plugins'), findsWidgets);
    expect(find.text('Plugins may use the internet'), findsOneWidget);

    await tester.tap(master);
    await tester.pumpAndSettle();
    expect(api.masterOn, isFalse);
    expect(tester.widget<Switch>(master).value, isFalse);
    for (final id in [ringsId, 'org.example.tides', 'org.example.wx']) {
      final row = find.byKey(Key('pluginRow_$id'));
      expect(
        tester.widget<Switch>(find.byKey(Key('pluginSwitch_$id'))).onChanged,
        isNull,
        reason: id,
      );
      final grey = find.ancestor(of: row, matching: find.byType(Opacity));
      final inside = find.descendant(of: row, matching: find.byType(Opacity));
      final opacities = [
        ...tester.widgetList<Opacity>(grey),
        ...tester.widgetList<Opacity>(inside),
      ];
      expect(opacities.any((o) => o.opacity < 1), isTrue, reason: '$id greyed');
    }
    expect(tester.takeException(), isNull);
    expectFloor(tester, v.floor, 'master off');
    await expectNoWhite(tester, v);

    // On again: the rows work again.
    await tester.tap(master);
    await tester.pumpAndSettle();
    expect(api.masterOn, isTrue);
    expect(
      tester
          .widget<Switch>(find.byKey(const Key('pluginSwitch_$ringsId')))
          .onChanged,
      isNotNull,
    );
  });

  eachVariant('switches start where the engine has them', (tester, v) async {
    api.masterOn = false;
    api.internetOn = true;
    await pumpPage(tester, v, screen());
    expect(
      tester.widget<Switch>(find.byKey(const Key('pluginsMasterSwitch'))).value,
      isFalse,
    );
    final internet = find.byKey(const Key('pluginsInternetSwitch'));
    expect(tester.widget<Switch>(internet).value, isTrue);
    await tester.tap(internet);
    await tester.pumpAndSettle();
    expect(api.internetOn, isFalse);
    expect(tester.widget<Switch>(internet).value, isFalse);
    expectFloor(tester, v.floor, 'switches');
    await expectNoWhite(tester, v);
  });

  eachVariant('plugins off as a whole says why', (tester, v) async {
    api.pluginsOffReasonText = 'Plugin host not found';
    await pumpPage(tester, v, screen());
    expect(find.text('Plugin host not found'), findsOneWidget);
    expect(find.text('No plugins installed.'), findsOneWidget);
    expect(tester.takeException(), isNull);
    expectFloor(tester, v.floor, 'host not found');
    await expectNoWhite(tester, v);
  });

  group('installing from a file', () {
    Future<void> open(WidgetTester tester) async {
      await pumpPage(tester, variants.first, screen());
    }

    testWidgets('a file that is too big is never read', (tester) async {
      platform.choosePlugin(const [1, 2, 3], size: pluginPackageMaxBytes + 1);
      await open(tester);
      await tester.tap(find.byKey(const Key('installPluginButton')));
      await tester.pumpAndSettle();
      expect(find.text('This file is too big to be a plugin.'), findsOneWidget);
      expect(platform.pluginReads, 0);
      expect(api.inspected, isEmpty);
    });

    testWidgets('a file at the maximum is read and inspected', (tester) async {
      platform.choosePlugin(const [1, 2, 3], size: pluginPackageMaxBytes);
      api.nextOffer = offerOf();
      await open(tester);
      await tester.tap(find.byKey(const Key('installPluginButton')));
      await tester.pumpAndSettle();
      expect(platform.pluginReads, 1);
      expect(api.inspected, hasLength(1));
      expect(find.byKey(const Key('installButton')), findsOneWidget);
    });

    testWidgets('cancelling the picker does nothing', (tester) async {
      await open(tester);
      await tester.tap(find.byKey(const Key('installPluginButton')));
      await tester.pumpAndSettle();
      expect(api.inspected, isEmpty);
      expect(find.byKey(const Key('installButton')), findsNothing);
      expect(find.textContaining('too big'), findsNothing);
    });

    testWidgets('a bad package shows why', (tester) async {
      platform.choosePlugin(const [1, 2, 3]);
      api.failInspect = true;
      await open(tester);
      await tester.tap(find.byKey(const Key('installPluginButton')));
      await tester.pumpAndSettle();
      expect(find.text('This is not a plugin package'), findsOneWidget);
      expect(find.byKey(const Key('installButton')), findsNothing);
    });

    testWidgets('no picker here says so', (tester) async {
      platform.pickerMissing = true;
      await open(tester);
      await tester.tap(find.byKey(const Key('installPluginButton')));
      await tester.pumpAndSettle();
      expect(
        find.textContaining("file picker isn't available"),
        findsOneWidget,
      );
    });

    testWidgets('installing adds the plugin to the list', (tester) async {
      platform.choosePlugin(const [1, 2, 3]);
      api.nextOffer = offerOf(signed: true, fingerprint: 'aaaa bbbb cccc dddd');
      await open(tester);
      await tester.tap(find.byKey(const Key('installPluginButton')));
      await tester.pumpAndSettle();
      final install = find.byKey(const Key('installButton'));
      await tester.ensureVisible(install);
      await tester.pumpAndSettle();
      await tester.tap(install);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('installButton')), findsNothing);
      expect(find.byKey(const Key('pluginRow_$ringsId')), findsOneWidget);
      expect(find.text('Running'), findsOneWidget);
    });

    testWidgets('"choose the file again" starts the picker again', (
      tester,
    ) async {
      final bad = RecordingApi()
        ..failNext = const BridgeError(
          kind: BridgeErrorKind.invalidInput,
          message: 'The plugin could not be installed.',
        );
      addTearDown(bad.close);
      platform.choosePlugin(const [1, 2, 3]);
      bad.nextOffer = offerOf();
      await pumpPage(
        tester,
        variants.first,
        PluginsScreen(api: bad, platform: platform),
      );
      await tester.tap(find.byKey(const Key('installPluginButton')));
      await tester.pumpAndSettle();
      final install = find.byKey(const Key('installButton'));
      await tester.ensureVisible(install);
      await tester.pumpAndSettle();
      await tester.tap(install);
      await tester.pumpAndSettle();
      final again = find.byKey(const Key('chooseAgainButton'));
      await tester.ensureVisible(again);
      await tester.pumpAndSettle();
      await tester.tap(again);
      await tester.pumpAndSettle();
      expect(bad.inspected, hasLength(2), reason: 'inspected again');
      expect(
        bad.installs,
        hasLength(1),
        reason: 'the used offer is not retried',
      );
      expect(find.byKey(const Key('installButton')), findsOneWidget);
    });
  });
}

// SPDX-License-Identifier: GPL-3.0-or-later

// A plugin's own page: its facts, permissions, Remove, and the settings page
// built from the plugin's schema. Both sizes, Linux and Android density,
// Day and Night.

import 'dart:convert';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/plugin_settings_page.dart';
import 'package:dhruva/plugins/plugin_widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugin_ui_support.dart';

const _schema = '''
{
  "type": "object",
  "title": "Rings",
  "properties": {
    "radius_nm": {
      "type": "number", "title": "Ring radius", "x-unit": "nm",
      "minimum": 0.5, "maximum": 50, "default": 1,
      "description": "How far the first ring is from the boat."
    },
    "style": {
      "type": "string", "title": "Style", "enum": ["thin", "thick", "dashed"],
      "default": "thin"
    },
    "labels": {"type": "boolean", "title": "Show labels", "default": true},
    "count": {
      "type": "integer", "title": "Rings", "minimum": 1, "maximum": 10,
      "default": 3
    }
  }
}
''';

void main() {
  late FakeEngineApi api;

  setUp(() async {
    api = FakeEngineApi();
    await installInto(api, offerOf(signed: true, fingerprint: 'aaaa bbbb'));
    api.settingsSchemas[ringsId] = _schema;
    await api.pluginSetSettings(
      ringsId,
      jsonEncode({
        'radius_nm': 2.5,
        'style': 'thick',
        'labels': false,
        'count': 3,
      }),
    );
  });
  tearDown(() => api.close());

  Widget page() => PluginSettingsPage(api: api, id: ringsId);

  Future<Map<String, dynamic>> saved() async =>
      jsonDecode(await api.pluginSettings(ringsId)) as Map<String, dynamic>;

  Future<void> scrollTo(WidgetTester tester, Finder f) => tester
      .scrollUntilVisible(f, 200, scrollable: find.byType(Scrollable).first);

  Future<void> tapSave(WidgetTester tester) async {
    final save = find.byKey(const Key('settingsSave'));
    await scrollTo(tester, save);
    await tester.tap(save);
    await tester.pumpAndSettle();
  }

  Future<void> typeInto(WidgetTester tester, String key, String text) async {
    final f = find.byKey(Key(key));
    await scrollTo(tester, f);
    await tester.enterText(f, text);
    await tester.pump();
  }

  eachVariant(
    'settings page built from schema: number with nm unit, enum as choice, bool as switch; out of range shows error and does not save',
    (tester, v) async {
      await pumpPage(tester, v, page());
      expect(tester.takeException(), isNull);

      // The number, with its unit and the saved value.
      final radius = find.byKey(const Key('field_radius_nm'));
      await scrollTo(tester, radius);
      expect(find.text('Ring radius'), findsOneWidget);
      expect(find.text('nm'), findsOneWidget);
      expect(
        find.text('How far the first ring is from the boat.'),
        findsOneWidget,
      );
      expect(tester.widget<TextField>(radius).controller!.text, '2.5');

      // The enum is a choice, the bool a switch.
      await scrollTo(tester, find.byKey(const Key('choice_style_1')));
      for (final c in ['thin', 'thick', 'dashed']) {
        expect(find.text(c), findsOneWidget);
      }
      expect(
        tester.widget<Switch>(find.byKey(const Key('field_labels'))).value,
        isFalse,
      );
      expectFloor(tester, v.floor, 'settings page');
      await expectNoWhite(tester, v);

      // Out of range: an error, and nothing is saved.
      await typeInto(tester, 'field_radius_nm', '99');
      await tapSave(tester);
      expect(find.text('Must be at most 50 nm.'), findsOneWidget);
      expect((await saved())['radius_nm'], 2.5);
      expectFloor(tester, v.floor, 'settings page with an error');
      await expectNoWhite(tester, v);

      // Too small, and not a number.
      await typeInto(tester, 'field_radius_nm', '0.1');
      await tapSave(tester);
      expect(find.text('Must be at least 0.5 nm.'), findsOneWidget);
      await typeInto(tester, 'field_radius_nm', 'far');
      await tapSave(tester);
      expect(find.text('Must be a number.'), findsOneWidget);
      // A whole number is wanted for the integer one.
      await typeInto(tester, 'field_radius_nm', '5');
      await typeInto(tester, 'field_count', '2.5');
      await tapSave(tester);
      expect(find.text('Must be a whole number.'), findsOneWidget);
      expect((await saved())['radius_nm'], 2.5, reason: 'still nothing saved');

      // Fixed, and changed: choice and switch too. All saved at once.
      await typeInto(tester, 'field_count', '4');
      final dashed = find.byKey(const Key('choice_style_2'));
      await scrollTo(tester, dashed);
      await tester.tap(dashed);
      await tester.pump();
      final labels = find.byKey(const Key('field_labels'));
      await scrollTo(tester, labels);
      await tester.tap(labels);
      await tester.pump();
      await tapSave(tester);
      expect(await saved(), {
        'radius_nm': 5,
        'style': 'dashed',
        'labels': true,
        'count': 4,
      });
      expect(find.text('Must be at most 50 nm.'), findsNothing);
      expect(tester.takeException(), isNull);
      await expectNoWhite(tester, v);
    },
  );

  test('storage is in real megabytes, the unit once', () {
    const limit = 64 * 1024 * 1024;
    expect(storageLine(0, limit), 'Storage: 0 of 67 MB');
    expect(storageLine(1, limit), 'Storage: <1 of 67 MB');
    expect(storageLine(999999, limit), 'Storage: <1 of 67 MB');
    expect(storageLine(1000000, limit), 'Storage: 1 of 67 MB');
    expect(megabytes(limit), '67 MB');
  });

  eachVariant('the page says its storage in MB', (tester, v) async {
    await pumpPage(tester, v, page());
    final line = find.textContaining('Storage:');
    await scrollTo(tester, line);
    expect(
      tester.widget<Text>(line).data,
      matches(r'^Storage: (<1|\d+) of \d+ MB$'),
    );
  });

  test('a plugin turned off with no reason says it faulted', () {
    expect(
      stateWords(PluginStateDto.turnedOff, null),
      'Off after a fault. Turn on?',
    );
    expect(
      stateWords(PluginStateDto.turnedOff, 'it crashed 3 times'),
      'Turned off: crashed 3 times. Turn on again?',
    );
  });

  eachVariant('a plugin that is not running has no settings page yet', (
    tester,
    v,
  ) async {
    api.settingsSchemas.remove(ringsId);
    await pumpPage(tester, v, page());
    expect(
      find.text('Turn the plugin on to see its settings.'),
      findsOneWidget,
    );
    expect(find.byKey(const Key('settingsSave')), findsNothing);
    expectFloor(tester, v.floor, 'no settings');
    await expectNoWhite(tester, v);
  });

  eachVariant(
    'the page lists the plugin and each permission can be turned off',
    (tester, v) async {
      await pumpPage(tester, v, page());
      expect(find.text('Range rings'), findsWidgets);
      expect(find.textContaining('1.2.0'), findsWidgets);
      expect(find.textContaining('Ana Author'), findsWidgets);
      final pos = find.byKey(const Key('permSwitch_position'));
      await scrollTo(tester, pos);
      expect(tester.widget<Switch>(pos).value, isTrue);
      expect(find.text('See your position'), findsOneWidget);
      expect(find.text('Reason for position'), findsOneWidget);
      await tester.tap(pos);
      await tester.pumpAndSettle();
      expect(
        (await api.plugins()).single.permissions
            .firstWhere((p) => p.permission == PermissionDto.position)
            .granted,
        isFalse,
      );
      expect(tester.widget<Switch>(pos).value, isFalse);

      final mute = find.byKey(const Key('muteNoticesSwitch'));
      await scrollTo(tester, mute);
      expect(find.text('Mute notice sounds'), findsOneWidget);
      await tester.tap(mute);
      await tester.pumpAndSettle();
      expect((await api.plugins()).single.noticesMuted, isTrue);
      expect(tester.takeException(), isNull);
      expectFloor(tester, v.floor, 'plugin page');
      await expectNoWhite(tester, v);
    },
  );

  eachVariant('Remove asks first, then deletes the plugin', (tester, v) async {
    await pumpPage(tester, v, page());
    final remove = find.byKey(const Key('removePluginButton'));
    await scrollTo(tester, remove);
    await tester.tap(remove);
    await tester.pumpAndSettle();
    expect(find.text('Remove Range rings?'), findsOneWidget);
    expectFloor(tester, v.floor, 'remove dialog');
    await expectNoWhite(tester, v);
    // No: it stays.
    await tester.tap(find.byKey(const Key('cancelButton')));
    await tester.pumpAndSettle();
    expect(await api.plugins(), hasLength(1));
    // Yes: it goes.
    await tester.tap(remove);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('confirmDeleteButton')));
    await tester.pumpAndSettle();
    expect(await api.plugins(), isEmpty);
  });
}

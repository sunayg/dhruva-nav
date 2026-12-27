// SPDX-License-Identifier: GPL-3.0-or-later

// The plugin file picker of the real platform class, through its seam:
// custom extensions, the any-type fallback (Android may refuse an extension
// with no known type) and the check of the extension after the pick.

import 'package:dhruva/settings/settings_platform.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  DefaultSettingsPlatform platform(
    Future<String?> Function(String title, List<String>? allowed) pick,
  ) => DefaultSettingsPlatform(dataFilePicker: pick);

  test('extensions go to the picker; a matching file is returned', () async {
    List<String>? seen;
    final p = platform((t, a) async {
      seen = a;
      return '/x/wind.GRB2';
    });
    expect(
      await p.pickPluginDataFile(title: 'T', extensions: ['grb2']),
      '/x/wind.GRB2',
    );
    expect(seen, ['grb2']);
  });

  test('no extensions means any file', () async {
    List<String>? seen = ['x'];
    final p = platform((t, a) async {
      seen = a;
      return '/x/anything';
    });
    expect(await p.pickPluginDataFile(title: 'T'), '/x/anything');
    expect(seen, isNull);
  });

  test(
    'a picker that refuses extensions is asked again for any type',
    () async {
      final calls = <List<String>?>[];
      final p = platform((t, a) async {
        calls.add(a);
        if (a != null) throw StateError('Unsupported filter');
        return '/x/wind.grb2';
      });
      expect(
        await p.pickPluginDataFile(title: 'T', extensions: ['grb2']),
        '/x/wind.grb2',
      );
      expect(calls, [
        ['grb2'],
        null,
      ]);
    },
  );

  test('a wrong extension after the pick is a plain refusal', () async {
    final p = platform((t, a) async => a == null ? '/x/notes.txt' : null);
    // Refused custom type, then a file of the wrong type.
    final q = platform((t, a) async {
      if (a != null) throw StateError('Unsupported filter');
      return '/x/notes.txt';
    });
    await expectLater(
      q.pickPluginDataFile(title: 'T', extensions: ['grb2', 'grib']),
      throwsA(
        isA<PickerWrongType>().having((e) => e.allowed, 'allowed', [
          'grb2',
          'grib',
        ]),
      ),
    );
    // Cancelled stays null.
    expect(
      await p.pickPluginDataFile(title: 'T', extensions: ['grb2']),
      isNull,
    );
  });

  test('a picker that cannot be shown is PickerUnavailable', () async {
    final p = platform((t, a) async => throw StateError('no portal'));
    await expectLater(
      p.pickPluginDataFile(title: 'T', extensions: ['grb2']),
      throwsA(isA<PickerUnavailable>()),
    );
  });
}

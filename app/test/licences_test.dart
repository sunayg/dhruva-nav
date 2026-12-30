// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/licences.dart';
import 'package:flutter/foundation.dart' show LicenseRegistry;
import 'package:flutter_test/flutter_test.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('the licences page lists the Rust crates and the font', () async {
    registerLicences();
    final byPackage = <String, String>{};
    await for (final e in LicenseRegistry.licenses) {
      final text = e.paragraphs.map((p) => p.text).join('\n');
      for (final p in e.packages) {
        byPackage[p] = '${byPackage[p] ?? ''}$text';
      }
    }
    for (final name in [
      'ureq',
      'rustls',
      'webpki-roots',
      'sevenz-rust2',
      'zip',
    ]) {
      expect(byPackage[name], isNotNull, reason: name);
      expect(byPackage[name]!.trim(), isNotEmpty, reason: name);
    }
    expect(byPackage['DejaVu Sans'], isNotEmpty);
  });

  test('the licences page credits GeoNames for the place names', () async {
    registerLicences();
    final entry = await LicenseRegistry.licenses.firstWhere(
      (e) => e.packages.contains('GeoNames'),
    );
    expect(
      entry.paragraphs.map((p) => p.text).join(' '),
      'Place names from GeoNames (https://www.geonames.org/), licensed under '
      'Creative Commons Attribution 4.0 '
      '(https://creativecommons.org/licenses/by/4.0/). '
      'Dhruva uses a selection of them.',
    );
  });

  test('parseRustLicences splits crates and keeps the text', () {
    const sep =
        '================================================================================';
    final entries = parseRustLicences(
      '$sep\ncrate: a 1.0.0\nlicence: MIT\n---\nText A\n\nmore\n'
      '$sep\ncrate: b 2.0.0\nlicence: ISC\n---\nText B\n',
    );
    expect(entries.map((e) => e.packages.single), ['a', 'b']);
    expect(
      entries[0].paragraphs.map((p) => p.text).join('\n'),
      contains('Text A'),
    );
    expect(
      entries[0].paragraphs.map((p) => p.text).join('\n'),
      contains('1.0.0'),
    );
  });
}

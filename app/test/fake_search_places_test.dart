// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('the fake records searches and answers as told', () async {
    final fake = FakeEngineApi();
    expect(await fake.searchPlaces('mum'), isEmpty);
    const mumbai = PlaceDto(
      name: 'Mumbai',
      within: 'Maharashtra, India',
      area: PackBoxDto(
        westDeg: 72.88,
        southDeg: 19.07,
        eastDeg: 72.88,
        northDeg: 19.07,
      ),
    );
    fake.places = (query) =>
        query.startsWith('mum') ? const [mumbai] : const [];
    expect(await fake.searchPlaces('mumb'), [mumbai]);
    expect(await fake.searchPlaces('x'), isEmpty);
    expect(fake.placeSearches, ['mum', 'mumb', 'x']);
  });
}

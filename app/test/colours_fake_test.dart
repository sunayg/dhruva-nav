// SPDX-License-Identifier: GPL-3.0-or-later
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  const ask = ColoursAskDto(
    auto: true,
    shown: ColourModeDto.dusk,
    alarmUp: false,
  );

  test('the fake keeps the colours shown until told otherwise', () {
    final engine = FakeEngineApi();
    expect(engine.coloursNow(ask).mode, ColourModeDto.dusk);
    engine.coloursAnswer = (_) => const ColoursNowDto(
      mode: ColourModeDto.night,
      place: ColourPlaceDto.current,
      waiting: false,
      checkInMs: 1000,
    );
    expect(engine.coloursNow(ask).mode, ColourModeDto.night);
    expect(engine.coloursAsks, [ask, ask]);
  });
}

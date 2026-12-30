// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';

/// An engine answer for [FakeEngineApi.coloursAnswer]: the hand choice if
/// there is one, else [mode].
ColoursNowDto Function(ColoursAskDto) answering(
  ColourModeDto mode, {
  ColourPlaceDto place = ColourPlaceDto.current,
  int? nextMs,
  SunEventDto? next,
  bool waiting = false,
  LatLonDto? savePlace,
  int checkInMs = 60000,
}) => (ask) {
  final hand = ask.hand == null
      ? null
      : HandColourDto(mode: ask.hand!.mode, endsMs: ask.hand!.endsMs ?? nextMs);
  return ColoursNowDto(
    mode: hand?.mode ?? mode,
    hand: hand,
    nextMs: nextMs,
    next: next,
    place: place,
    waiting: waiting,
    savePlace: savePlace,
    checkInMs: checkInMs,
  );
};

// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/plugins/notice_sound.dart';

/// Records the notice sound instead of making it.
class FakeNoticeSound implements NoticeSound {
  int plays = 0;
  int stops = 0;
  bool playing = false;

  /// When set, [play] waits for it before the sound is going.
  Completer<void>? holdPlay;

  @override
  Future<void> play() async {
    plays++;
    final hold = holdPlay;
    if (hold != null) await hold.future;
    playing = true;
  }

  @override
  Future<void> stop() async {
    stops++;
    playing = false;
  }
}

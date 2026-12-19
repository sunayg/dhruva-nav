// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/anchor/alarm_service.dart';
import 'package:flutter_test/flutter_test.dart';

/// The native audio side of AndroidAlarmPlayer, in memory.
class FakeAlarmAudio implements AlarmAudio {
  int prepares = 0;
  int freshPrepares = 0;
  int resumes = 0;
  int stops = 0;
  int raises = 0;
  int restores = 0;

  /// Resumed and not stopped since.
  bool sounding = false;

  /// Playback position; it only moves when [advancing].
  int? pos = 100;
  bool advancing = true;

  /// When set, prepare waits for it.
  Completer<void>? holdPrepare;

  final _ended = StreamController<void>.broadcast();
  void end() => _ended.add(null);

  @override
  Stream<void> get ended => _ended.stream;
  @override
  Future<void> raiseVolume() async => raises++;
  @override
  Future<void> restoreVolume() async => restores++;
  @override
  Future<void> prepare({required bool fresh}) async {
    prepares++;
    if (fresh) freshPrepares++;
    final hold = holdPrepare;
    if (hold != null) await hold.future;
  }

  @override
  Future<void> resume() async {
    resumes++;
    sounding = true;
  }

  @override
  Future<void> stop() async {
    stops++;
    sounding = false;
  }

  @override
  Future<int?> position() async {
    if (advancing && pos != null) pos = pos! + 3000;
    return pos;
  }
}

void main() {
  late FakeAlarmAudio audio;
  late AndroidAlarmPlayer player;
  late List<Object> errors;
  late int recoveries;

  const every = Duration(seconds: 3);

  /// Plays again on every interruption, as AnchorWatch does.
  void listenLikeTheWatch() {
    player.interrupted.listen((_) {
      player.play().catchError((Object e) => errors.add(e));
    });
    player.recovered.listen((_) => recoveries++);
  }

  setUp(() {
    audio = FakeAlarmAudio();
    errors = [];
    recoveries = 0;
  });

  testWidgets('plays_once_and_keeps_checking', (tester) async {
    // Built inside the test so its listeners run on the fake clock.
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    unawaited(player.play());
    await tester.pump();
    expect(audio.resumes, 1);
    await tester.pump(every * 5);
    expect(audio.freshPrepares, 0, reason: 'position moves: no rebuild');
    await player.stop();
  });

  testWidgets('stuck_position_rebuilds_the_player', (tester) async {
    // Built inside the test so its listeners run on the fake clock.
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    listenLikeTheWatch();
    audio.advancing = false;
    unawaited(player.play());
    await tester.pump();
    await tester.pump(every); // baseline
    await tester.pump(every); // stuck
    await tester.pump();
    expect(audio.freshPrepares, 1, reason: 'a real rebuild, not a no-op');
    expect(audio.resumes, 2);
    expect(errors, isEmpty);
    await player.stop();
  });

  testWidgets('reports_failure_after_3_failed_restarts_then_recovers', (
    tester,
  ) async {
    // Built inside the test so its listeners run on the fake clock.
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    listenLikeTheWatch();
    audio.advancing = false;
    unawaited(player.play());
    await tester.pump();
    for (var i = 0; i < 4; i++) {
      await tester.pump(every);
    }
    expect(errors, isEmpty, reason: 'two failures so far');
    for (var i = 0; i < 4; i++) {
      await tester.pump(every);
    }
    expect(errors, isNotEmpty, reason: 'third failed restart is told');
    expect(player.playingForTest, isTrue, reason: 'still trying');

    audio.advancing = true;
    await tester.pump(every);
    await tester.pump(every);
    await tester.pump(every);
    expect(recoveries, 1);
    await player.stop();
  });

  testWidgets('ended_event_rebuilds_the_player', (tester) async {
    // Built inside the test so its listeners run on the fake clock.
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    listenLikeTheWatch();
    unawaited(player.play());
    await tester.pump();
    audio.end();
    await tester.pump();
    expect(audio.freshPrepares, 1);
    expect(audio.resumes, 2);
    await player.stop();
  });

  testWidgets('stop_during_pending_play_stays_stopped', (tester) async {
    // Built inside the test so its listeners run on the fake clock.
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    audio.holdPrepare = Completer<void>();
    unawaited(player.play());
    await tester.pump();
    await player.stop();
    audio.holdPrepare!.complete();
    await tester.pump();
    expect(audio.sounding, isFalse);
    expect(audio.resumes, 0);
    expect(player.playingForTest, isFalse);
    expect(player.checkingForTest, isFalse, reason: 'no check timer');
    await tester.pump(every * 3);
    expect(audio.resumes, 0);
  });

  testWidgets('concurrent_plays_share_one_attempt', (tester) async {
    // Built inside the test so its listeners run on the fake clock.
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    audio.holdPrepare = Completer<void>();
    unawaited(player.play());
    unawaited(player.play());
    await tester.pump();
    audio.holdPrepare!.complete();
    await tester.pump();
    expect(audio.prepares, 1);
    expect(audio.resumes, 1);
    await player.stop();
  });

  testWidgets('play_after_stop_during_pending_play_starts_again', (
    tester,
  ) async {
    // Built inside the test so its listeners run on the fake clock.
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    audio.holdPrepare = Completer<void>();
    unawaited(player.play());
    await tester.pump();
    await player.stop();
    final second = Completer<void>();
    audio.holdPrepare = second;
    unawaited(player.play());
    await tester.pump();
    second.complete();
    await tester.pump();
    expect(audio.sounding, isTrue);
    expect(audio.resumes, 1);
    await player.stop();
  });
}

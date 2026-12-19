// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/anchor/alarm_service.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

/// One native player, in memory.
class FakeSound implements AlarmSound {
  FakeSound(this.audio, this.id);

  final FakeAlarmAudio audio;
  final int id;
  bool resumed = false;
  bool stopped = false;
  bool disposed = false;

  /// Sounding: resumed and neither stopped nor disposed since.
  bool get sounding => resumed && !stopped && !disposed;

  /// Event listeners now attached.
  int listeners = 0;
  late final _ended = StreamController<void>.broadcast(
    onListen: () => listeners++,
    onCancel: () => listeners--,
  );
  void end() => _ended.add(null);

  @override
  Stream<void> get ended => _ended.stream;

  @override
  Future<void> resume() async {
    audio.resumes++;
    final hold = audio.holdResume;
    if (hold != null) await hold.future;
    resumed = true;
    stopped = false;
  }

  @override
  Future<void> stop() async {
    audio.stops++;
    final hold = audio.holdStop;
    if (hold != null) await hold.future;
    final fail = audio.failStop;
    if (fail != null) throw fail;
    stopped = true;
  }

  @override
  Future<void> dispose() async {
    audio.disposes++;
    final hold = audio.holdStop;
    if (hold != null) await hold.future;
    final fail = audio.failStop;
    if (fail != null) throw fail;
    disposed = true;
  }

  @override
  Future<int?> position() async {
    if (advancing && audio.pos != null) audio.pos = audio.pos! + 3000;
    return audio.pos;
  }

  bool get advancing => audio.advancing;
}

/// The native audio side of AndroidAlarmPlayer, in memory.
class FakeAlarmAudio implements AlarmAudio {
  /// Players built (each with its own id), and those after the first.
  int prepares = 0;
  int freshPrepares = 0;
  int resumes = 0;
  int stops = 0;
  int disposes = 0;
  int raises = 0;
  int restores = 0;

  final sounds = <FakeSound>[];

  /// The newest player built.
  FakeSound get last => sounds.last;

  /// Any player is sounding.
  bool get sounding => sounds.any((s) => s.sounding);

  /// Playback position; it only moves when [advancing].
  int? pos = 100;
  bool advancing = true;

  /// When set, a build waits for it.
  Completer<void>? holdPrepare;

  /// When set, a build that is no longer wanted finishes anyway (a broken
  /// AlarmAudio); the player must throw its player away.
  bool ignoreLive = false;

  /// When set, a build ends with this error once released.
  Object? failPrepare;

  /// When set, resume waits for it.
  Completer<void>? holdResume;

  /// When set, stop and dispose wait for it.
  Completer<void>? holdStop;

  /// When set, stop and dispose throw it and the sound goes on.
  Object? failStop;

  /// The newest player ends by itself.
  void end() => last.end();

  @override
  Future<void> raiseVolume() async => raises++;
  @override
  Future<void> restoreVolume() async => restores++;

  /// Two builds were waiting at once (unavoidable when one never answers).
  bool overlapped = false;
  int _preparing = 0;

  @override
  Future<AlarmSound> build(bool Function() live) async {
    prepares++;
    if (prepares > 1) freshPrepares++;
    if (++_preparing > 1) overlapped = true;
    final fail = failPrepare;
    try {
      final hold = holdPrepare;
      if (hold != null) await hold.future;
    } finally {
      _preparing--;
    }
    if (fail != null) throw fail;
    final s = FakeSound(this, sounds.length);
    sounds.add(s);
    if (!live() && !ignoreLive) {
      await s.dispose();
      throw const AlarmAbandoned();
    }
    return s;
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
    await tester.pump(every); // stuck once: could be a slow check
    await tester.pump();
    expect(audio.freshPrepares, 0, reason: 'one stuck reading is not enough');
    await tester.pump(every); // stuck twice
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
    // Each failure: a baseline reading, then two stuck ones.
    for (var i = 0; i < 7; i++) {
      await tester.pump(every);
    }
    expect(errors, isEmpty, reason: 'two failures so far');
    for (var i = 0; i < 2; i++) {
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

  testWidgets('new_play_waits_for_stale_play_from_before_stop', (tester) async {
    // Built inside the test so its listeners run on the fake clock.
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    final first = Completer<void>();
    audio.holdPrepare = first;
    unawaited(player.play());
    await tester.pump();
    await player.stop();
    final second = Completer<void>();
    audio.holdPrepare = second;
    unawaited(player.play());
    await tester.pump();
    expect(audio.prepares, 1, reason: 'waits for the stale play to end');

    first.complete(); // completes AFTER the second play began
    await tester.pump();
    expect(audio.prepares, 2);
    second.complete();
    await tester.pump();
    expect(audio.overlapped, isFalse);
    expect(audio.sounding, isTrue);
    expect(audio.resumes, 1);
    expect(player.playingForTest, isTrue);
    await player.stop();
  });

  testWidgets('play_that_never_answers_times_out_and_reports', (tester) async {
    // Built inside the test so its listeners run on the fake clock.
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    audio.holdPrepare = Completer<void>(); // never completes
    player.play().catchError((Object e) => errors.add(e));
    await tester.pump(const Duration(seconds: 9));
    expect(errors, isEmpty);
    await tester.pump(const Duration(seconds: 2));
    expect(errors, hasLength(1), reason: 'SOUND FAILED, not silence');

    audio.holdPrepare = null;
    unawaited(player.play());
    await tester.pump();
    expect(audio.freshPrepares, 1, reason: 'rebuilt after the timeout');
    expect(audio.sounding, isTrue);
    await player.stop();
  });

  testWidgets('no_position_check_while_a_play_is_in_flight', (tester) async {
    // Built inside the test so its listeners run on the fake clock.
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    listenLikeTheWatch();
    audio.advancing = false;
    unawaited(player.play());
    await tester.pump();
    await tester.pump(every * 2);
    audio.holdPrepare = Completer<void>(); // the rebuild will hang a while
    await tester.pump(every); // third reading: first failure, rebuild starts
    await tester.pump();
    expect(player.failuresForTest, 1);
    await tester.pump(const Duration(seconds: 8));
    expect(player.failuresForTest, 1, reason: 'no checks during the rebuild');
    audio.holdPrepare!.complete();
    await tester.pump();
    await player.stop();
  });

  // Fix round 4 (written against the round-3 interface first).
  testWidgets('stop_that_fails_is_reported', (tester) async {
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    unawaited(player.play());
    await tester.pump();
    audio.failStop = StateError('player hung');
    Object? error;
    await player.stop().catchError((Object e) => error = e);
    expect(error, isNotNull, reason: 'a failed stop must not look stopped');
  });

  testWidgets('play_after_stop_errors_within_one_bound', (tester) async {
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    audio.holdPrepare = Completer<void>(); // the platform never answers
    unawaited(player.play().catchError((Object _) {}));
    await tester.pump(const Duration(seconds: 5));
    await player.stop();
    player.play().catchError((Object e) => errors.add(e));
    await tester.pump(const Duration(seconds: 9));
    expect(errors, isEmpty);
    await tester.pump(const Duration(seconds: 2));
    expect(errors, hasLength(1), reason: 'SOUND FAILED within 10 s');
    await player.stop();
  });

  // Fix round 4: stale work never touches the live player.
  testWidgets('stale_build_after_timeout_is_thrown_away', (tester) async {
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    var interruptions = 0;
    player.interrupted.listen((_) => interruptions++);
    final first = Completer<void>();
    audio.holdPrepare = first;
    audio.ignoreLive = true;
    player.play().catchError((Object e) => errors.add(e));
    await tester.pump(const Duration(seconds: 11));
    expect(errors, hasLength(1));

    audio.holdPrepare = null;
    await player.play();
    final live = audio.last;
    expect(live.sounding, isTrue);

    first.complete(); // the hung build answers at last
    await tester.pump();
    final stale = audio.sounds.firstWhere((s) => s != live);
    expect(stale.resumed, isFalse, reason: 'the stale player never plays');
    expect(stale.disposed, isTrue, reason: 'and is thrown away');
    expect(live.sounding, isTrue);
    expect(live.listeners, 1, reason: 'one listener on the live player');

    live.end();
    await tester.pump();
    expect(interruptions, 1, reason: 'one end, one interruption');
    await player.stop();
  });

  testWidgets('late_error_from_stale_play_does_not_force_a_rebuild', (
    tester,
  ) async {
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    final first = Completer<void>();
    audio.holdPrepare = first;
    audio.failPrepare = StateError('late failure');
    player.play().catchError((Object e) => errors.add(e));
    await tester.pump(const Duration(seconds: 11));

    audio.holdPrepare = null;
    audio.failPrepare = null;
    await player.play();
    final built = audio.prepares;
    first.complete(); // the stale build fails now
    await tester.pump();
    unawaited(player.play()); // e.g. the watch plays again
    await tester.pump();
    await tester.pump(every * 3);
    expect(audio.prepares, built, reason: 'no rebuild from stale work');
    expect(audio.sounding, isTrue);
    await player.stop();
  });

  testWidgets('ended_during_a_play_in_flight_is_ignored', (tester) async {
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    await player.play();
    audio.holdResume = Completer<void>();
    unawaited(player.play()); // a second play, still resuming
    await tester.pump();
    audio.end();
    await tester.pump();
    expect(player.failuresForTest, 0);
    audio.holdResume!.complete();
    await tester.pump();
    await player.stop();
  });

  testWidgets('abandoned_resume_after_stop_is_stopped', (tester) async {
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    audio.holdResume = Completer<void>();
    unawaited(player.play());
    await tester.pump();
    await player.stop();
    audio.holdResume!.complete(); // the resume lands after Stop
    await tester.pump();
    expect(audio.sounding, isFalse);
  });

  testWidgets('stop_that_hangs_is_reported_within_the_bound', (tester) async {
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    await player.play();
    audio.holdStop = Completer<void>(); // never answers
    Object? error;
    unawaited(player.stop().catchError((Object e) => error = e));
    await tester.pump(const Duration(seconds: 9));
    expect(error, isNull);
    await tester.pump(const Duration(seconds: 2));
    expect(error, isNotNull, reason: 'a hung stop must not look stopped');
  });

  testWidgets('stop_again_silences_a_sound_left_on', (tester) async {
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    await player.play();
    audio.failStop = StateError('player hung');
    await expectLater(player.stop(), throwsA(anything));
    expect(audio.sounding, isTrue);
    audio.failStop = null;
    await player.stop();
    expect(audio.sounding, isFalse, reason: 'the retry reached it');
  });

  testWidgets('stop_during_a_rebuild_stops_the_old_player', (tester) async {
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    listenLikeTheWatch();
    await player.play();
    final old = audio.last;
    audio.holdPrepare = Completer<void>();
    audio.end(); // rebuild starts and hangs
    await tester.pump();
    await player.stop();
    expect(old.sounding, isFalse);
    audio.holdPrepare!.complete();
    await tester.pump();
    expect(audio.sounding, isFalse);
  });

  // Final review: a native player that is already gone is silent. Its
  // stop and dispose fail with audioplayers' "not created or disposed".
  testWidgets('stop_of_a_player_that_is_gone_counts_as_stopped', (
    tester,
  ) async {
    player = AndroidAlarmPlayer(audio: audio, checkEvery: every);
    await player.play();
    audio.failStop = PlatformException(
      code: 'AndroidAudioError',
      message: 'Player has not yet been created or has already been disposed.',
    );
    await player.stop(); // must not throw: nothing can be sounding
    await player.stop(); // and nothing is left over to retry
    expect(isPlayerGone(audio.failStop!), isTrue);
    expect(isPlayerGone(StateError('player hung')), isFalse);
  });
}

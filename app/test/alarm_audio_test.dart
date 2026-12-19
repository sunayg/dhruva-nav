// SPDX-License-Identifier: GPL-3.0-or-later

// The real AudioplayersAlarmAudio against an in-memory audioplayers
// platform: which native calls it makes, on which player id, when a call
// hangs, fails or is no longer wanted.

import 'dart:async';
import 'dart:typed_data';

import 'package:audioplayers_platform_interface/audioplayers_platform_interface.dart';
import 'package:dhruva/anchor/alarm_service.dart';
import 'package:flutter_test/flutter_test.dart';

class FakePlatform extends AudioplayersPlatformInterface {
  /// Every call as "method id", in order.
  final calls = <String>[];

  /// A call to hold: "method" waits for the completer (once).
  final holds = <String, Completer<void>>{};

  /// A call to fail: "method" throws (once).
  final fails = <String, Object>{};

  final _events = <String, StreamController<AudioEvent>>{};

  void emit(String id, AudioEventType type) =>
      _events[id]?.add(AudioEvent(eventType: type));

  List<String> callsOn(String id) =>
      calls.where((c) => c.endsWith(' $id')).toList();

  Future<void> _call(String method, String id) async {
    calls.add('$method $id');
    final hold = holds.remove(method);
    if (hold != null) await hold.future;
    final fail = fails.remove(method);
    if (fail != null) throw fail;
  }

  @override
  Future<void> create(String playerId) => _call('create', playerId);
  @override
  Future<void> dispose(String playerId) => _call('dispose', playerId);
  @override
  Future<void> stop(String playerId) => _call('stop', playerId);
  @override
  Future<void> resume(String playerId) => _call('resume', playerId);
  @override
  Future<void> setAudioContext(String playerId, AudioContext audioContext) =>
      _call('setAudioContext', playerId);
  @override
  Future<void> setReleaseMode(String playerId, ReleaseMode releaseMode) =>
      _call('setReleaseMode', playerId);
  @override
  Future<void> setSourceBytes(
    String playerId,
    Uint8List bytes, {
    String? mimeType,
  }) => _call('setSourceBytes', playerId);
  @override
  Future<void> setVolume(String playerId, double volume) =>
      _call('setVolume', playerId);
  @override
  Future<int?> getCurrentPosition(String playerId) async {
    await _call('getCurrentPosition', playerId);
    return 0;
  }

  @override
  Stream<AudioEvent> getEventStream(String playerId) =>
      (_events[playerId] ??= StreamController<AudioEvent>.broadcast()).stream;

  @override
  dynamic noSuchMethod(Invocation invocation) =>
      throw UnimplementedError('${invocation.memberName}');
}

class FakeGlobal implements GlobalAudioplayersPlatformInterface {
  int inits = 0;
  @override
  Future<void> init() async => inits++;
  @override
  dynamic noSuchMethod(Invocation invocation) =>
      throw UnimplementedError('${invocation.memberName}');
}

/// Lets pending platform calls and events run (real async: the asset
/// bundle does not answer under the fake clock of testWidgets).
Future<void> settle() => Future<void>.delayed(const Duration(milliseconds: 20));

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  late FakePlatform platform;
  late AudioplayersAlarmAudio audio;

  setUp(() {
    platform = FakePlatform();
    audio = AudioplayersAlarmAudio(platform: platform, global: FakeGlobal());
  });

  String idOf(int n) => platform.calls
      .where((c) => c.startsWith('create '))
      .elementAt(n)
      .substring('create '.length);

  test('each_build_has_its_own_player_id', () async {
    final a = await audio.build(() => true);
    final b = await audio.build(() => true);
    expect(idOf(0), isNot(idOf(1)));
    await a.dispose();
    expect(platform.callsOn(idOf(1)), isNot(contains('dispose ${idOf(1)}')));
    await b.resume();
    expect(platform.calls.last, 'resume ${idOf(1)}');
  });

  test('stale_build_makes_no_more_calls_and_disposes_itself', () async {
    final hold = Completer<void>();
    platform.holds['setAudioContext'] = hold;
    var live = true;
    Object? error;
    unawaited(
      audio
          .build(() => live)
          .then<void>(
            (_) {},
            onError: (Object e) {
              error = e;
            },
          ),
    );
    await settle();
    live = false; // timed out or stopped while the call hung
    final fresh = await audio.build(() => true);
    hold.complete(); // the hung call answers at last
    await settle();
    expect(error, isA<AlarmAbandoned>());
    final stale = idOf(0);
    expect(platform.callsOn(stale), [
      'create $stale',
      'setAudioContext $stale',
      'dispose $stale',
    ], reason: 'nothing more after the hung call, then its own dispose');
    await fresh.resume();
    expect(platform.callsOn(idOf(1)), contains('resume ${idOf(1)}'));
    expect(platform.callsOn(idOf(1)), isNot(contains('dispose ${idOf(1)}')));
  });

  test('create_that_throws_is_disposed', () async {
    platform.fails['create'] = StateError('native create failed');
    await expectLater(audio.build(() => true), throwsStateError);
    expect(platform.calls, ['create ${idOf(0)}', 'dispose ${idOf(0)}']);
  });

  test('one_complete_event_ends_once_and_none_after_dispose', () async {
    final a = await audio.build(() => true);
    var ends = 0;
    a.ended.listen((_) => ends++);
    platform.emit(idOf(0), AudioEventType.complete);
    await settle();
    expect(ends, 1);
    await a.dispose();
    platform.emit(idOf(0), AudioEventType.complete);
    await settle();
    expect(ends, 1);
  });
}

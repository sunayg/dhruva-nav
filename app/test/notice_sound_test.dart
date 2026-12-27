// SPDX-License-Identifier: GPL-3.0-or-later

// The Android notice player after the alarm's one-time audioplayers reset
// (it disposes every player): the next notice still plays.

import 'package:audioplayers_platform_interface/audioplayers_platform_interface.dart';
import 'package:dhruva/plugins/notice_sound.dart';
import 'package:flutter_test/flutter_test.dart';

class _FakeAudio implements AudioplayersPlatformInterface {
  final live = <String>{};
  final resumed = <String>[];
  final disposed = <String>[];

  /// Ids forgotten by a global reset.
  void reset() => live.clear();

  @override
  Future<void> create(String playerId) async => live.add(playerId);

  @override
  Future<void> dispose(String playerId) async {
    live.remove(playerId);
    disposed.add(playerId);
  }

  @override
  Future<void> resume(String playerId) async {
    if (!live.contains(playerId)) throw StateError('no player $playerId');
    resumed.add(playerId);
  }

  @override
  Future<void> stop(String playerId) async {
    if (!live.contains(playerId)) throw StateError('no player $playerId');
  }

  @override
  dynamic noSuchMethod(Invocation i) => Future<void>.value();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test(
    'after every player was disposed, the next notice still plays',
    () async {
      final audio = _FakeAudio();
      final sound = AndroidNoticeSound(platform: audio);
      await sound.play();
      expect(audio.resumed, hasLength(1));
      audio.reset(); // the alarm's global init
      await sound.play();
      expect(audio.resumed, hasLength(2));
      await sound.stop();
    },
  );

  test('each play uses its own player; the old one is disposed', () async {
    final audio = _FakeAudio();
    final sound = AndroidNoticeSound(platform: audio);
    await sound.play();
    await sound.play();
    expect(audio.resumed.toSet(), hasLength(2));
    expect(audio.disposed, hasLength(1));
  });
}

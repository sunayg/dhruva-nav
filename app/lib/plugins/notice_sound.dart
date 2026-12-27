// SPDX-License-Identifier: GPL-3.0-or-later

/// The quiet sound of a plugin notice. It has its own player, apart from the
/// alarm's: the normal audio stream, played once, never looped, and never
/// touching the alarm player or its volume. It never calls the audio
/// plugin's global init (that disposes every player, the alarm's too).
library;

import 'dart:async';
import 'dart:io';

import 'package:audioplayers_platform_interface/audioplayers_platform_interface.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

const noticeAsset = 'assets/sounds/notice.wav';

abstract class NoticeSound {
  /// Play the sound once. Never throws: a sound that fails is only logged.
  Future<void> play();

  /// Stop it now, if it plays.
  Future<void> stop();
}

NoticeSound defaultNoticeSound() =>
    Platform.isAndroid ? AndroidNoticeSound() : DesktopNoticeSound();

/// Linux: one run of a command-line player.
class DesktopNoticeSound implements NoticeSound {
  static const players = ['pw-play', 'paplay', 'gst-launch-1.0'];

  Process? _process;
  String? _file;
  int _gen = 0;

  Future<String> _soundFile() async {
    final existing = _file;
    if (existing != null) return existing;
    final bytes = await rootBundle.load(noticeAsset);
    final dir = await Directory.systemTemp.createTemp('dhruva-notice');
    final f = File('${dir.path}/notice.wav');
    await f.writeAsBytes(
      bytes.buffer.asUint8List(bytes.offsetInBytes, bytes.lengthInBytes),
    );
    return _file = f.path;
  }

  @override
  Future<void> play() async {
    final gen = ++_gen;
    try {
      final file = await _soundFile();
      for (final cmd in [
        ['pw-play', file],
        ['paplay', file],
        ['gst-launch-1.0', '-q', 'playbin', 'uri=${Uri.file(file)}'],
      ]) {
        if (gen != _gen) return; // stopped meanwhile
        try {
          final p = await Process.start(cmd.first, cmd.sublist(1));
          if (gen != _gen) {
            p.kill();
            return;
          }
          _process = p;
          return;
        } on ProcessException {
          continue;
        }
      }
      debugPrint('Notice sound: no sound player found');
    } catch (e) {
      debugPrint('Notice sound: $e');
    }
  }

  @override
  Future<void> stop() async {
    _gen++;
    _process?.kill();
    _process = null;
  }
}

/// Android: a player of its own on the notification stream, with no audio
/// focus (a notice never takes the sound from a call or the alarm). A fresh
/// player id for every play, as the alarm does: the alarm's one-time
/// audioplayers reset disposes every player, so an id kept from before it
/// would be dead.
class AndroidNoticeSound implements NoticeSound {
  AndroidNoticeSound({AudioplayersPlatformInterface? platform})
    : _p = platform ?? AudioplayersPlatformInterface.instance;

  static const _idBase = 'dhruva-plugin-notice';

  final AudioplayersPlatformInterface _p;
  int _next = 0;
  int _gen = 0;
  String? _current;

  Future<void> _drop(String? id) async {
    if (id == null) return;
    try {
      await _p.dispose(id);
    } catch (e) {
      debugPrint('Notice sound: dispose failed: $e');
    }
  }

  @override
  Future<void> play() async {
    final gen = ++_gen;
    final old = _current;
    _current = null;
    await _drop(old);
    final id = '$_idBase-${_next++}';
    try {
      await _p.create(id);
      _current = id;
      await _p.setAudioContext(
        id,
        AudioContext(
          android: const AudioContextAndroid(
            usageType: AndroidUsageType.notification,
            contentType: AndroidContentType.sonification,
            audioFocus: AndroidAudioFocus.none,
          ),
        ),
      );
      await _p.setReleaseMode(id, ReleaseMode.release);
      final bytes = await rootBundle.load(noticeAsset);
      if (gen != _gen) return;
      await _p.setSourceBytes(
        id,
        bytes.buffer.asUint8List(bytes.offsetInBytes, bytes.lengthInBytes),
        mimeType: 'audio/wav',
      );
      if (gen != _gen) return;
      await _p.resume(id);
    } catch (e) {
      debugPrint('Notice sound: $e');
      if (_current == id) _current = null;
      await _drop(id);
    }
  }

  @override
  Future<void> stop() async {
    _gen++;
    final id = _current;
    if (id == null) return;
    try {
      await _p.stop(id);
    } catch (e) {
      debugPrint('Notice sound: stop failed: $e');
    }
  }
}

// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart';

/// [source] with a cancel that finishes at once (issue #76).
///
/// The bridge's engine event stream is an async* generator waiting in
/// `await for` on a ReceivePort. Its cancel only completes when the engine
/// sends its next event, and with no position source none may ever come,
/// so `await sub.cancel()` would hang. Here the source is still cancelled,
/// but nobody waits for that to finish; it ends with the next event.
/// Events, errors, the end, pause and resume pass through unchanged.
Stream<T> cancelAtOnce<T>(Stream<T> source) {
  StreamSubscription<T>? sub;
  late final StreamController<T> out;
  out = StreamController<T>(
    sync: true,
    onListen: () {
      sub = source.listen(out.add, onError: out.addError, onDone: out.close);
    },
    onPause: () => sub?.pause(),
    onResume: () => sub?.resume(),
    onCancel: () {
      final s = sub;
      sub = null;
      s?.cancel().catchError((Object e) {
        debugPrint('Dhruva: engine events cancel failed: $e');
      });
      // Returning nothing: the caller's cancel completes now.
    },
  );
  return out.stream;
}

// SPDX-License-Identifier: GPL-3.0-or-later

// The engine event stream must finish a cancel at once, even when the
// engine never sends another event (issue #76). The bridge's stream is an
// async* generator waiting in `await for` on a ReceivePort: its own cancel
// only completes when the next event arrives.

import 'dart:async';
import 'dart:isolate';

import 'package:dhruva/engine/cancel_at_once.dart';
import 'package:flutter_test/flutter_test.dart';

/// A stream built the way flutter_rust_bridge builds one: an async*
/// generator over a ReceivePort. [port] closes when the generator ends.
(Stream<int>, ReceivePort) bridgeLike() {
  final port = ReceivePort();
  Stream<int> gen() async* {
    try {
      await for (final raw in port) {
        yield raw as int;
      }
    } finally {
      port.close();
    }
  }

  return (gen(), port);
}

/// Whether [f] completes within [d] of real time.
Future<bool> completesWithin(Future<void> f, Duration d) =>
    Future.any([f.then((_) => true), Future<bool>.delayed(d, () => false)]);

void main() {
  const soon = Duration(milliseconds: 500);

  test(
    'a bridge-like stream alone hangs on cancel when no event comes',
    () async {
      // The fault the wrapper exists for: if this ever stops hanging, the
      // test below no longer proves anything.
      final (s, port) = bridgeLike();
      final sub = s.listen((_) {});
      port.sendPort.send(1);
      await pumpEventQueue();
      expect(await completesWithin(sub.cancel(), soon), isFalse);
      port.sendPort.send(2); // let it finish
    },
  );

  test('cancel finishes at once when no event ever comes', () async {
    final (s, port) = bridgeLike();
    final got = <int>[];
    final sub = cancelAtOnce(s).listen(got.add);
    port.sendPort.send(1);
    await pumpEventQueue();
    expect(got, [1]);
    expect(await completesWithin(sub.cancel(), soon), isTrue);
    // A later event is not delivered, and it lets the source end.
    port.sendPort.send(2);
    await pumpEventQueue();
    expect(got, [1]);
  });

  test('cancel finishes at once before any event came', () async {
    final (s, port) = bridgeLike();
    final sub = cancelAtOnce(s).listen((_) {});
    await pumpEventQueue();
    expect(await completesWithin(sub.cancel(), soon), isTrue);
    port.sendPort.send(1);
  });

  test('a failing source cancel does not fail the cancel', () async {
    final c = StreamController<int>(
      onCancel: () => Future<void>.error(StateError('cancel failed')),
    );
    final sub = cancelAtOnce(c.stream).listen((_) {});
    await expectLater(sub.cancel(), completes);
    await pumpEventQueue();
  });

  test('events, errors and the end pass through', () async {
    // The end matters: the anchor watch treats an ended stream as
    // unmonitored and sounds.
    final c = StreamController<int>();
    final events = <Object>[];
    final done = Completer<void>();
    cancelAtOnce(c.stream).listen(
      events.add,
      onError: (Object e) => events.add('error $e'),
      onDone: done.complete,
    );
    c
      ..add(1)
      ..addError('bad')
      ..add(2);
    await c.close();
    await done.future;
    expect(events, [1, 'error bad', 2]);
  });

  test('pause and resume reach the source', () async {
    final c = StreamController<int>();
    final sub = cancelAtOnce(c.stream).listen((_) {});
    await pumpEventQueue();
    sub.pause();
    await pumpEventQueue();
    expect(c.isPaused, isTrue);
    sub.resume();
    await pumpEventQueue();
    expect(c.isPaused, isFalse);
    await sub.cancel();
  });
}

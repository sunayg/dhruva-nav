// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/downloads/network_state.dart';

/// A [NetworkState] a test sets with [set].
class FakeNetworkState implements NetworkState {
  FakeNetworkState([this._metered = false]);

  bool _metered;
  final _changes = StreamController<bool>.broadcast();
  Completer<bool>? _held;

  @override
  Future<bool> metered() async => _held == null ? _metered : _held!.future;

  /// Hold the next answers to [metered] until [release].
  void hold() => _held = Completer<bool>();

  /// Answer the held [metered] calls with [metered].
  void release(bool metered) {
    _metered = metered;
    _held?.complete(metered);
    _held = null;
  }

  /// True when the fake cannot tell (Linux without NetworkManager).
  bool unknownNetwork = false;

  @override
  Future<bool> unknown() async => unknownNetwork;

  @override
  Stream<bool> get meteredChanges => _changes.stream;

  /// Change the network, as the system would.
  void set(bool metered) {
    _metered = metered;
    _changes.add(metered);
  }

  Future<void> close() => _changes.close();
}

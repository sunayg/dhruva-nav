// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:dhruva/downloads/network_state.dart';

/// A [NetworkState] a test sets with [set].
class FakeNetworkState implements NetworkState {
  FakeNetworkState([this._metered = false]);

  bool _metered;
  final _changes = StreamController<bool>.broadcast();

  @override
  Future<bool> metered() async => _metered;

  @override
  Stream<bool> get meteredChanges => _changes.stream;

  /// Change the network, as the system would.
  void set(bool metered) {
    _metered = metered;
    _changes.add(metered);
  }

  Future<void> close() => _changes.close();
}

// SPDX-License-Identifier: GPL-3.0-or-later

/// Whether the network in use is metered (mobile data). The real one for
/// Android and Linux comes with the Android service (Task 10); until then
/// [DefaultNetworkState] says "not metered".
abstract class NetworkState {
  /// True on mobile data or another metered network.
  Future<bool> metered();

  /// Each change of [metered], as it happens.
  Stream<bool> get meteredChanges;
}

/// Reports an unmetered network and never changes.
class DefaultNetworkState implements NetworkState {
  const DefaultNetworkState();

  @override
  Future<bool> metered() async => false;

  @override
  Stream<bool> get meteredChanges => const Stream.empty();
}

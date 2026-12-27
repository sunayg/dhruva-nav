// SPDX-License-Identifier: GPL-3.0-or-later

/// Whether the network in use is metered (mobile data). Android asks the
/// system; Linux asks NetworkManager when it can (`download_service.dart`).
/// [DefaultNetworkState] says "not metered" (tests, and builds without a
/// platform).
abstract class NetworkState {
  /// True on mobile data or another metered network.
  Future<bool> metered();

  /// True when the platform cannot tell. An unknown network counts as
  /// metered for updates (they wait for Wi-Fi) but not for a first
  /// download.
  Future<bool> unknown();

  /// Each change of [metered], as it happens.
  Stream<bool> get meteredChanges;
}

/// Reports an unmetered network and never changes.
class DefaultNetworkState implements NetworkState {
  const DefaultNetworkState();

  @override
  Future<bool> metered() async => false;

  @override
  Future<bool> unknown() async => false;

  @override
  Stream<bool> get meteredChanges => const Stream.empty();
}

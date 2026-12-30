// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart';

import '../engine/engine_api.dart';
import '../widgets/dhruva_page.dart'
    show actionErrorText, errorText, failedText;
import 'settings_summary.dart' show depthText;

/// The chart's strip while the saved depths are lost or could not be read.
/// [safetyM] is the safety depth in use, null when not known.
String s52StripText(double? safetyM) => safetyM == null
    ? 'Check your safety depth.'
    // The number and its unit never break apart.
    : 'Check your safety depth. It is back to '
          '${depthText(safetyM)}\u00a0m.';

/// One of the three depths of vector charts.
enum Depth { shallow, safety, deep }

extension DepthOf on S52SettingsDto {
  /// The depth [which], in metres.
  double depthM(Depth which) => switch (which) {
    Depth.shallow => shallowM,
    Depth.safety => safetyM,
    Depth.deep => deepM,
  };
}

/// The S-52 settings of vector charts, as the Depths and Detail pages show
/// and save them.
///
/// The engine holds the settings and checks them; the order of the depths is
/// checked here too, so the reason can be said in the page's words.
///
/// Saves go one after the other, each on top of what the one before left.
/// While the saved settings could not be read, the category and switches
/// apply but the engine does not store them: it keeps the unreadable value
/// until a depth is saved.
class S52SettingsStore extends ChangeNotifier {
  S52SettingsStore(this.api) {
    // Subscribe first, then read: another device may change the settings
    // while a page is open.
    _sub = api.events().listen((e) {
      // The depths are in the data file: it may be lost, or open later.
      if (e.kind == EngineEventKind.chartsChanged ||
          e.kind == EngineEventKind.dataStore) {
        _refresh();
      }
    });
    try {
      _saved = api.s52Settings();
    } catch (e) {
      _error = failedText('Could not read the settings', e);
    }
    _restoreError = _readRestoreError();
  }

  final EngineApi api;
  StreamSubscription<EngineEventDto>? _sub;
  Future<void> _queue = Future.value();
  bool _disposed = false;

  S52SettingsDto? _saved;
  String? _restoreError;
  String? _error;

  /// What the engine has now; null when it could not be read.
  S52SettingsDto? get saved => _saved;

  /// The engine could not read the saved settings on start (it uses the
  /// defaults until a depth is saved).
  String? get restoreError => _restoreError;

  /// Why the settings could not be read, or the category or a switch could
  /// not be saved.
  String? get error => _error;

  String? _readRestoreError() {
    try {
      return api.s52RestoreError();
    } catch (e) {
      return errorText(e);
    }
  }

  void _refresh() {
    final S52SettingsDto now;
    try {
      now = api.s52Settings();
    } catch (_) {
      return;
    }
    // Read at last: the message that it could not be is over.
    if (_saved == null) _error = null;
    _saved = now;
    _restoreError = _readRestoreError();
    _notify();
  }

  void _notify() {
    if (!_disposed) notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    _sub?.cancel();
    super.dispose();
  }

  Future<T> _inTurn<T>(Future<T> Function() save) {
    final run = _queue.then((_) => save());
    // The next save runs even when this one failed.
    _queue = run.then<void>((_) {}, onError: (_) {});
    return run;
  }

  /// Saves the depth [which] as [change] makes it from the value in force
  /// when its turn comes; null from [change] means it was not a number.
  /// Returns why nothing was saved, or null. Runs to the end even after
  /// [dispose], so a depth set just before leaving is not lost.
  Future<String?> setDepth(
    Depth which,
    double? Function(double inForceM) change,
  ) => _inTurn(() async {
    final saved = _saved;
    if (saved == null) return 'Could not read the settings';
    final value = change(saved.depthM(which));
    if (value == null) return 'Type a number, like 2.5';
    final next = _with(
      saved,
      shallowM: which == Depth.shallow ? value : null,
      safetyM: which == Depth.safety ? value : null,
      deepM: which == Depth.deep ? value : null,
    );
    // Saving unchanged depths confirms the defaults after a restore error.
    if (next == saved && _restoreError == null) return null;
    final bad = _orderReason(which, next);
    if (bad != null) return bad;
    try {
      await api.saveS52Depths(next);
    } catch (e) {
      return actionErrorText(api, e);
    }
    _saved = next;
    _restoreError = _readRestoreError();
    _notify();
    return null;
  });

  static String? _orderReason(Depth which, S52SettingsDto s) {
    if (s.shallowM > s.safetyM) {
      return which == Depth.shallow
          ? "Shallow can't be deeper than safety"
          : "Safety can't be less than shallow";
    }
    if (s.safetyM > s.deepM) {
      return which == Depth.deep
          ? "Deep can't be less than safety"
          : "Safety can't be deeper than deep";
    }
    return null;
  }

  Future<void> setCategory(DisplayCategoryDto c) =>
      _change((s) => _with(s, category: c));

  Future<void> setShowSoundings(bool on) =>
      _change((s) => _with(s, showSoundings: on));

  Future<void> setText(bool on) => _change((s) => _with(s, text: on));

  Future<void> setShowNames(bool on) => _change((s) => _with(s, showNames: on));

  Future<void> setShowLights(bool on) =>
      _change((s) => _with(s, showLightDescriptions: on));

  Future<void> _change(S52SettingsDto Function(S52SettingsDto) change) =>
      _inTurn(() async {
        final saved = _saved;
        if (saved == null) return;
        final next = change(saved);
        try {
          await api.setS52Settings(next);
          _saved = next;
          _error = null;
          _restoreError = _readRestoreError();
        } catch (e) {
          _error = actionErrorText(api, e);
        }
        _notify();
      });

  /// [s] with the given fields changed: every save goes through here, so
  /// none drops a field.
  static S52SettingsDto _with(
    S52SettingsDto s, {
    double? shallowM,
    double? safetyM,
    double? deepM,
    DisplayCategoryDto? category,
    bool? text,
    bool? showNames,
    bool? showLightDescriptions,
    bool? showSoundings,
  }) => S52SettingsDto(
    shallowM: shallowM ?? s.shallowM,
    safetyM: safetyM ?? s.safetyM,
    deepM: deepM ?? s.deepM,
    category: category ?? s.category,
    text: text ?? s.text,
    showNames: showNames ?? s.showNames,
    showLightDescriptions: showLightDescriptions ?? s.showLightDescriptions,
    showSoundings: showSoundings ?? s.showSoundings,
  );
}

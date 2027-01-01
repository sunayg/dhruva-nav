// SPDX-License-Identifier: GPL-3.0-or-later

/// A tap that picks a row of a panel also asks when the boat is at that
/// place, but only once the plugin has drawn the picked row: its layer has
/// been written and its panel has changed.
library;

import 'dart:async';

/// The engine holds a layer's second write of a second back this long, so
/// the redraw is over when nothing has come for this long.
const _held = Duration(milliseconds: 1100);

/// The longest wait for the redraw.
const _longest = Duration(seconds: 3);

/// One wait at a time. Whatever the person does next calls it off.
class PanelTime {
  ({String plugin, String panel, void Function(bool Function()) ask})? _waiting;
  bool _layer = false;
  bool _panel = false;
  Timer? _deadline;
  Timer? _still;

  /// Goes up to call off a question already on its way.
  int _turn = 0;

  /// Call [ask] once [panel] of [plugin] has been drawn again. It gets a
  /// test of whether the answer is still wanted.
  void wait(
    String plugin,
    String panel,
    void Function(bool Function() wanted) ask,
  ) {
    cancel();
    _waiting = (plugin: plugin, panel: panel, ask: ask);
    _deadline = Timer(_longest, _end);
  }

  void layerWritten(String plugin) {
    if (_waiting?.plugin != plugin) return;
    _layer = true;
    _settle();
  }

  void panelChanged(String plugin, String panel) {
    if (_waiting?.plugin != plugin || _waiting?.panel != panel) return;
    _panel = true;
    _settle();
  }

  void cancel() {
    _turn++;
    _waiting = null;
    _layer = _panel = false;
    _deadline?.cancel();
    _still?.cancel();
  }

  void _settle() {
    if (!_layer || !_panel) return;
    _still?.cancel();
    _still = Timer(_held, _end);
  }

  /// Quiet, or out of time: ask if both came, else give up.
  void _end() {
    final waiting = _waiting;
    final drawn = _layer && _panel;
    cancel();
    if (waiting == null || !drawn) return;
    final turn = _turn;
    waiting.ask(() => turn == _turn);
  }
}

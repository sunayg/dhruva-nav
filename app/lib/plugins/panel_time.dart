// SPDX-License-Identifier: GPL-3.0-or-later

/// A tap that picks a row of a panel also asks when the boat is at that
/// place, once the plugin has drawn the picked row: its layer has been
/// written and its panel has changed. The panel said nothing of the place
/// before the pick, so the first answer is the new route's.
library;

import 'dart:async';

/// The longest wait for an answer.
const _longest = Duration(seconds: 3);

/// Asks for the time, while [wanted]; true if there was an answer.
typedef AskTime = Future<bool> Function(bool Function() wanted);

/// One wait at a time. Whatever the person does next calls it off.
class PanelTime {
  ({String plugin, String panel, AskTime ask})? _waiting;
  bool _layer = false;
  bool _panel = false;
  bool _asking = false;

  /// Something was drawn while a question was out.
  bool _again = false;
  Timer? _deadline;

  /// Goes up to call off a question already on its way.
  int _turn = 0;

  /// Call [ask] once [panel] of [plugin] has been drawn again, and at each
  /// redraw after it until it is answered.
  void wait(String plugin, String panel, AskTime ask) {
    cancel();
    _waiting = (plugin: plugin, panel: panel, ask: ask);
    _deadline = Timer(_longest, cancel);
  }

  void layerWritten(String plugin) {
    if (_waiting?.plugin != plugin) return;
    _layer = true;
    retry();
  }

  void panelChanged(String plugin, String panel) {
    if (_waiting?.plugin != plugin || _waiting?.panel != panel) return;
    _panel = true;
    retry();
  }

  /// Ask now, if both have been drawn; after the question that is out.
  void retry() {
    if (!_layer || !_panel) return;
    if (_asking) {
      _again = true;
    } else {
      unawaited(_ask());
    }
  }

  void cancel() {
    _turn++;
    _waiting = null;
    _layer = _panel = _asking = _again = false;
    _deadline?.cancel();
  }

  Future<void> _ask() async {
    final turn = _turn;
    _asking = true;
    final answered = await _waiting!.ask(() => turn == _turn);
    // Called off, or another wait, meanwhile.
    if (turn != _turn) return;
    _asking = false;
    if (answered) return cancel();
    if (_again) {
      _again = false;
      retry();
    }
  }
}

// SPDX-License-Identifier: GPL-3.0-or-later

/// The `fit` hint: when a panel's figures (`look` = `big` or `board`) come
/// with a layer to fit and a new node id, that layer is brought into view,
/// once.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';

import '../engine/engine_api.dart';

/// The engine holds a layer's second write of a second back this long.
const _held = Duration(milliseconds: 1100);

/// The longest wait for the layer to be drawn.
const _longest = Duration(seconds: 3);

/// The panel has settled when its size is the same for this many frames
/// after the one it was first seen in.
const _still = 2;

/// Then the fit runs anyway: a panel that keeps changing must not hold it.
const _mostFrames = 30;

({String node, String layer})? _fitOf(UiNodeDto n) {
  if (n.kind == UiKindDto.rows &&
      n.hints.any(
        (h) => h.name == 'look' && (h.value == 'big' || h.value == 'board'),
      )) {
    for (final h in n.hints) {
      if (h.name == 'fit') return (node: n.id, layer: h.value);
    }
  }
  for (final c in n.children) {
    if (_fitOf(c) case final found?) return found;
  }
  return null;
}

typedef _Key = (String, String);

/// Watches the open panel's tree and its layers, and says when to fit.
/// Anything the person does to the chart or the panel calls it off.
class PanelFit {
  PanelFit({required this.bounds, required this.panelSize, required this.fit});

  final BoundsDto? Function(String plugin, String layer) bounds;
  final void Function(String plugin, String panel, BoundsDto box) fit;

  /// The panel's size as last reported.
  final Object? Function() panelSize;

  /// The last answers seen in each panel: going back to one is no news.
  final _seen = <_Key, List<String>>{};
  static const _mostSeen = 16;

  /// Layers written since the last press, and those written so lately that
  /// a write may still be held back.
  final _written = <_Key>{};
  final _lately = <_Key, Timer>{};

  /// The chart was moved by hand since the last press.
  bool _moved = false;

  ({_Key panel, _Key layer})? _waiting;
  Timer? _deadline;

  /// Goes up to call off a fit already on its way.
  int _turn = 0;

  void pressed() {
    _moved = false;
    _written.clear();
    cancel();
  }

  void handMoved() {
    _moved = true;
    cancel();
  }

  void cancel() {
    _turn++;
    _waiting = null;
    _deadline?.cancel();
  }

  void dispose() {
    cancel();
    for (final t in _lately.values) {
      t.cancel();
    }
  }

  /// The panel shows [tree]. [may]: it is over a chart that may be moved.
  void see(String plugin, String panel, UiNodeDto tree, {required bool may}) {
    final found = _fitOf(tree);
    if (found == null) return;
    final seen = _seen.putIfAbsent((plugin, panel), () => []);
    if (seen.contains(found.node)) return;
    seen.add(found.node);
    if (seen.length > _mostSeen) seen.removeAt(0);
    cancel();
    if (!may || _moved) return;
    final layer = (plugin, found.layer);
    _waiting = (panel: (plugin, panel), layer: layer);
    // The layer may follow the tree: until then its box is the old one.
    if (_written.contains(layer) && !_lately.containsKey(layer)) {
      if (_go()) return;
    }
    _deadline = Timer(_longest, _go);
  }

  void layerWritten(String plugin, String layer) {
    final key = (plugin, layer);
    _written.add(key);
    _lately[key]?.cancel();
    _lately[key] = Timer(_held, () {
      _lately.remove(key);
      if (_waiting?.layer == key) _go();
    });
    // The write the answer was waiting for.
    if (_waiting?.layer == key) _go();
  }

  /// Fits the box waited for, if the layer has one.
  bool _go() {
    final w = _waiting;
    if (w == null) return false;
    final box = bounds(w.layer.$1, w.layer.$2);
    if (box == null) return false;
    cancel();
    // The answer changes the panel's height, which is reported frames later.
    _onceSettled(() => fit(w.panel.$1, w.panel.$2, box));
    return true;
  }

  /// Runs [then] once the panel's size stops changing, unless called off.
  void _onceSettled(VoidCallback then) {
    final turn = _turn;
    final frames = WidgetsBinding.instance;
    var last = panelSize();
    var still = 0;
    var count = 0;
    void look(Duration _) {
      if (turn != _turn) return;
      final now = panelSize();
      still = now == last ? still + 1 : 0;
      last = now;
      // The first frame may end before the new content is measured.
      if ((still >= _still && count >= _still) || count >= _mostFrames) {
        then();
        return;
      }
      count++;
      frames.addPostFrameCallback(look);
      frames.scheduleFrame();
    }

    frames.addPostFrameCallback(look);
    frames.scheduleFrame();
  }
}

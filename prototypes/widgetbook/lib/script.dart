// SPDX-License-Identifier: GPL-3.0-or-later

/// Plays a timed sequence of events over a running app: engine events from
/// the fake engine, and real taps on the app's own buttons (sent as pointer
/// events, so they go through the same gesture code as a finger).
library;

import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:material_ui/material_ui.dart';

import 'look.dart';

class ScriptStep {
  const ScriptStep(this.at, this.label, this.run);

  /// When, from Play.
  final Duration at;

  /// What the caption says while this step is the latest one.
  final String label;
  final FutureOr<void> Function(ScriptDriver d) run;
}

/// What a step can do to the app.
class ScriptDriver {
  ScriptDriver(this._root);
  final GlobalKey _root;
  int _pointer = 9000;

  Element? find(Key key) {
    Element? hit;
    void visit(Element e) {
      if (hit != null) return;
      if (e.widget.key == key) {
        hit = e;
        return;
      }
      e.visitChildElements(visit);
    }

    _root.currentContext?.visitChildElements(visit);
    return hit;
  }

  /// The first element whose widget is a [T] (for a context under the
  /// app's Navigator).
  Element? findType<T extends Widget>() {
    Element? hit;
    void visit(Element e) {
      if (hit != null) return;
      if (e.widget is T) {
        hit = e;
        return;
      }
      e.visitChildElements(visit);
    }

    _root.currentContext?.visitChildElements(visit);
    return hit;
  }

  /// The first element whose widget passes [test].
  Element? findWhere(bool Function(Widget w) test) {
    Element? hit;
    void visit(Element e) {
      if (hit != null) return;
      if (test(e.widget)) {
        hit = e;
        return;
      }
      e.visitChildElements(visit);
    }

    _root.currentContext?.visitChildElements(visit);
    return hit;
  }

  /// A tap on the first text that reads [label] (a button's, say).
  /// Scrolled into view first, as a person would scroll to it.
  Future<bool> pressText(String label) async {
    bool isIt(Widget w) => w is Text && w.data == label;
    final e = findWhere(isIt);
    if (e == null) return false;
    await Scrollable.ensureVisible(
      e,
      alignment: 0.5,
      duration: const Duration(milliseconds: 300),
    );
    await Future<void>.delayed(const Duration(milliseconds: 400));
    return _pressAt(_centreOf(findWhere(isIt)));
  }

  Offset? _centre(Key key) => _centreOf(find(key));

  /// Scrolls [key] into view (a row low in a menu, say), then taps it.
  Future<bool> scrollAndPress(Key key) async {
    final e = find(key);
    if (e == null) return false;
    await Scrollable.ensureVisible(
      e,
      duration: const Duration(milliseconds: 300),
    );
    await Future<void>.delayed(const Duration(milliseconds: 400));
    return press(key);
  }

  Offset? _centreOf(Element? e) {
    final box = e?.renderObject;
    if (box is! RenderBox || !box.attached || !box.hasSize) return null;
    return box.localToGlobal(box.size.center(Offset.zero));
  }

  /// A finger down on [key] for [hold], then up. False if it is not shown.
  Future<bool> press(Key key, {Duration hold = Duration.zero}) =>
      _pressAt(_centre(key), hold: hold);

  Future<bool> _pressAt(Offset? at, {Duration hold = Duration.zero}) async {
    if (at == null) return false;
    final id = _pointer++;
    final binding = GestureBinding.instance;
    binding.handlePointerEvent(
      PointerDownEvent(
        pointer: id,
        position: at,
        kind: PointerDeviceKind.touch,
      ),
    );
    await Future<void>.delayed(
      hold == Duration.zero ? const Duration(milliseconds: 60) : hold,
    );
    binding.handlePointerEvent(
      PointerUpEvent(pointer: id, position: at, kind: PointerDeviceKind.touch),
    );
    return true;
  }
}

/// [child] (the app) with a thin bar above it: Play, Reset and a caption.
class ScriptStage extends StatefulWidget {
  const ScriptStage({
    super.key,
    required this.steps,
    required this.onReset,
    required this.child,
    this.autoplay = false,
  });

  final List<ScriptStep> steps;

  /// Make fresh fakes; the stage rebuilds [child] after it.
  final VoidCallback onReset;
  final Widget child;
  final bool autoplay;

  @override
  State<ScriptStage> createState() => _ScriptStageState();
}

class _ScriptStageState extends State<ScriptStage> {
  final _root = GlobalKey();
  late final _driver = ScriptDriver(_root);
  final _timers = <Timer>[];
  String _caption = 'Press Play, or use the app yourself.';
  int _done = 0;
  bool _playing = false;

  @override
  void initState() {
    super.initState();
    if (widget.autoplay) {
      WidgetsBinding.instance.addPostFrameCallback((_) => _play());
    }
  }

  void _cancel() {
    for (final t in _timers) {
      t.cancel();
    }
    _timers.clear();
  }

  void _play() {
    _cancel();
    setState(() {
      _playing = true;
      _done = 0;
      _caption = 'Playing…';
    });
    for (final (i, s) in widget.steps.indexed) {
      _timers.add(
        Timer(s.at, () async {
          if (!mounted) return;
          setState(() {
            _caption = s.label;
            _done = i + 1;
            if (_done == widget.steps.length) _playing = false;
          });
          await s.run(_driver);
        }),
      );
    }
  }

  void _reset() {
    _cancel();
    widget.onReset();
    setState(() {
      _playing = false;
      _done = 0;
      _caption = 'Press Play, or use the app yourself.';
    });
  }

  @override
  void dispose() {
    _cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final look = Look.of(context);
    final theme = look.theme;
    final scheme = theme.colorScheme;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Theme(
          data: theme,
          child: Material(
            color: scheme.surfaceContainerHighest,
            child: SafeArea(
              bottom: false,
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 4),
                child: Row(
                  children: [
                    IconButton(
                      tooltip: 'Play the sequence',
                      onPressed: _playing ? null : _play,
                      icon: const Icon(Icons.play_arrow),
                    ),
                    IconButton(
                      tooltip: 'Start again',
                      onPressed: _reset,
                      icon: const Icon(Icons.replay),
                    ),
                    Text(
                      '$_done/${widget.steps.length}',
                      style: theme.textTheme.labelMedium,
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        _caption,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: theme.textTheme.bodyMedium,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
        Expanded(
          child: MediaQuery.removePadding(
            context: context,
            removeTop: true,
            child: KeyedSubtree(key: _root, child: widget.child),
          ),
        ),
      ],
    );
  }
}

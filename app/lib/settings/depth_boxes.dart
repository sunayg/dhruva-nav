// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import 's52_settings_store.dart';
import 'settings_summary.dart';

/// Where − (below 0) or + (above 0) takes [depthM]: the next multiple of
/// 0.5 m below 10 m and of 1 m from 10 m, never under 0.
double _stepped(double depthM, int direction) {
  const slack = 1e-9;
  final up = direction > 0;
  final step = (up ? depthM < 10 - slack : depthM <= 10 + slack) ? 0.5 : 1.0;
  final next = up
      ? ((depthM / step + slack).floorToDouble() + 1) * step
      : ((depthM / step - slack).ceilToDouble() - 1) * step;
  return math.max(0.0, next);
}

/// A number with a dot or a comma; null for anything else (NaN and infinity
/// are not numbers here).
double? _number(String text) {
  final v = double.tryParse(text.trim().replaceAll(',', '.'));
  return v != null && v.isFinite ? v : null;
}

/// A box for one depth.
class _Box {
  final text = TextEditingController();
  final focus = FocusNode();

  /// The text put there for the depth in force: other text is typed and not
  /// yet saved.
  String shown = '';

  bool get typed => text.text != shown;

  void show(String value) => text.text = shown = value;

  void dispose() {
    text.dispose();
    focus.dispose();
  }
}

/// The three depths of vector charts, each with −, a box to type in and +.
///
/// A depth saves on its own: with − or +, or when its box is left. A depth
/// that can't be saved is never kept in the box: the box goes back to what
/// is in force and says why. Taking the boxes down then says "Not saved".
/// Keep them in a list that is not lazy: a box scrolled out of one would be
/// taken down.
class DepthBoxes extends StatefulWidget {
  const DepthBoxes({super.key, required this.store});

  final S52SettingsStore store;

  @override
  State<DepthBoxes> createState() => _DepthBoxesState();
}

class _DepthBoxesState extends State<DepthBoxes> {
  final _boxes = {for (final d in Depth.values) d: _Box()};

  /// The depth last refused, and why.
  (Depth, String)? _refused;

  /// Says "Not saved" after the boxes are gone.
  ScaffoldMessengerState? _messenger;

  @override
  void initState() {
    super.initState();
    widget.store.addListener(_follow);
    _boxes.forEach((which, box) {
      box.focus.addListener(() {
        // Leaving a box as it is confirms the defaults.
        if (!box.focus.hasFocus &&
            (box.typed || widget.store.restoreError != null)) {
          _commit(which);
        }
      });
    });
    _follow();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _messenger = ScaffoldMessenger.maybeOf(context);
  }

  /// Puts the depths in force into the boxes; typed ones are kept.
  void _follow() {
    final saved = widget.store.saved;
    if (saved != null) {
      _boxes.forEach((which, box) {
        if (!box.typed) box.show(depthText(saved.depthM(which)));
      });
    }
    if (mounted) setState(() {});
  }

  /// Saves what [which] shows, or one step from it.
  Future<void> _commit(Depth which, {int step = 0}) async {
    final box = _boxes[which]!;
    final typed = box.typed;
    final text = box.text.text;
    // Now, so that Enter and the focus loss that follows save once.
    box.shown = text;
    final reason = await widget.store.setDepth(which, (inForce) {
      final base = typed ? _number(text) : inForce;
      if (base == null || step == 0) return base;
      return _stepped(base, step);
    });
    final saved = widget.store.saved;
    if (!mounted) {
      if (reason != null) _sayNotSaved(which, reason);
      return;
    }
    // Back to what is in force, unless more was typed meanwhile.
    if (saved != null && box.text.text == text) {
      box.show(depthText(saved.depthM(which)));
    }
    setState(() {
      if (reason != null) {
        _refused = (which, reason);
      } else if (_refused?.$1 == which) {
        _refused = null;
      }
    });
  }

  void _step(Depth which, int direction) {
    // What is typed in another box goes first.
    _boxes.forEach((other, box) {
      if (other != which && box.typed) _commit(other);
    });
    _commit(which, step: direction);
  }

  String _why(Depth which, String reason) {
    final saved = widget.store.saved;
    if (saved == null) return reason;
    final dot = reason.endsWith('.') ? '' : '.';
    return '$reason$dot Still ${depthText(saved.depthM(which))} m.';
  }

  void _sayNotSaved(Depth which, String reason) {
    final messenger = _messenger;
    if (messenger == null) return;
    final words = 'Not saved: ${_why(which, reason)}';
    // This can run while the page is being taken down: show it once the
    // frame is done.
    WidgetsBinding.instance
      ..addPostFrameCallback((_) {
        if (!messenger.mounted) return;
        messenger.showSnackBar(SnackBar(content: Text(words)));
      })
      ..ensureVisualUpdate();
  }

  @override
  void dispose() {
    widget.store.removeListener(_follow);
    final refused = _refused;
    if (refused != null && !_boxes[refused.$1]!.typed) {
      _sayNotSaved(refused.$1, refused.$2);
    }
    for (final MapEntry(key: which, value: box) in _boxes.entries) {
      // _commit reads the box before it waits, and says so if it fails.
      if (box.typed) _commit(which);
      box.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final shore = Theme.of(context).extension<DhruvaColors>()!.shore;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _row(
          Depth.safety,
          'Safety',
          shore.mediumShallow,
          "Your draught plus a margin. The bold line sits at the chart's "
              'next deeper depth line.',
        ),
        _row(
          Depth.shallow,
          'Shallow',
          shore.veryShallow,
          'The water right by the shore.',
        ),
        _row(Depth.deep, 'Deep', shore.deep, 'Open water, from this depth on.'),
      ],
    );
  }

  /// A colour box and a name, then −, the value and +; [words] under them.
  Widget _row(Depth which, String title, Color colour, String words) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final box = _boxes[which]!;
    final refused = _refused;
    return Container(
      padding: EdgeInsets.symmetric(vertical: sizes.gap),
      decoration: BoxDecoration(
        border: Border(top: BorderSide(color: theme.dividerColor)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          // The buttons go under the name when large text leaves no room.
          Wrap(
            alignment: WrapAlignment.spaceBetween,
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: sizes.gapSmall,
            runSpacing: sizes.gapSmall,
            children: [
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Container(
                    width: sizes.icon,
                    height: sizes.icon,
                    decoration: BoxDecoration(
                      color: colour,
                      border: Border.all(
                        color: theme.extension<DhruvaColors>()!.shore.contour,
                      ),
                      borderRadius: BorderRadius.circular(sizes.noticeRadius),
                    ),
                  ),
                  SizedBox(width: sizes.gapSmall),
                  Flexible(
                    child: Text(title, style: sizes.rowTitle(theme.textTheme)),
                  ),
                ],
              ),
              // A tap on − or + is not a tap outside the box: the box must
              // not save and go back just before the step.
              TextFieldTapRegion(
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    _stepButton(which, title, -1),
                    SizedBox(width: sizes.shortGap),
                    _field(box, which, title),
                    // The unit stands clear of the box it belongs to.
                    SizedBox(width: sizes.gapSmall),
                    Text('m', style: sizes.rowTitle(theme.textTheme)),
                    SizedBox(width: sizes.gapSmall),
                    _stepButton(which, title, 1),
                  ],
                ),
              ),
            ],
          ),
          SizedBox(height: sizes.gapSmall),
          Text(words, style: sizes.rowDetail(theme.textTheme)),
          if (refused != null && refused.$1 == which)
            Padding(
              padding: EdgeInsets.only(top: sizes.gapSmall),
              child: Semantics(
                liveRegion: true,
                child: Text(
                  _why(which, refused.$2),
                  key: const Key('depthError'),
                  style: sizes
                      .rowDetail(theme.textTheme)
                      ?.copyWith(
                        color: theme.extension<DhruvaColors>()!.warning,
                        fontWeight: FontWeight.w800,
                      ),
                ),
              ),
            ),
        ],
      ),
    );
  }

  String _keyName(Depth which) => switch (which) {
    Depth.shallow => 'depthShallow',
    Depth.safety => 'depthSafety',
    Depth.deep => 'depthDeep',
  };

  Widget _stepButton(Depth which, String title, int direction) {
    final sizes = DhruvaSizes.of(context);
    final less = direction < 0;
    return IconButton.outlined(
      key: Key('${_keyName(which)}${less ? 'Minus' : 'Plus'}'),
      tooltip: '$title ${less ? 'less' : 'more'}',
      constraints: BoxConstraints.tightFor(
        width: sizes.button,
        height: sizes.button,
      ),
      onPressed: () => _step(which, direction),
      icon: Icon(less ? Icons.remove : Icons.add),
    );
  }

  Widget _field(_Box box, Depth which, String title) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return SizedBox(
      width: math.min(
        MediaQuery.textScalerOf(context).scale(sizes.depthFieldWidth),
        sizes.depthFieldWidth * 1.8,
      ),
      child: Semantics(
        label: '$title depth in metres',
        child: TextField(
          key: Key('${_keyName(which)}Field'),
          controller: box.text,
          focusNode: box.focus,
          keyboardType: const TextInputType.numberWithOptions(decimal: true),
          textInputAction: TextInputAction.done,
          textAlign: TextAlign.center,
          style: sizes.rowTitle(theme.textTheme),
          onChanged: (_) {
            if (_refused?.$1 == which) setState(() => _refused = null);
          },
          onSubmitted: (_) {
            if (box.typed || widget.store.restoreError != null) _commit(which);
          },
          decoration: InputDecoration(
            isDense: true,
            constraints: BoxConstraints(minHeight: sizes.button),
            contentPadding: EdgeInsets.symmetric(
              horizontal: sizes.gapSmall,
              vertical: sizes.gap,
            ),
            border: const OutlineInputBorder(),
          ),
        ),
      ),
    );
  }
}

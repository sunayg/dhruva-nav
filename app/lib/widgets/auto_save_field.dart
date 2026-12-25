// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import 'dhruva_page.dart' show errorText;

/// A text box that saves by itself.
///
/// It saves when the box loses focus or on Enter, and only when the text
/// changed and [validate] returns null. A saved value shows a "Saved" tick
/// for 2 s. A message from [validate] (or from a refused [save]) shows in
/// red under the box, nothing is saved, and the old value stays in force.
/// Leaving the screen with a bad value calls [onLeftInvalid] with the
/// message so the caller can say the value was not saved.
class AutoSaveField extends StatefulWidget {
  const AutoSaveField({
    required Key key,
    required this.label,
    this.unit,
    required this.initial,
    required this.validate,
    required this.save,
    this.onLeftInvalid,
    this.accent = false,
    this.saveUnchanged = false,
    this.controller,
    this.clearErrorsToken = 0,
    this.keyboardType = const TextInputType.numberWithOptions(decimal: true),
  }) : super(key: key);

  final String label;

  /// Shown inside the box, after the text (like "m").
  final String? unit;

  /// The value now saved. A new [initial] replaces the text unless the box
  /// has focus.
  final String initial;

  /// A message for a bad [text], or null when it is fine.
  final String? Function(String text) validate;
  final Future<void> Function(String text) save;
  final ValueChanged<String>? onLeftInvalid;

  /// Draw the box in the accent colour.
  final bool accent;

  /// Leaving the box saves even when the text did not change (to confirm a
  /// value the app only assumed, like a default).
  final bool saveUnchanged;

  /// The caller's own controller, to read what is typed (the caller
  /// disposes it). Its text starts as [initial].
  final TextEditingController? controller;

  /// When this changes, a message shown under the box is checked again and
  /// cleared if the text is now fine (a set of boxes that became valid
  /// together).
  final int clearErrorsToken;
  final TextInputType keyboardType;

  @override
  State<AutoSaveField> createState() => _AutoSaveFieldState();
}

class _AutoSaveFieldState extends State<AutoSaveField> {
  late final TextEditingController _controller;
  late final bool _ownsController;
  final _focus = FocusNode();

  /// The text last saved (or the starting text).
  late String _committed;
  String? _error;
  bool _saved = false;
  Timer? _tick;

  @override
  void initState() {
    super.initState();
    _committed = widget.initial;
    _ownsController = widget.controller == null;
    _controller =
        widget.controller ?? TextEditingController(text: widget.initial);
    _focus.addListener(() {
      if (!_focus.hasFocus) _commit();
    });
  }

  @override
  void didUpdateWidget(AutoSaveField old) {
    super.didUpdateWidget(old);
    if (widget.initial != old.initial && !_focus.hasFocus) {
      _controller.text = widget.initial;
      _committed = widget.initial;
      _error = null;
    }
    if (widget.clearErrorsToken != old.clearErrorsToken) {
      // The set became valid, but a box still showing bad text keeps its
      // message.
      _error = _controller.text == _committed
          ? null
          : widget.validate(_controller.text);
    }
  }

  @override
  void dispose() {
    _tick?.cancel();
    final text = _controller.text;
    if (text != _committed) {
      // Leaving with an unsaved value: save it if it is good, otherwise
      // say so.
      final bad = widget.validate(text);
      if (bad != null) {
        widget.onLeftInvalid?.call(bad);
      } else {
        widget.save(text).catchError((Object e) {
          widget.onLeftInvalid?.call(errorText(e));
        });
      }
    }
    _focus.dispose();
    if (_ownsController) _controller.dispose();
    super.dispose();
  }

  Future<void> _commit() async {
    final text = _controller.text;
    if (text == _committed && !widget.saveUnchanged) return;
    final bad = widget.validate(text);
    if (bad != null) {
      setState(() {
        _error = bad;
        _saved = false;
      });
      return;
    }
    final before = _committed;
    // Set first: Enter and the focus loss that follows must save once.
    _committed = text;
    try {
      await widget.save(text);
    } catch (e) {
      _committed = before;
      if (!mounted) {
        widget.onLeftInvalid?.call(errorText(e));
        return;
      }
      setState(() {
        _error = errorText(e);
        _saved = false;
      });
      return;
    }
    if (!mounted) return;
    _tick?.cancel();
    _tick = Timer(const Duration(seconds: 2), () {
      if (mounted) setState(() => _saved = false);
    });
    setState(() {
      _error = null;
      _saved = true;
    });
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final scheme = theme.colorScheme;
    final colour = widget.accent ? scheme.primary : null;
    final style = theme.textTheme.titleLarge?.copyWith(color: colour);
    return TextField(
      controller: _controller,
      focusNode: _focus,
      keyboardType: widget.keyboardType,
      style: style,
      textInputAction: TextInputAction.done,
      onChanged: (_) {
        if (_error != null || _saved) {
          setState(() {
            _error = null;
            _saved = false;
          });
        }
      },
      onSubmitted: (_) => _commit(),
      decoration: InputDecoration(
        labelText: widget.label,
        labelStyle: colour == null ? null : TextStyle(color: colour),
        suffixText: widget.unit,
        suffixIcon: _saved ? Icon(Icons.check, color: scheme.primary) : null,
        helperText: _saved ? 'Saved' : null,
        helperStyle: TextStyle(color: scheme.primary),
        errorText: _error,
        errorMaxLines: 4,
        constraints: BoxConstraints(minHeight: sizes.tapFloor),
        enabledBorder: colour == null
            ? null
            : OutlineInputBorder(borderSide: BorderSide(color: colour)),
        border: const OutlineInputBorder(),
      ),
    );
  }
}

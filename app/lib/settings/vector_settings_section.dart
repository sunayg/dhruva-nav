// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/auto_save_field.dart';
import '../widgets/dhruva_page.dart'
    show actionErrorText, errorText, isDataFileError, notAvailable;
import '../widgets/segments.dart';

const shallowOrderError = "Shallow can't be deeper than safety";
const safetyOrderError = 'Safety must be between shallow and deep';
const deepOrderError = "Deep can't be shallower than safety";
const depthNumberError = 'Depths must be numbers, in metres, like 2.5.';

/// On this page while the saved S-52 settings are lost or unreadable (the
/// chart's strip has said so): the boxes below hold the defaults.
const s52RestoreNotice =
    'Check Shallow, Safety and Deep. They are back to the defaults.';

/// The same when the engine could not be asked: claims nothing about them.
const s52UnknownNotice = 'Check Shallow, Safety and Deep.';

/// The chart's strip for the same. [safetyM] is the safety depth in use,
/// null when not known.
String s52StripText(double? safetyM) => safetyM == null
    ? 'Check your safety depth.'
    // The number and its unit never break apart.
    : 'Check your safety depth. It is back to ${depthText(safetyM)}\u00a0m.';

/// A depth in metres as typed: no needless decimals.
String depthText(double v) {
  var t = v.toStringAsFixed(2);
  if (t.contains('.')) {
    t = t.replaceFirst(RegExp(r'0+$'), '').replaceFirst(RegExp(r'\.$'), '');
  }
  return t;
}

/// The S-52 settings of vector charts: three depths (metres), the display
/// category, text on or off, and buoy and beacon names and light
/// descriptions on or off.
///
/// The engine holds the settings and checks them; this only pre-checks the
/// order, so the user need not wait for a round trip.
///
/// Saving: the three depths are checked and saved as a set. Leaving a box
/// (or Enter) saves all three at once when what is typed is in order; each
/// box is checked against the other two as typed. A set that breaks the
/// order is not saved: the box shows why and the old values stay in force. The
/// category and the three text switches save at once. While the restore
/// notice shows, the category and switches apply but the engine does not
/// store them (it keeps the unreadable value until a depth is saved).
class VectorSettingsSection extends StatefulWidget {
  const VectorSettingsSection({super.key, required this.api});

  final EngineApi api;

  @override
  State<VectorSettingsSection> createState() => _VectorSettingsSectionState();
}

class _VectorSettingsSectionState extends State<VectorSettingsSection> {
  /// What the engine has now.
  S52SettingsDto? _saved;

  /// The engine could not read the saved settings on start (it uses the
  /// defaults until a save).
  String? _restoreError;

  final _shallow = TextEditingController();
  final _safety = TextEditingController();
  final _deep = TextEditingController();

  /// Bumped when a set saved: boxes drop their messages.
  int _clearErrors = 0;

  /// An error of the category or a switch (depth boxes show their own).
  String? _error;

  /// Depth saves go one after the other, each with the depths the
  /// previous one left.
  Future<void> _queue = Future.value();

  /// Shows "Not saved: …" after the page is gone.
  ScaffoldMessengerState? _messenger;

  @override
  void initState() {
    super.initState();
    // Subscribe first, then read (as the Settings screen does): another
    // device may change the settings while this is open.
    _sub = widget.api.events().listen((e) {
      if (e.kind != EngineEventKind.chartsChanged || !mounted) return;
      _refresh();
    });
    try {
      final s = widget.api.s52Settings();
      _saved = s;
      _shallow.text = depthText(s.shallowM);
      _safety.text = depthText(s.safetyM);
      _deep.text = depthText(s.deepM);
    } catch (e) {
      _error = 'Could not read the settings: ${errorText(e)}';
    }
    _restoreError = _readRestoreError();
  }

  /// The read of the restore error itself failed.
  bool _restoreUnknown = false;

  String? _readRestoreError() {
    try {
      final why = widget.api.s52RestoreError();
      _restoreUnknown = false;
      return why;
    } catch (e) {
      _restoreUnknown = true;
      return errorText(e);
    }
  }

  StreamSubscription<EngineEventDto>? _sub;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _messenger = ScaffoldMessenger.maybeOf(context);
  }

  /// Follows the engine. Typed, unsaved depths are kept.
  void _refresh() {
    final S52SettingsDto s;
    try {
      s = widget.api.s52Settings();
    } catch (_) {
      return;
    }
    setState(() {
      _saved = s;
      _restoreError = _readRestoreError();
    });
  }

  @override
  void dispose() {
    _sub?.cancel();
    _shallow.dispose();
    _safety.dispose();
    _deep.dispose();
    super.dispose();
  }

  /// A number with a dot or a comma; null for anything else (NaN and
  /// infinity are not numbers here).
  double? _number(String text) {
    final v = double.tryParse(text.trim().replaceAll(',', '.'));
    return v != null && v.isFinite ? v : null;
  }

  /// The depths as typed: a box that does not parse keeps the engine's
  /// value. Null when the settings could not be read.
  (double, double, double)? _typed(_Depth which, String text) {
    final saved = _saved;
    if (saved == null) return null;
    double pick(_Depth d, TextEditingController c, double fallback) =>
        _number(d == which ? text : c.text) ?? fallback;
    return (
      pick(_Depth.shallow, _shallow, saved.shallowM),
      pick(_Depth.safety, _safety, saved.safetyM),
      pick(_Depth.deep, _deep, saved.deepM),
    );
  }

  /// Why [text] (in box [which]) is not good, with the other two boxes as
  /// typed; null when the whole set is in order.
  String? _checkDepth(_Depth which, String text) {
    if (_saved == null) return 'Could not read the settings';
    if (_number(text) == null) return depthNumberError;
    final (shallow, safety, deep) = _typed(which, text)!;
    if (shallow > safety) {
      return which == _Depth.shallow ? shallowOrderError : safetyOrderError;
    }
    if (safety > deep) {
      return which == _Depth.deep ? deepOrderError : safetyOrderError;
    }
    return null;
  }

  /// Saves the three typed depths in one engine call. Throws (the box shows
  /// the message) when the order is wrong or the engine refuses; nothing
  /// changes then.
  Future<void> _saveDepth(_Depth which, String text) {
    final run = _queue.then((_) async {
      final bad = _checkDepth(which, text);
      if (bad != null) throw bad;
      final saved = _saved!;
      final (shallow, safety, deep) = _typed(which, text)!;
      final next = _with(
        saved,
        shallowM: shallow,
        safetyM: safety,
        deepM: deep,
      );
      // Another box's save may have saved this set already.
      if (next != saved || _restoreError != null) {
        try {
          await widget.api.saveS52Depths(next);
        } on BridgeError catch (e) {
          if (!isDataFileError(widget.api, e)) rethrow;
          throw notAvailable;
        }
        _saved = next;
      }
      if (!mounted) return;
      setState(() {
        _error = null;
        _clearErrors++;
        _restoreError = _readRestoreError();
      });
    });
    // The next save runs even when this one failed.
    _queue = run.catchError((_) {});
    return run;
  }

  void _leftInvalid(String message) {
    final messenger = _messenger;
    if (messenger == null) return;
    // This runs while the page is being taken down: show it once the frame
    // is done.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!messenger.mounted) return;
      messenger.showSnackBar(SnackBar(content: Text('Not saved: $message')));
    });
  }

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
  }) => S52SettingsDto(
    shallowM: shallowM ?? s.shallowM,
    safetyM: safetyM ?? s.safetyM,
    deepM: deepM ?? s.deepM,
    category: category ?? s.category,
    text: text ?? s.text,
    showNames: showNames ?? s.showNames,
    showLightDescriptions: showLightDescriptions ?? s.showLightDescriptions,
  );

  /// Changes the category or a switch: the change goes on top of the
  /// depths the engine has when its turn comes, after any depth save.
  Future<void> _change(S52SettingsDto Function(S52SettingsDto) change) {
    final run = _queue.then((_) async {
      final current = _saved;
      if (current == null) return;
      final next = change(current);
      try {
        await widget.api.setS52Settings(next);
      } catch (e) {
        if (!mounted) return;
        // Nothing was saved.
        setState(() => _error = actionErrorText(widget.api, e));
        return;
      }
      _saved = next;
      if (!mounted) return;
      setState(() {
        _error = null;
        _restoreError = _readRestoreError();
      });
    });
    _queue = run.catchError((_) {});
    return run;
  }

  void _setCategory(DisplayCategoryDto c) =>
      _change((s) => _with(s, category: c));

  void _setText(bool on) => _change((s) => _with(s, text: on));

  void _setNames(bool on) => _change((s) => _with(s, showNames: on));

  void _setLights(bool on) =>
      _change((s) => _with(s, showLightDescriptions: on));

  /// A labelled switch row; the whole row toggles it.
  Widget _switchRow(
    ThemeData theme,
    DhruvaSizes sizes, {
    required Key key,
    required String label,
    required bool? value,
    required bool fallback,
    required void Function(bool) onChanged,
  }) {
    final v = value;
    return InkWell(
      onTap: v == null ? null : () => onChanged(!v),
      child: ConstrainedBox(
        constraints: BoxConstraints(minHeight: sizes.tile),
        child: Row(
          children: [
            Expanded(child: Text(label, style: theme.textTheme.titleLarge)),
            const SizedBox(width: 16),
            // Linux's tighter visual density would leave the switch
            // under the floor.
            ConstrainedBox(
              constraints: BoxConstraints(
                minWidth: sizes.button,
                minHeight: sizes.button,
              ),
              child: Switch(
                key: key,
                value: v ?? fallback,
                onChanged: v == null ? null : onChanged,
              ),
            ),
          ],
        ),
      ),
    );
  }

  String _categoryName(DisplayCategoryDto c) => switch (c) {
    DisplayCategoryDto.base => 'Base',
    DisplayCategoryDto.standard => 'Standard',
    DisplayCategoryDto.other => 'All',
  };

  Widget _depthField(
    _Depth which,
    Key key,
    String label,
    double? value,
    TextEditingController controller,
  ) => Expanded(
    child: AutoSaveField(
      key: key,
      label: label,
      unit: 'm',
      accent: which == _Depth.safety,
      saveUnchanged: _restoreError != null,
      controller: controller,
      clearErrorsToken: _clearErrors,
      initial: value == null ? '' : depthText(value),
      validate: (t) => _checkDepth(which, t),
      save: (t) => _saveDepth(which, t),
      onLeftInvalid: _leftInvalid,
    ),
  );

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final saved = _saved;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_restoreError != null) ...[
          Container(
            key: const Key('s52RestoreNotice'),
            padding: const EdgeInsets.all(16),
            decoration: BoxDecoration(
              border: Border.all(color: theme.colorScheme.primary, width: 3),
              borderRadius: BorderRadius.circular(8),
            ),
            child: Text(
              _restoreUnknown ? s52UnknownNotice : s52RestoreNotice,
              style: theme.textTheme.titleMedium?.copyWith(
                fontWeight: FontWeight.w800,
              ),
            ),
          ),
          const SizedBox(height: 12),
        ],
        Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            _depthField(
              _Depth.shallow,
              const Key('vectorShallowField'),
              'Shallow',
              saved?.shallowM,
              _shallow,
            ),
            SizedBox(width: sizes.gapSmall),
            _depthField(
              _Depth.safety,
              const Key('vectorSafetyField'),
              'Safety',
              saved?.safetyM,
              _safety,
            ),
            SizedBox(width: sizes.gapSmall),
            _depthField(
              _Depth.deep,
              const Key('vectorDeepField'),
              'Deep',
              saved?.deepM,
              _deep,
            ),
          ],
        ),
        if (_error != null)
          Container(
            key: const Key('vectorError'),
            margin: const EdgeInsets.symmetric(vertical: 8),
            padding: const EdgeInsets.all(16),
            decoration: BoxDecoration(
              border: Border.all(color: theme.colorScheme.primary, width: 3),
              borderRadius: BorderRadius.circular(8),
            ),
            child: Text(_error!, style: theme.textTheme.titleMedium),
          ),
        SizedBox(height: sizes.gapSmall * 2),
        Segments<DisplayCategoryDto>(
          value: saved?.category ?? DisplayCategoryDto.standard,
          choices: [
            for (final c in DisplayCategoryDto.values)
              (c, 'vectorCategory_${c.name}', _categoryName(c)),
          ],
          onChanged: _setCategory,
        ),
        SizedBox(height: sizes.gapSmall),
        _switchRow(
          theme,
          sizes,
          key: const Key('vectorTextSwitch'),
          label: 'Text on charts',
          value: saved?.text,
          fallback: true,
          onChanged: _setText,
        ),
        _switchRow(
          theme,
          sizes,
          key: const Key('vectorNamesSwitch'),
          label: 'Buoy and beacon names',
          value: saved?.showNames,
          fallback: false,
          onChanged: _setNames,
        ),
        _switchRow(
          theme,
          sizes,
          key: const Key('vectorLightsSwitch'),
          label: 'Light descriptions',
          value: saved?.showLightDescriptions,
          fallback: false,
          onChanged: _setLights,
        ),
      ],
    );
  }
}

enum _Depth { shallow, safety, deep }

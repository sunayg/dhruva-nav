// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart' show errorText;

const depthOrderError = 'Shallow ≤ safety ≤ deep';
const depthNumberError = 'Depths must be numbers, in metres, like 2.5.';

/// Shown when the saved S-52 settings could not be read on start.
const s52RestoreNotice =
    'Saved depth settings could not be read. Using defaults: check '
    'Shallow, Safety and Deep.';

/// The S-52 settings of vector charts: three depths (metres), the display
/// category, text on or off, and buoy and beacon names and light
/// descriptions on or off.
///
/// The engine holds the settings and checks them; this only pre-checks the
/// order, so the user need not wait for a round trip.
///
/// Saving: the three depths go together with the Save button (a half-typed
/// depth must never reach the engine, and the engine needs all three to
/// check the order). The category and the three text switches save at once,
/// with the depths the engine already has, not the ones still being typed.
/// While the restore notice shows, those changes apply but the engine does
/// not store them (it keeps the unreadable value until depths are saved).
class VectorSettingsSection extends StatefulWidget {
  const VectorSettingsSection({super.key, required this.api});

  final EngineApi api;

  @override
  State<VectorSettingsSection> createState() => _VectorSettingsSectionState();
}

class _VectorSettingsSectionState extends State<VectorSettingsSection> {
  final _shallow = TextEditingController();
  final _safety = TextEditingController();
  final _deep = TextEditingController();

  /// What the engine has now.
  S52SettingsDto? _saved;

  /// The engine could not read the saved settings on start (it uses the
  /// defaults until a save).
  String? _restoreError;
  String? _error;
  bool _justSaved = false;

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
      _fill(s);
    } catch (e) {
      _error = 'Could not read the settings: ${errorText(e)}';
    }
    _restoreError = _readRestoreError();
  }

  String? _readRestoreError() {
    try {
      return widget.api.s52RestoreError();
    } catch (e) {
      return errorText(e);
    }
  }

  StreamSubscription<EngineEventDto>? _sub;

  /// Follows the engine. Typed, unsaved depths are kept.
  void _refresh() {
    final S52SettingsDto s;
    try {
      s = widget.api.s52Settings();
    } catch (_) {
      return;
    }
    setState(() {
      final keep = _depthsEdited;
      _saved = s;
      _restoreError = _readRestoreError();
      if (!keep) _fill(s);
    });
  }

  bool get _depthsEdited {
    final s = _saved;
    return s != null &&
        (_number(_shallow.text) != s.shallowM ||
            _number(_safety.text) != s.safetyM ||
            _number(_deep.text) != s.deepM);
  }

  /// The engine's value, up to 2 decimals, trailing zeros trimmed.
  String _fmt(double v) {
    var t = v.toStringAsFixed(2);
    if (t.contains('.')) {
      t = t.replaceFirst(RegExp(r'0+$'), '').replaceFirst(RegExp(r'\.$'), '');
    }
    return t;
  }

  @override
  void dispose() {
    _sub?.cancel();
    _shallow.dispose();
    _safety.dispose();
    _deep.dispose();
    super.dispose();
  }

  void _fill(S52SettingsDto s) {
    _shallow.text = _fmt(s.shallowM);
    _safety.text = _fmt(s.safetyM);
    _deep.text = _fmt(s.deepM);
  }

  /// A number with a dot or a comma; null for anything else (NaN and
  /// infinity are not numbers here).
  double? _number(String text) {
    final v = double.tryParse(text.trim().replaceAll(',', '.'));
    return v != null && v.isFinite ? v : null;
  }

  void _saveDepths() {
    final saved = _saved;
    if (saved == null) return;
    final shallow = _number(_shallow.text);
    final safety = _number(_safety.text);
    final deep = _number(_deep.text);
    if (shallow == null || safety == null || deep == null) {
      setState(() {
        _error = depthNumberError;
        _justSaved = false;
      });
      return;
    }
    if (!(shallow <= safety && safety <= deep)) {
      setState(() {
        _error = depthOrderError;
        _justSaved = false;
      });
      return;
    }
    _save(
      _with(saved, shallowM: shallow, safetyM: safety, deepM: deep),
      depths: true,
    );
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

  Future<void> _save(S52SettingsDto s, {bool depths = false}) async {
    try {
      // "Save depths" confirms the depths even when unchanged; a category
      // or text change sends the engine's depths and does not.
      if (depths) {
        await widget.api.saveS52Depths(s);
      } else {
        await widget.api.setS52Settings(s);
      }
    } catch (e) {
      if (!mounted) return;
      // Nothing was saved; the typed values stay.
      setState(() {
        _error = errorText(e);
        _justSaved = false;
      });
      return;
    }
    if (!mounted) return;
    setState(() {
      _saved = s;
      _error = null;
      _restoreError = _readRestoreError();
      _justSaved = depths;
      if (depths) _fill(s);
    });
  }

  void _setCategory(DisplayCategoryDto c) {
    final saved = _saved;
    if (saved == null) return;
    _save(_with(saved, category: c));
  }

  void _setText(bool on) {
    final saved = _saved;
    if (saved == null) return;
    _save(_with(saved, text: on));
  }

  void _setNames(bool on) {
    final saved = _saved;
    if (saved == null) return;
    _save(_with(saved, showNames: on));
  }

  void _setLights(bool on) {
    final saved = _saved;
    if (saved == null) return;
    _save(_with(saved, showLightDescriptions: on));
  }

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
    ThemeData theme,
    Key key,
    TextEditingController controller,
    String label,
  ) => Expanded(
    child: TextField(
      key: key,
      controller: controller,
      keyboardType: const TextInputType.numberWithOptions(decimal: true),
      style: theme.textTheme.titleLarge,
      decoration: InputDecoration(
        labelText: label,
        border: const OutlineInputBorder(),
      ),
      onChanged: (_) {
        // Editing clears the old error and the "Saved" mark; the "Not
        // saved" hint follows the text.
        setState(() {
          _justSaved = false;
          _error = null;
        });
      },
      onSubmitted: (_) => _saveDepths(),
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
              s52RestoreNotice,
              style: theme.textTheme.titleMedium?.copyWith(
                fontWeight: FontWeight.w800,
              ),
            ),
          ),
          const SizedBox(height: 12),
        ],
        Text(
          'Depths in metres. Shallow ≤ safety ≤ deep.',
          style: theme.textTheme.bodyLarge,
        ),
        const SizedBox(height: 8),
        Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            _depthField(
              theme,
              const Key('vectorShallowField'),
              _shallow,
              'Shallow',
            ),
            const SizedBox(width: 12),
            _depthField(
              theme,
              const Key('vectorSafetyField'),
              _safety,
              'Safety',
            ),
            const SizedBox(width: 12),
            _depthField(theme, const Key('vectorDeepField'), _deep, 'Deep'),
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
        const SizedBox(height: 8),
        if (_depthsEdited)
          Padding(
            padding: const EdgeInsets.only(bottom: 8),
            child: Text(
              'Not saved',
              key: const Key('vectorUnsavedHint'),
              style: theme.textTheme.titleMedium?.copyWith(
                fontWeight: FontWeight.w800,
              ),
            ),
          ),
        SizedBox(
          height: sizes.button,
          child: FilledButton(
            key: const Key('vectorSaveButton'),
            onPressed: saved == null ? null : _saveDepths,
            child: Text(_justSaved ? 'Saved' : 'Save depths'),
          ),
        ),
        const SizedBox(height: 16),
        Text('Display category', style: theme.textTheme.titleLarge),
        const SizedBox(height: 8),
        Row(
          children: [
            for (final c in DisplayCategoryDto.values) ...[
              if (c != DisplayCategoryDto.values.first)
                const SizedBox(width: 12),
              Expanded(
                child: SizedBox(
                  height: sizes.button,
                  child: _categoryButton(c, saved?.category),
                ),
              ),
            ],
          ],
        ),
        const SizedBox(height: 8),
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

  Widget _categoryButton(DisplayCategoryDto c, DisplayCategoryDto? current) {
    final key = Key('vectorCategory_${c.name}');
    // Shrinks to fit a narrow phone, never wraps or clips.
    final label = FittedBox(
      fit: BoxFit.scaleDown,
      child: Text(_categoryName(c), maxLines: 1),
    );
    return Semantics(
      selected: c == current,
      inMutuallyExclusiveGroup: true,
      child: c == current
          ? FilledButton(
              key: key,
              onPressed: () => _setCategory(c),
              child: label,
            )
          : OutlinedButton(
              key: key,
              onPressed: () => _setCategory(c),
              child: label,
            ),
    );
  }
}

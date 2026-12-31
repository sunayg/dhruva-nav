// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/auto_save_field.dart';
import '../widgets/bearing_text.dart';
import '../widgets/dhruva_page.dart'
    show errorText, isDataFileError, notAvailable, notSavedText;
import '../widgets/segments.dart';
import 'settings_platform.dart';
import 'ui_prefs.dart';

/// A manual variation typed by the user: a number (east positive) with an
/// optional E or W after it ("3.5 W", "3.5W", "-3.5", "2 E"). W is
/// negative. Null if it cannot be read.
double? parseVariation(String text) {
  final m = RegExp(r'^([+-]?)\s*(\d+(?:[.,]\d+)?)\s*([EeWw]?)$')
      .firstMatch(text.trim());
  if (m == null) return null;
  final n = double.tryParse(m.group(2)!.replaceAll(',', '.'));
  if (n == null) return null;
  final west = m.group(3)!.toLowerCase() == 'w';
  final minus = m.group(1) == '-';
  // "-3.5 W" has two signs; that is an error, not a double negative.
  if (west && minus) return null;
  final v = west || minus ? -n : n;
  return v.abs() <= 180 ? v : null;
}

String _formatManual(double v) {
  final n = v.abs();
  final s = n == n.roundToDouble() ? n.toStringAsFixed(0) : '$n';
  return v < 0 ? '$s W' : '$s E';
}

/// The Bearings choice (True, Magnetic or Both), where the variation comes
/// from (the model or a typed value) and the magnetic model file.
///
/// The engine holds the variation source and the model; Bearings is only a
/// display choice, kept by the app.
class MagneticSection extends StatefulWidget {
  const MagneticSection({
    super.key,
    required this.api,
    required this.platform,
    required this.bearings,
    required this.onBearingsChanged,
  });

  final EngineApi api;
  final SettingsPlatform platform;
  final ValueListenable<BearingMode> bearings;
  final ValueChanged<BearingMode> onBearingsChanged;

  @override
  State<MagneticSection> createState() => _MagneticSectionState();
}

class _MagneticSectionState extends State<MagneticSection> {
  late ModelInfoDto _model;
  double? _manualValue;
  bool _typing = false;
  String? _varError;
  String? _modelError;
  bool _busy = false;

  EngineApi get _api => widget.api;

  @override
  void initState() {
    super.initState();
    _model = _api.magneticModel();
    _manualValue = _api.manualVariation();
  }

  @override
  void dispose() {
    super.dispose();
  }

  bool get _isManual => _manualValue != null || _typing;

  Future<void> _useAutomatic() async {
    try {
      await _api.setManualVariation(null);
      if (!mounted) return;
      setState(() {
        _manualValue = null;
        _typing = false;
        _varError = null;
      });
    } catch (e) {
      if (mounted) setState(() => _varError = errorText(e));
    }
  }

  void _useManual() => setState(() => _typing = true);

  String? _checkManual(String text) => parseVariation(text) == null
      ? 'Type the variation in degrees, like 3.5 W or 2 E (0 to 180).'
      : null;

  /// Saves a typed variation. A refusal goes back to the box, which shows
  /// it and keeps the old value.
  Future<void> _setManual(String text) async {
    final v = parseVariation(text)!;
    try {
      await _api.setManualVariation(v);
    } on BridgeError catch (e) {
      if (!isDataFileError(_api, e)) rethrow;
      throw notAvailable;
    }
    if (!mounted) return;
    setState(() {
      _manualValue = v;
      _typing = false;
      _varError = null;
    });
  }

  /// Shows "Not saved: …" after the page is gone.
  ScaffoldMessengerState? _messenger;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _messenger = ScaffoldMessenger.maybeOf(context);
  }

  void _leftInvalid(String message) {
    final messenger = _messenger;
    if (messenger == null) return;
    // This runs while the page is being taken down: show it once the frame
    // is done.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!messenger.mounted) return;
      messenger.showSnackBar(SnackBar(content: Text(notSavedText(message))));
    });
  }

  Future<void> _loadFile() async {
    setState(() => _modelError = null);
    try {
      final path = await widget.platform.pickModelFile();
      if (path == null || !mounted) return;
      setState(() => _busy = true);
      final info = await _api.loadMagneticModel(path);
      if (!mounted) return;
      setState(() => _model = info);
    } on PickerUnavailable {
      if (!mounted) return;
      setState(() => _modelError = "The file picker isn't available here.");
    } catch (e) {
      if (!mounted) return;
      setState(() => _modelError = errorText(e));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _removeFile() async {
    setState(() {
      _modelError = null;
      _busy = true;
    });
    try {
      final info = await _api.removeMagneticModel();
      if (!mounted) return;
      setState(() => _model = info);
    } catch (e) {
      if (!mounted) return;
      setState(() => _modelError = errorText(e));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final warning =
        theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.primary;
    return Column(
      key: const Key('magneticSection'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text('Bearings', style: sizes.sectionTitle(theme.textTheme)),
        SizedBox(height: sizes.gapSmall),
        ValueListenableBuilder<BearingMode>(
          valueListenable: widget.bearings,
          builder: (context, current, _) => Segments<BearingMode>(
            value: current,
            choices: const [
              (BearingMode.trueOnly, 'bearings_trueOnly', 'True'),
              (BearingMode.magnetic, 'bearings_magnetic', 'Magnetic'),
              (BearingMode.both, 'bearings_both', 'Both'),
            ],
            onChanged: widget.onBearingsChanged,
          ),
        ),
        ValueListenableBuilder<BearingMode>(
          valueListenable: widget.bearings,
          builder: (context, current, _) => current == BearingMode.trueOnly
              ? const SizedBox.shrink()
              : Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    SizedBox(height: sizes.gapLarge),
                    Text(
                      'Variation',
                      style: sizes.sectionTitle(theme.textTheme),
                    ),
                    SizedBox(height: sizes.gapSmall),
                    Segments<bool>(
                      value: _isManual,
                      choices: const [
                        (false, 'variation_auto', 'Automatic'),
                        (true, 'variation_manual', 'Manual'),
                      ],
                      onChanged: (manual) =>
                          manual ? _useManual() : _useAutomatic(),
                    ),
                    if (_isManual) ...[
                      SizedBox(height: sizes.gapSmall),
                      AutoSaveField(
                        key: const Key('manualVarField'),
                        label: 'Variation (like 3.5 W or 2 E)',
                        initial: _manualValue == null
                            ? ''
                            : _formatManual(_manualValue!),
                        keyboardType: TextInputType.text,
                        validate: _checkManual,
                        save: _setManual,
                        onLeftInvalid: _leftInvalid,
                      ),
                    ],
                    if (_varError != null)
                      _note(
                        theme,
                        sizes,
                        _varError!,
                        key: const Key('manualVarError'),
                        color: warning,
                      ),
                    if (!_isManual) ...[
                      SizedBox(height: sizes.gapLarge),
                      // The button is beside the line where there is room,
                      // else just under it.
                      Wrap(
                        spacing: sizes.gap,
                        runSpacing: sizes.gapSmall,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        children: [
                          Text(
                            'Magnetic model, valid to '
                            '${validToText(_model.validToYear)}',
                            key: const Key('modelLine'),
                            style: sizes.rowTitle(theme.textTheme),
                          ),
                          _fileButton(
                            sizes,
                            const Key('loadModelFile'),
                            'Update',
                            _busy ? null : _loadFile,
                          ),
                        ],
                      ),
                      if (_model.fromFile)
                        Text(
                          'From your own file',
                          style: sizes.rowDetail(theme.textTheme),
                        ),
                      if (_model.fileError != null)
                        _note(
                          theme,
                          sizes,
                          _model.fileError!,
                          key: const Key('modelFileError'),
                          color: warning,
                        ),
                      if (_modelError != null)
                        _note(
                          theme,
                          sizes,
                          _modelError!,
                          key: const Key('modelError'),
                          color: warning,
                        ),
                      if (_model.fromFile) ...[
                        SizedBox(height: sizes.gapSmall),
                        Align(
                          alignment: AlignmentDirectional.centerStart,
                          child: _fileButton(
                            sizes,
                            const Key('removeModelFile'),
                            'Remove file',
                            _busy ? null : _removeFile,
                          ),
                        ),
                      ],
                    ],
                  ],
                ),
        ),
      ],
    );
  }

  Widget _fileButton(
    DhruvaSizes sizes,
    Key key,
    String label,
    VoidCallback? onPressed,
  ) => SizedBox(
    height: sizes.button,
    child: OutlinedButton(
      key: key,
      onPressed: onPressed,
      child: FittedBox(fit: BoxFit.scaleDown, child: Text(label, maxLines: 1)),
    ),
  );

  Widget _note(
    ThemeData theme,
    DhruvaSizes sizes,
    String text, {
    required Key key,
    required Color color,
  }) => Container(
    key: key,
    margin: EdgeInsets.symmetric(vertical: sizes.gapSmall),
    padding: EdgeInsets.all(sizes.gap),
    decoration: BoxDecoration(
      border: Border.all(color: color, width: sizes.noteBorder),
      borderRadius: BorderRadius.circular(sizes.noticeRadius),
    ),
    child: Text(text, style: sizes.rowDetail(theme.textTheme)),
  );
}

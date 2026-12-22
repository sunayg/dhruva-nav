// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../mob/mob_scope.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart' show errorText;

/// The most an area can be moved on one axis, in metres.
const cm93OffsetLimitM = 10000;

/// Opens the offset sheet for a CM93 area on the nearest [Scaffold]: a
/// bottom sheet that is not modal, so the chart stays pannable behind it.
/// [outline] follows the area's outline at the shown offset, and is null
/// again when the sheet closes, however it closes. Only a person does this:
/// nothing in the AI or MCP paths calls it.
Future<void> showCm93OffsetSheet(
  BuildContext context,
  EngineApi api,
  Cm93AreaDto area,
  ValueNotifier<List<LatLng>?> outline, {
  void Function(PersistentBottomSheetController)? onOpened,
}) {
  // Set false the moment the sheet closes: an outline answer that comes
  // later (the sheet is still leaving the screen) is dropped. A sheet that
  // another has replaced is not open either, even before it is closed.
  var open = true;
  final token = _current = Object();
  late final PersistentBottomSheetController controller;
  controller = Scaffold.of(context).showBottomSheet(
    enableDrag: false,
    (sheet) => Cm93OffsetSheet(
      api: api,
      area: area,
      outline: outline,
      isOpen: () => open && identical(_current, token),
      onClose: () => controller.close(),
    ),
  );
  onOpened?.call(controller);
  return controller.closed.then((_) {
    open = false;
    // A newer sheet has taken over the outline: leave it alone.
    if (identical(_current, token)) {
      _current = null;
      outline.value = null;
    }
  });
}

/// The latest sheet opened, so a sheet replaced by another does not clear
/// the newer one's outline.
Object? _current;

int _clamp(int v) => v.clamp(-cm93OffsetLimitM, cm93OffsetLimitM);

class Cm93OffsetSheet extends StatefulWidget {
  const Cm93OffsetSheet({
    super.key,
    required this.api,
    required this.area,
    required this.outline,
    required this.isOpen,
    required this.onClose,
  });

  final EngineApi api;
  final Cm93AreaDto area;
  final ValueNotifier<List<LatLng>?> outline;

  /// False once the sheet has been closed, even while it still animates out.
  final bool Function() isOpen;
  final VoidCallback onClose;

  @override
  State<Cm93OffsetSheet> createState() => _Cm93OffsetSheetState();
}

class _Cm93OffsetSheetState extends State<Cm93OffsetSheet> {
  late int _east = _clamp(widget.area.eastM.round());
  late int _north = _clamp(widget.area.northM.round());
  late final _eastText = TextEditingController(text: '$_east');
  late final _northText = TextEditingController(text: '$_north');
  final _eastFocus = FocusNode();
  final _northFocus = FocusNode();
  String? _error;
  bool _saving = false;

  /// Counts outline requests, so only the latest answer is drawn.
  int _seq = 0;

  @override
  void initState() {
    super.initState();
    _eastFocus.addListener(() => _showLastGood(_eastFocus, _eastText, _east));
    _northFocus.addListener(
      () => _showLastGood(_northFocus, _northText, _north),
    );
    unawaited(_refreshOutline());
  }

  @override
  void dispose() {
    _seq++;
    _eastText.dispose();
    _northText.dispose();
    _eastFocus.dispose();
    _northFocus.dispose();
    super.dispose();
  }

  /// On focus loss the field shows the value in use again.
  void _showLastGood(FocusNode f, TextEditingController c, int value) {
    if (!f.hasFocus && c.text != '$value') c.text = '$value';
  }

  Future<void> _refreshOutline() async {
    final seq = ++_seq;
    List<LatLonDto>? pts;
    try {
      pts = await widget.api.cm93AreaOutline(
        widget.area.key,
        _east.toDouble(),
        _north.toDouble(),
      );
    } catch (_) {
      return; // The last outline stays.
    }
    if (!mounted || !widget.isOpen() || seq != _seq || pts == null) return;
    widget.outline.value = [for (final p in pts) LatLng(p.lat, p.lon)];
  }

  void _set({int? east, int? north}) {
    setState(() {
      if (east != null) {
        _east = _clamp(east);
        _eastText.text = '$_east';
      }
      if (north != null) {
        _north = _clamp(north);
        _northText.text = '$_north';
      }
      _error = null;
    });
    unawaited(_refreshOutline());
  }

  /// Typing: a number is used (and clamped); anything else is ignored until
  /// focus is lost.
  void _typed(String text, {required bool isEast}) {
    final v = int.tryParse(text);
    if (v == null) return;
    final c = _clamp(v);
    final controller = isEast ? _eastText : _northText;
    if (c != v) {
      controller.value = TextEditingValue(
        text: '$c',
        selection: TextSelection.collapsed(offset: '$c'.length),
      );
    }
    setState(() {
      if (isEast) {
        _east = c;
      } else {
        _north = c;
      }
      _error = null;
    });
    unawaited(_refreshOutline());
  }

  Future<void> _save() async {
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      await widget.api.setCm93Offset(
        widget.area.key,
        _east.toDouble(),
        _north.toDouble(),
      );
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _saving = false;
        _error = 'Could not save: ${errorText(e)}';
      });
      return;
    }
    if (mounted) widget.onClose();
  }

  Widget _row(
    BuildContext context, {
    required Key rowKey,
    required Key fieldKey,
    required String label,
    required TextEditingController controller,
    required FocusNode focus,
    required int value,
    required bool isEast,
  }) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    void nudge(int d) =>
        isEast ? _set(east: _east + d) : _set(north: _north + d);
    Widget button(int d) => OutlinedButton(
      style: OutlinedButton.styleFrom(
        visualDensity: VisualDensity.standard,
        minimumSize: Size(sizes.smallButton, sizes.smallButton),
        padding: EdgeInsets.symmetric(horizontal: sizes.gapSmall),
      ),
      onPressed: _saving ? null : () => nudge(d),
      child: Text('${d < 0 ? '−' : '+'}${d.abs()}'),
    );
    Widget group(List<int> ds) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        for (final d in ds) ...[button(d), SizedBox(width: sizes.gapSmall)],
      ],
    );
    return Padding(
      key: rowKey,
      padding: EdgeInsets.symmetric(
        horizontal: sizes.pagePad,
        vertical: sizes.gapSmall,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              SizedBox(
                width: sizes.offsetLabelWidth,
                child: Text(label, style: theme.textTheme.titleMedium),
              ),
              SizedBox(
                width: sizes.offsetFieldWidth,
                child: TextField(
                  key: fieldKey,
                  controller: controller,
                  focusNode: focus,
                  enabled: !_saving,
                  textAlign: TextAlign.end,
                  keyboardType: const TextInputType.numberWithOptions(
                    signed: true,
                  ),
                  inputFormatters: [
                    FilteringTextInputFormatter.allow(RegExp(r'[-0-9]')),
                  ],
                  onChanged: (t) => _typed(t, isEast: isEast),
                  decoration: InputDecoration(
                    isDense: false,
                    constraints: BoxConstraints(minHeight: sizes.smallButton),
                  ),
                ),
              ),
              SizedBox(width: sizes.gapSmall),
              Text('m', style: theme.textTheme.bodyLarge),
            ],
          ),
          SizedBox(height: sizes.gapSmall),
          // Both groups on one line when they fit, else one line each.
          Wrap(
            runSpacing: sizes.gapSmall,
            spacing: sizes.gap,
            children: [
              group(const [-100, -10, -1]),
              group(const [1, 10, 100]),
            ],
          ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final area = widget.area;
    final we = area.wgsEastM;
    final wn = area.wgsNorthM;
    final wgs = (we == null || wn == null) ? null : _wgsText(we, wn);
    ButtonStyle full() => OutlinedButton.styleFrom(
      visualDensity: VisualDensity.standard,
      minimumSize: Size(sizes.smallButton, sizes.smallButton),
    );
    // Never taller than the allowed share of what the keyboard leaves, so
    // the strips and the SIMULATOR banner at the top stay in view.
    final media = MediaQuery.of(context);
    final maxHeight =
        (media.size.height - media.viewInsets.bottom) *
        sizes.sheetMaxScreenFraction;
    return ConstrainedBox(
      constraints: BoxConstraints(maxHeight: maxHeight),
      child: Material(
        key: const ValueKey('cm93Sheet'),
        color: theme.colorScheme.surface,
        child: SafeArea(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (MobScope.maybeOf(context) != null)
                Padding(
                  padding: EdgeInsets.only(
                    right: sizes.gap,
                    top: sizes.gapSmall,
                  ),
                  child: const Align(
                    alignment: Alignment.centerRight,
                    child: MobHeaderButton(),
                  ),
                ),
              Flexible(
                child: SingleChildScrollView(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Padding(
                        padding: EdgeInsets.fromLTRB(
                          sizes.pagePad,
                          sizes.gapSmall,
                          sizes.pagePad,
                          0,
                        ),
                        child: Text(
                          'CM93 area ${area.label} · 1:${area.scale}',
                          style: theme.textTheme.titleLarge,
                        ),
                      ),
                      _row(
                        context,
                        rowKey: const ValueKey('cm93East'),
                        fieldKey: const ValueKey('cm93EastField'),
                        label: 'East',
                        controller: _eastText,
                        focus: _eastFocus,
                        value: _east,
                        isEast: true,
                      ),
                      _row(
                        context,
                        rowKey: const ValueKey('cm93North'),
                        fieldKey: const ValueKey('cm93NorthField'),
                        label: 'North',
                        controller: _northText,
                        focus: _northFocus,
                        value: _north,
                        isEast: false,
                      ),
                      if (wgs != null)
                        Padding(
                          padding: EdgeInsets.symmetric(
                            horizontal: sizes.pagePad,
                          ),
                          child: Text(
                            "Chart's own WGS 84 shift: $wgs",
                            style: theme.textTheme.bodyMedium,
                          ),
                        ),
                      if (_error != null)
                        Padding(
                          padding: EdgeInsets.fromLTRB(
                            sizes.pagePad,
                            sizes.gapSmall,
                            sizes.pagePad,
                            0,
                          ),
                          child: Text(
                            _error!,
                            key: const ValueKey('cm93Error'),
                            style: theme.textTheme.bodyMedium?.copyWith(
                              color: theme.colorScheme.error,
                            ),
                          ),
                        ),
                      Padding(
                        padding: EdgeInsets.all(sizes.pagePad),
                        child: Wrap(
                          spacing: sizes.gap,
                          runSpacing: sizes.gapSmall,
                          children: [
                            OutlinedButton(
                              style: full(),
                              onPressed: _saving
                                  ? null
                                  : () => _set(east: 0, north: 0),
                              child: const Text('Reset to 0'),
                            ),
                            OutlinedButton(
                              style: full(),
                              onPressed: widget.onClose,
                              child: const Text('Cancel'),
                            ),
                            FilledButton(
                              style: FilledButton.styleFrom(
                                visualDensity: VisualDensity.standard,
                                minimumSize: Size(
                                  sizes.smallButton,
                                  sizes.smallButton,
                                ),
                              ),
                              onPressed: _saving ? null : _save,
                              child: const Text('Save'),
                            ),
                          ],
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// `4 m E, 5 m S`, always both axes, as the chart gives them.
String _wgsText(double e, double n) =>
    '${e.round().abs()} m ${e >= 0 ? 'E' : 'W'}, '
    '${n.round().abs()} m ${n >= 0 ? 'N' : 'S'}';

// SPDX-License-Identifier: GPL-3.0-or-later

/// A row under Layers for a weather field (weather plan, Task B5; mocks
/// §2). Closed it is a switch, a name ("Wind · GFS 0.25°") and one line: the
/// run and its age, or what is wrong. The ▾ button opens the look, a legend
/// for shading, and the source with its licence: two levels at most.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../tides/tide_prefs.dart';
import 'panel_units.dart';
import 'weather_format.dart';

class FieldLayerRow extends StatefulWidget {
  const FieldLayerRow({
    super.key,
    required this.api,
    required this.layer,
    required this.pluginName,
    required this.chartMs,
    required this.nowMs,
    required this.units,
    required this.mode,
    required this.onChanged,
  });

  final EngineApi api;
  final FieldLayerDto layer;

  /// The name of the plugin that publishes the field.
  final String? pluginName;

  /// The chart time and the clock, UTC milliseconds.
  final int chartMs;
  final int nowMs;
  final PanelUnits units;
  final ColourModeDto mode;

  /// The switch or the look changed.
  final void Function(bool on, FieldLookDto look) onChanged;

  @override
  State<FieldLayerRow> createState() => _FieldLayerRowState();
}

/// What the line under a row's name says, and whether it is a caution.
({String text, bool caution}) fieldStatus(
  FieldLayerDto l, {
  required int chartMs,
  required int nowMs,
  required PanelUnits units,
}) {
  final runAgeH = (nowMs - l.runMs) / 3600000;
  final stale = runAgeH > staleRunHours;
  final run = 'run ${runText(l.runMs)}, ${ageText(l.runMs, nowMs)}';
  if (l.on_ && !fieldInRange(l, chartMs)) {
    return (text: 'No forecast for ${dayTime(chartMs, units)}', caution: true);
  }
  final far = l.on_ && hoursFromNearestStep(l, chartMs) > farFromStepHours;
  final notes = [
    if (stale) 'old',
    if (far)
      'nearest forecast ${hoursFromNearestStep(l, chartMs).round()} h away',
  ];
  return (
    text: notes.isEmpty ? run : '$run · ${notes.join(', ')}',
    caution: stale || far,
  );
}

class _FieldLayerRowState extends State<FieldLayerRow> {
  bool _open = false;
  Future<List<FieldLegendBandDto>>? _legend;
  (String, ColourModeDto)? _legendFor;

  Future<List<FieldLegendBandDto>> _legendFuture() {
    final key = (widget.layer.id, widget.mode);
    if (_legendFor != key || _legend == null) {
      _legendFor = key;
      _legend = widget.api
          .fieldLegend(widget.layer.id, widget.mode)
          .catchError((Object _) => const <FieldLegendBandDto>[]);
    }
    return _legend!;
  }

  @override
  Widget build(BuildContext context) {
    final l = widget.layer;
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final caution =
        theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.error;
    final status = fieldStatus(
      l,
      chartMs: widget.chartMs,
      nowMs: widget.nowMs,
      units: widget.units,
    );
    final name = '${quantityName(l.quantity)} · ${modelOf(l.source)}';
    final box = Size.square(sizes.tapFloor);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: EdgeInsets.symmetric(horizontal: sizes.gap),
          child: Row(
            children: [
              Expanded(
                child: InkWell(
                  key: Key('fieldRow_${l.id}'),
                  onTap: () => widget.onChanged(!l.on_, l.look),
                  child: ConstrainedBox(
                    constraints: BoxConstraints(minHeight: sizes.tile),
                    child: Row(
                      children: [
                        Expanded(
                          child: Padding(
                            padding: EdgeInsets.symmetric(
                              vertical: sizes.gapSmall,
                            ),
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  l.stopped ? '$name (stopped)' : name,
                                  style: sizes.rowTitle(theme.textTheme),
                                ),
                                Text(
                                  status.text,
                                  key: Key('fieldStatus_${l.id}'),
                                  style: sizes
                                      .rowDetail(theme.textTheme)
                                      ?.copyWith(
                                        color: status.caution ? caution : null,
                                      ),
                                ),
                              ],
                            ),
                          ),
                        ),
                        SizedBox(width: sizes.gapLarge),
                        Switch(
                          key: Key('fieldSwitch_${l.id}'),
                          value: l.on_,
                          onChanged: (on) => widget.onChanged(on, l.look),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
              IconButton(
                key: Key('fieldOpen_${l.id}'),
                tooltip: _open ? 'Close' : 'Look and source',
                style: IconButton.styleFrom(
                  minimumSize: box,
                  fixedSize: box,
                  visualDensity: VisualDensity.standard,
                  tapTargetSize: MaterialTapTargetSize.padded,
                ),
                icon: Icon(_open ? Icons.arrow_drop_up : Icons.arrow_drop_down),
                onPressed: () => setState(() => _open = !_open),
              ),
            ],
          ),
        ),
        if (_open) _detail(context),
      ],
    );
  }

  Widget _detail(BuildContext context) {
    final l = widget.layer;
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final small = Size(sizes.smallButton, sizes.smallButton);
    return Padding(
      padding: EdgeInsets.symmetric(horizontal: sizes.gap),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Wrap(
            spacing: sizes.gapSmall,
            runSpacing: sizes.gapSmall,
            children: [
              for (final look in l.looks)
                look == l.look
                    ? FilledButton(
                        key: Key('fieldLook_${l.id}_${look.name}'),
                        style: FilledButton.styleFrom(
                          minimumSize: small,
                          visualDensity: VisualDensity.standard,
                        ),
                        onPressed: () => widget.onChanged(l.on_, look),
                        child: Text(lookName(look)),
                      )
                    : OutlinedButton(
                        key: Key('fieldLook_${l.id}_${look.name}'),
                        style: OutlinedButton.styleFrom(
                          minimumSize: small,
                          visualDensity: VisualDensity.standard,
                        ),
                        onPressed: () => widget.onChanged(l.on_, look),
                        child: Text(lookName(look)),
                      ),
            ],
          ),
          if (l.look == FieldLookDto.shading) ...[
            SizedBox(height: sizes.gapSmall),
            FutureBuilder<List<FieldLegendBandDto>>(
              future: _legendFuture(),
              builder: (context, snap) => _Legend(
                key: Key('fieldLegend_${l.id}'),
                quantity: l.quantity,
                bands: snap.data ?? const [],
                height: widget.units.height,
              ),
            ),
          ],
          SizedBox(height: sizes.gapSmall),
          Text(
            l.source,
            key: Key('fieldSource_${l.id}'),
            style: sizes.rowDetail(theme.textTheme),
          ),
          if (widget.pluginName case final p?)
            Text(p, style: sizes.rowDetail(theme.textTheme)),
          SizedBox(height: sizes.gapSmall),
        ],
      ),
    );
  }
}

/// The steps of a shaded layer: a box of each colour with the step's start,
/// the last as "6+", in the user's units.
class _Legend extends StatelessWidget {
  const _Legend({
    super.key,
    required this.quantity,
    required this.bands,
    required this.height,
  });

  final FieldQuantityDto quantity;
  final List<FieldLegendBandDto> bands;
  final HeightUnit height;

  @override
  Widget build(BuildContext context) {
    if (bands.isEmpty) return const SizedBox.shrink();
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final unit = legendUnit(quantity, height);
    final style = sizes.rowDetail(theme.textTheme);
    String label(int i) {
      final v = plainNumber(legendValue(quantity, bands[i].lo, height));
      final last = i == bands.length - 1;
      final text = last ? '$v+' : v;
      return i == 0 ? '$text $unit' : text;
    }

    return Wrap(
      spacing: sizes.gapSmall,
      runSpacing: sizes.gapSmall,
      children: [
        for (var i = 0; i < bands.length; i++)
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                width: sizes.gap * 1.5,
                height: sizes.gap * 1.5,
                color: Color(bands[i].argb),
              ),
              SizedBox(width: sizes.legendSwatchGap),
              Text(label(i), style: style),
            ],
          ),
      ],
    );
  }
}

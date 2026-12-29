// SPDX-License-Identifier: GPL-3.0-or-later

/// The buttons plugins put on the chart, bottom left, two rows at most with
/// the rest under "More", and the colour scale over them while colours are
/// drawn. A plugin gives words and values; the look is Dhruva's.
library;

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_sheet.dart';
import 'field_format.dart';
import 'panel_rows.dart';
import 'panel_units.dart';

class ChartButtons extends StatelessWidget {
  const ChartButtons({
    super.key,
    required this.buttons,
    required this.width,
    required this.cells,
    required this.onPress,
    this.keyPrefix = 'chartButton',
  });

  /// Keys each button `<prefix>_<plugin>_<id>`.
  final String keyPrefix;

  final List<ChartButtonDto> buttons;

  /// The room across.
  final double width;

  /// How one plugin's cells are written.
  final CellContext Function(String plugin) cells;
  final void Function(ChartButtonDto) onPress;

  static const _rows = 2;
  static const _mostAcross = 3;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final across = math.min(
      _mostAcross,
      ((width + sizes.gapSmall) / (sizes.chartButtonWidth + sizes.gapSmall))
          .floor(),
    );
    if (buttons.isEmpty || across < 1) return const SizedBox.shrink();
    final room = across * _rows;
    final more = buttons.length > room;
    final shown = more ? buttons.take(room - 1).toList() : buttons;
    final rest = more ? buttons.sublist(room - 1) : const <ChartButtonDto>[];
    return ConstrainedBox(
      constraints: BoxConstraints(
        maxWidth:
            across * sizes.chartButtonWidth + (across - 1) * sizes.gapSmall,
      ),
      child: Wrap(
        spacing: sizes.gapSmall,
        runSpacing: sizes.gapSmall,
        children: [
          for (final b in shown) _button(context, b, () => onPress(b)),
          if (more)
            _Chip(
              key: const Key('chartButtonsMore'),
              onPressed: () => _showRest(context, rest),
              child: const Text('More'),
            ),
        ],
      ),
    );
  }

  Widget _button(BuildContext context, ChartButtonDto b, VoidCallback press) {
    final caution = Theme.of(context).extension<DhruvaColors>()!.warning;
    final ctx = cells(b.plugin);
    final warning = b.level == PluginLevelDto.warning;
    return _Chip(
      key: Key('${keyPrefix}_${b.plugin}_${b.id}'),
      onPressed: press,
      border: warning ? caution : null,
      child: Text.rich(
        ctx.line(b.label, caution),
        maxLines: 2,
        overflow: TextOverflow.ellipsis,
        textAlign: TextAlign.center,
        style: warning ? TextStyle(color: caution) : null,
      ),
    );
  }

  void _showRest(BuildContext context, List<ChartButtonDto> rest) {
    final sizes = DhruvaSizes.of(context);
    showDhruvaSheet<void>(
      context: context,
      builder: (sheet) => SafeArea(
        child: Padding(
          padding: EdgeInsets.all(sizes.gap),
          child: Wrap(
            spacing: sizes.gapSmall,
            runSpacing: sizes.gapSmall,
            children: [
              for (final b in rest)
                _button(context, b, () {
                  Navigator.of(sheet).pop();
                  onPress(b);
                }),
            ],
          ),
        ),
      ),
    );
  }
}

class _Chip extends StatelessWidget {
  const _Chip({
    super.key,
    required this.onPressed,
    required this.child,
    this.border,
  });

  final VoidCallback onPressed;
  final Widget child;
  final Color? border;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    return SizedBox(
      width: sizes.chartButtonWidth,
      child: OutlinedButton(
        style: OutlinedButton.styleFrom(
          backgroundColor: colors.panel,
          minimumSize: Size(sizes.chartButtonWidth, sizes.button),
          padding: EdgeInsets.symmetric(
            horizontal: sizes.gapSmall,
            vertical: sizes.shortGap,
          ),
          visualDensity: VisualDensity.standard,
          side: border == null
              ? null
              : BorderSide(color: border!, width: sizes.noteBorder),
        ),
        onPressed: onPressed,
        child: child,
      ),
    );
  }
}

/// The colour steps of one shaded layer, in the unit people read.
class FieldScale extends StatefulWidget {
  const FieldScale({
    super.key,
    required this.api,
    required this.layer,
    required this.mode,
    required this.units,
  });

  final EngineApi api;
  final FieldLayerDto layer;
  final ColourModeDto mode;
  final PanelUnits units;

  @override
  State<FieldScale> createState() => _FieldScaleState();
}

class _FieldScaleState extends State<FieldScale> {
  late Future<List<FieldLegendBandDto>> _bands = _read();

  Future<List<FieldLegendBandDto>> _read() => widget.api
      .fieldLegend(widget.layer.id, widget.mode)
      .catchError((Object _) => const <FieldLegendBandDto>[]);

  @override
  void didUpdateWidget(FieldScale old) {
    super.didUpdateWidget(old);
    if (old.layer.id != widget.layer.id || old.mode != widget.mode) {
      _bands = _read();
    }
  }

  @override
  Widget build(BuildContext context) => FutureBuilder(
    future: _bands,
    builder: (context, snapshot) {
      final bands = snapshot.data ?? const [];
      if (bands.isEmpty) return const SizedBox.shrink();
      final theme = Theme.of(context);
      final sizes = DhruvaSizes.of(context);
      final q = widget.layer.quantity;
      final unit = legendUnit(q, widget.units.height);
      if (bands.first.at != null) return _washKey(context, bands, unit);
      return Material(
        key: const Key('fieldScale'),
        color: theme.extension<DhruvaColors>()!.panel,
        child: Padding(
          padding: EdgeInsets.all(sizes.shortGap),
          child: Wrap(
            crossAxisAlignment: WrapCrossAlignment.end,
            children: [
              for (final b in bands)
                Column(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Container(
                      width: sizes.gapLarge * 2,
                      height: sizes.gap,
                      color: Color(b.argb),
                    ),
                    Text(
                      plainNumber(legendValue(q, b.lo, widget.units.height)),
                      style: theme.textTheme.bodySmall,
                    ),
                  ],
                ),
              if (unit.isNotEmpty)
                Padding(
                  padding: EdgeInsets.only(left: sizes.gapSmall),
                  child: Text(unit, style: theme.textTheme.bodySmall),
                ),
            ],
          ),
        ),
      );
    },
  );

  /// The key of a wash: one bar over the deep water's colour, blended as the
  /// wash is, with the values of the steps at 10, 20, 30, 40 and 50 kn.
  Widget _washKey(
    BuildContext context,
    List<FieldLegendBandDto> bands,
    String unit,
  ) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final q = widget.layer.quantity;
    final style = theme.textTheme.bodySmall;
    final named = [
      for (final b in bands)
        if (const [.2, .4, .6, .8, 1.0].any((at) => (b.at! - at).abs() < .001))
          b,
    ];
    return Material(
      key: const Key('fieldScale'),
      color: Color(bands.first.ground),
      child: Padding(
        padding: EdgeInsets.all(sizes.shortGap),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.end,
          children: [
            SizedBox(
              width: sizes.legendBarWidth,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  SizedBox(
                    height: sizes.gap,
                    child: DecoratedBox(
                      key: const Key('fieldScaleBar'),
                      decoration: BoxDecoration(
                        gradient: LinearGradient(
                          colors: [for (final b in bands) Color(b.argb)],
                          stops: [for (final b in bands) b.at!],
                        ),
                      ),
                    ),
                  ),
                  Stack(
                    children: [
                      for (final b in named)
                        Align(
                          alignment: Alignment(2 * b.at! - 1, 0),
                          child: Text(
                            '${plainNumber(legendValue(q, b.lo, widget.units.height))}'
                            '${b.at! >= 1 ? '+' : ''}',
                            style: style,
                          ),
                        ),
                    ],
                  ),
                ],
              ),
            ),
            if (unit.isNotEmpty)
              Padding(
                padding: EdgeInsets.only(left: sizes.gapSmall),
                child: Text(unit, style: style),
              ),
          ],
        ),
      ),
    );
  }
}

// SPDX-License-Identifier: GPL-3.0-or-later

/// The buttons plugins put on the chart, bottom left, two rows with the rest
/// under "More" (warnings never go there), and the colour scale over them
/// while colours are drawn. On a low chart the scale and all but warnings are
/// behind one small button. A plugin gives words and values; the look is
/// Dhruva's.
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
    this.hidden = const [],
    this.colours,
  });

  /// Buttons a low chart has no room for, and its colour scale: one small
  /// button opens them.
  final List<ChartButtonDto> hidden;
  final Widget? colours;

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
    var across = math.min(
      _mostAcross,
      ((width + sizes.gapSmall) / (sizes.chartButtonWidth + sizes.gapSmall))
          .floor(),
    );
    final small = hidden.isNotEmpty || colours != null;
    // Where not even one fits, one that has to be seen takes what there is.
    if (across < 1 &&
        width >= sizes.button &&
        (small || buttons.any(mustBeSeen))) {
      across = 1;
    }
    if ((buttons.isEmpty && !small) || across < 1) {
      return const SizedBox.shrink();
    }
    final chipWidth = math.min(sizes.chartButtonWidth, width);
    final room = across * _rows;
    final more = buttons.length > room;
    final kept = more ? _kept(buttons, room - 1) : buttons.toSet();
    // At large text a button is as wide as its words, so fewer may fit.
    final large = _largeText(context);
    if (large) _fitRows(context, kept, width, chipWidth);
    // Both lists stay in the order given.
    final shown = buttons.where(kept.contains).toList();
    final rest = buttons.where((b) => !kept.contains(b)).toList();
    return ConstrainedBox(
      constraints: BoxConstraints(
        maxWidth: large
            ? width
            : across * chipWidth + (across - 1) * sizes.gapSmall,
      ),
      child: Wrap(
        spacing: sizes.gapSmall,
        runSpacing: sizes.gapSmall,
        children: [
          // First: where there is no room for both, the warnings stay in
          // view and this one is a drag away.
          if (small) _smallButton(context, chipWidth, width),
          for (final b in shown)
            _button(context, b, () => onPress(b), chipWidth, width),
          if (rest.isNotEmpty)
            _Chip(
              key: const Key('chartButtonsMore'),
              width: chipWidth,
              onPressed: () => _showRest(context, rest, title: 'More'),
              child: const Text('More'),
            ),
        ],
      ),
    );
  }

  static bool _largeText(BuildContext context) =>
      MediaQuery.textScalerOf(context).scale(1) > 1;

  /// The width [b] takes to have its words on one line, and the height of
  /// that line. The space beside the words clears the button's round ends.
  ({double width, double line}) _oneLine(
    BuildContext context,
    ChartButtonDto b,
  ) {
    final theme = Theme.of(context);
    final caution = theme.extension<DhruvaColors>()!.warning;
    final style =
        theme.outlinedButtonTheme.style?.textStyle?.resolve({}) ??
        theme.textTheme.labelLarge;
    final painter = TextPainter(
      text: TextSpan(
        style: style,
        children: [cells(b.plugin).line(b.label, caution)],
      ),
      textDirection: Directionality.of(context),
      textScaler: MediaQuery.textScalerOf(context),
      maxLines: 1,
    )..layout();
    final size = painter.size;
    painter.dispose();
    final sizes = DhruvaSizes.of(context);
    final side = math.max(sizes.gapSmall, size.height / 2);
    return (
      width: (size.width + 2 * side + 2 * sizes.noteBorder).ceilToDouble(),
      line: size.height,
    );
  }

  /// Takes buttons out of [kept], last first, until those left and "More"
  /// stand in [_rows] rows of [width]. Those that must be seen stay.
  void _fitRows(
    BuildContext context,
    Set<ChartButtonDto> kept,
    double width,
    double least,
  ) {
    final gap = DhruvaSizes.of(context).gapSmall;
    while (true) {
      final widths = [
        for (final b in buttons)
          if (kept.contains(b))
            _oneLine(context, b).width.clamp(least, math.max(least, width)),
        if (kept.length < buttons.length) least,
      ];
      var rows = 1;
      var used = -gap;
      for (final w in widths) {
        if (used + gap + w > width && used > 0) {
          rows++;
          used = -gap;
        }
        used += gap + w;
      }
      if (rows <= _rows) return;
      final spare = buttons.where((b) => kept.contains(b) && !mustBeSeen(b));
      if (spare.isEmpty) return;
      kept.remove(spare.last);
    }
  }

  /// A button that has to be seen without a tap: a warning, or one that is
  /// only there because the chart shows nothing of its plugin's here.
  static bool mustBeSeen(ChartButtonDto b) =>
      b.outsideOnly || b.level == PluginLevelDto.warning;

  /// The buttons that are not put under "More" when [places] is all there
  /// is room for. A warning, and a button that is only there because the
  /// chart shows nothing of its plugin's here, has to be seen without a tap,
  /// or an empty chart reads as "nothing there": every one of those is kept,
  /// in a third row if need be, and the others fill what is left.
  static Set<ChartButtonDto> _kept(List<ChartButtonDto> all, int places) {
    final urgent = [
      for (final b in all)
        if (mustBeSeen(b)) b,
    ];
    return {
      ...urgent,
      ...all
          .where((b) => !urgent.contains(b))
          .take(math.max(0, places - urgent.length)),
    };
  }

  Widget _button(
    BuildContext context,
    ChartButtonDto b,
    VoidCallback press,
    double? width,
    double room,
  ) {
    final caution = Theme.of(context).extension<DhruvaColors>()!.warning;
    final ctx = cells(b.plugin);
    final warning = b.level == PluginLevelDto.warning;
    var wide = width;
    double? side;
    var square = false;
    if (_largeText(context)) {
      // As wide as the words on one line, up to the room there is.
      final one = _oneLine(context, b);
      final least = width ?? DhruvaSizes.of(context).chartButtonWidth;
      wide = one.width.clamp(math.min(least, room), room);
      square = one.width > room;
      // Two lines: corners the words cannot cross.
      side = square
          ? DhruvaSizes.of(context).gapLarge
          : math.max(DhruvaSizes.of(context).gapSmall, one.line / 2);
    }
    return _Chip(
      key: Key('${keyPrefix}_${b.plugin}_${b.id}'),
      width: wide,
      side: side,
      square: square,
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

  /// Named for the first button behind it, in that button's own words.
  Widget _smallButton(BuildContext context, double least, double room) {
    final sizes = DhruvaSizes.of(context);
    final first = hidden.firstOrNull;
    final caution = Theme.of(context).extension<DhruvaColors>()!.warning;
    final InlineSpan words = first == null
        ? const TextSpan(text: 'Colours')
        : cells(first.plugin).line(first.label, caution);
    var wide = least;
    if (first != null && _largeText(context)) {
      wide = (_oneLine(context, first).width + sizes.gapLarge).clamp(
        math.min(least, room),
        room,
      );
    }
    return _Chip(
      key: const Key('chartButtonsRest'),
      width: wide,
      onPressed: () =>
          _showRest(context, hidden, title: words.toPlainText(), over: colours),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Flexible(
            child: Text.rich(
              words,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              textAlign: TextAlign.center,
            ),
          ),
          Icon(Icons.expand_less, size: sizes.gapLarge),
        ],
      ),
    );
  }

  void _showRest(
    BuildContext context,
    List<ChartButtonDto> rest, {
    required String title,
    Widget? over,
  }) {
    final sizes = DhruvaSizes.of(context);
    showDhruvaSheet<void>(
      title: title,
      modal: true,
      context: context,
      // With the colour key, as tall as it needs: more of it is in sight.
      isScrollControlled: over != null,
      builder: (sheet) => SafeArea(
        child: Padding(
          padding: EdgeInsets.all(sizes.gap),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            spacing: sizes.gap,
            children: [
              ?over,
              Wrap(
                spacing: sizes.gapSmall,
                runSpacing: sizes.gapSmall,
                children: [
                  for (final b in rest)
                    _button(
                      context,
                      b,
                      () {
                        Navigator.of(sheet).pop();
                        onPress(b);
                      },
                      null,
                      MediaQuery.sizeOf(sheet).width - 2 * sizes.gap,
                    ),
                ],
              ),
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
    this.width,
    this.side,
    this.square = false,
  });

  /// The space beside the words; the usual small gap if null.
  final double? side;

  /// Rounded corners instead of round ends.
  final bool square;

  /// Narrower than the usual, where that does not fit.
  final double? width;

  final VoidCallback onPressed;
  final Widget child;
  final Color? border;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    final wide = width ?? sizes.chartButtonWidth;
    return SizedBox(
      width: wide,
      child: OutlinedButton(
        style: OutlinedButton.styleFrom(
          backgroundColor: colors.panel,
          minimumSize: Size(wide, sizes.button),
          padding: EdgeInsets.symmetric(
            horizontal: side ?? sizes.gapSmall,
            vertical: sizes.shortGap,
          ),
          visualDensity: VisualDensity.standard,
          shape: square
              ? RoundedRectangleBorder(
                  borderRadius: BorderRadius.circular(sizes.gapLarge),
                )
              : null,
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

  /// The key of a wash: one bar over the deep water's colour, a flat block
  /// for each step, with the value each starts at under its left edge.
  Widget _washKey(
    BuildContext context,
    List<FieldLegendBandDto> bands,
    String unit,
  ) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final q = widget.layer.quantity;
    final style = theme.textTheme.bodySmall;
    Size measure(String text) {
      final painter = TextPainter(
        text: TextSpan(text: text, style: style),
        textDirection: Directionality.of(context),
        textScaler: MediaQuery.textScalerOf(context),
      )..layout();
      final size = painter.size;
      painter.dispose();
      return size;
    }

    final numbers = [
      for (final b in bands)
        _edgeNumber(legendValue(q, b.lo, widget.units.height)),
    ];
    final sizesOfText = [for (final n in numbers) measure(n)];
    final widest = sizesOfText.map((s) => s.width).reduce(math.max);
    final tallest = sizesOfText.map((s) => s.height).reduce(math.max);
    final unitWidth = unit.isEmpty ? 0.0 : measure(unit).width + sizes.gapSmall;
    // A block holds its number and the space before the next one.
    final block = widest + sizes.gapSmall;
    return Material(
      key: const Key('fieldScale'),
      color: Color(bands.first.ground),
      child: Padding(
        padding: EdgeInsets.all(sizes.shortGap),
        child: LayoutBuilder(
          builder: (context, constraints) {
            // Wider for large text, as far as there is room; past that,
            // only every other number is written.
            final width = math.min(
              math.max(sizes.legendBarWidth, block * bands.length),
              constraints.maxWidth - unitWidth,
            );
            final each = width / bands.length;
            final every = math.max(1, (block / each - .001).ceil());
            return Row(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                SizedBox(
                  width: width,
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      SizedBox(
                        key: const Key('fieldScaleBar'),
                        height: sizes.gap,
                        child: Row(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            for (final (i, b) in bands.indexed)
                              Expanded(
                                child: ColoredBox(
                                  key: Key('fieldScaleStep$i'),
                                  color: Color(b.argb),
                                ),
                              ),
                          ],
                        ),
                      ),
                      SizedBox(
                        height: tallest,
                        child: Stack(
                          clipBehavior: Clip.none,
                          children: [
                            for (var i = 0; i < bands.length; i += every)
                              Positioned(
                                left: bands[i].at! * width,
                                child: Text(numbers[i], style: style),
                              ),
                          ],
                        ),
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
            );
          },
        ),
      ),
    );
  }
}

/// The value a step of a wash starts at, short enough for its block: two
/// decimals under 1 (a current's 0.25 kn), none from 10.
String _edgeNumber(double v) {
  if (v >= 10) return v.round().toString();
  final hundredths = (v * 100).round();
  return v < 1 && hundredths % 10 != 0 ? v.toStringAsFixed(2) : plainNumber(v);
}

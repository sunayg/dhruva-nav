// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/wide.dart';
import '../settings/ui_prefs.dart';
import '../theme.dart';
import 'bearing_text.dart';
import 'position_text.dart';

/// Big numbers along the bottom of the chart: SOG and COG always, and
/// DTW / BTW / XTE while a route is followed, with [followLine]. In Compact
/// the user can fold the numbers to a thin bar; Comfortable always shows it.
class InstrumentStrip extends StatelessWidget {
  const InstrumentStrip({
    super.key,
    this.fix,
    this.shown,
    this.follow,
    this.folded = false,
    this.onFoldChanged,
    this.bearings = BearingMode.trueOnly,
    this.cogMagDeg,
    this.variation,
    this.model,
    this.onPositionTap,
    this.old = false,
    this.followLine,
    this.columns = false,
    this.lineAbove = false,
  });

  /// A narrow window: the cells stand in equal columns, three where they
  /// fit, with the units in the labels.
  final bool columns;

  /// The follow line stays over the numbers, on a short screen too: in
  /// the column beside the chart.
  final bool lineAbove;

  /// The followed route's line: above the numbers on a phone, left of them
  /// on a wide window, after them on a short screen. It stays when they are
  /// folded.
  final Widget? followLine;

  /// There is no current position: every number from it shows dashes, and
  /// the position, if there is one, is the last one.
  final bool old;

  final PositionFixDto? fix;

  /// The smoothed speed and course the engine shows. SOG and COG are read
  /// from here, not from [fix]. Null (no engine value yet): the fix's own.
  final MotionDto? shown;
  final FollowStatusDto? follow;

  /// True, magnetic or both. Every bearing label says °T or °M.
  final BearingMode bearings;

  /// The course as a magnetic bearing and the variation at the boat, from
  /// the engine's fix event. Null when there is none (blackout).
  final double? cogMagDeg;
  final VariationDto? variation;

  /// For the dates in the out-of-date note.
  final ModelInfoDto? model;

  /// Tap on the position cell.
  final VoidCallback? onPositionTap;

  /// Folded to a thin bar (Compact only), and the way to fold or unfold it.
  final bool folded;
  final ValueChanged<bool>? onFoldChanged;

  /// Instrument numerals in Comfortable, in logical pixels (sp). The
  /// numerals must stay >= 40 in every size (DhruvaSizes.numeral).
  static const numeralSize = 44.0;

  static String sog(double? kn) => kn == null ? '--.-' : kn.toStringAsFixed(1);

  /// Whole degrees, three digits, no unit mark (the label has °T or °M).
  static String bearing(double? deg) {
    if (deg == null) return '---';
    final d = deg.round() % 360;
    return (d < 0 ? d + 360 : d).toString().padLeft(3, '0');
  }

  static const _noDistance = '--.-';

  /// The cells that must be in the first row, whole, however little room
  /// the safety strips leave: SOG and COG (the first two).
  static const firstRowCells = 2;

  /// The most columns the cells stand in.
  static const _mostColumns = 3;

  static String distance(double nm) =>
      nm < 10 ? nm.toStringAsFixed(2) : nm.toStringAsFixed(1);

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    final sizes = DhruvaSizes.of(context);
    final f = follow;
    final following = f != null && !f.finished;
    if (sizes.isCompact && folded) {
      return _panel(
        context,
        colors,
        _FoldedBar(
          // The line, if there is one, says what is followed.
          following: following && followLine == null,
          onTap: () => onFoldChanged?.call(false),
        ),
      );
    }
    final sogKn = old ? null : (shown != null ? shown!.sogKn : fix?.sogKn);
    final cogDeg = old ? null : (shown != null ? shown!.cogDeg : fix?.cogDeg);
    String named(String name, String unit) => columns ? '$name $unit' : name;
    final sogCell = _Cell(
      label: named('SOG', 'kn'),
      value: sog(sogKn),
      unit: columns ? null : 'kn',
      samples: const ['88.8'],
      valueKey: const Key('sogValue'),
    );
    final cogCell = _bearingCell(
      sizes,
      'COG',
      'cog',
      cogDeg,
      cogDeg == null ? null : cogMagDeg,
    );
    final positionCell = fix == null
        ? null
        : _PositionCell(fix: fix!, old: old, onTap: onPositionTap);
    final routeCells = <_Cell>[];
    if (following) {
      final side = f.xteNm >= 0 ? 'R' : 'L';
      final dtwCell = _Cell(
        label: named('DTW', 'nm'),
        value: old ? _noDistance : distance(f.dtwNm),
        unit: columns ? null : 'nm',
        samples: const ['88.8'],
      );
      final btwCell = _bearingCell(
        sizes,
        'BTW',
        'btw',
        old ? null : f.btwDeg,
        old ? null : f.btwMagDeg,
      );
      final xteCell = _Cell(
        label: named('XTE', 'nm'),
        value: old ? _noDistance : distance(f.xteNm.abs()),
        unit: columns ? (old ? null : side) : (old ? 'nm' : 'nm $side'),
        samples: const ['8.88'],
        unitSamples: columns ? const ['R', 'L'] : const [],
      );
      // In columns XTE ends the first row, and COG stands over BTW.
      routeCells.addAll(
        columns ? [xteCell, dtwCell, btwCell] : [dtwCell, btwCell, xteCell],
      );
    }
    // SOG and COG make the first row when the screen is narrow (the safety
    // strips keep that row in view, see `firstRowCells`).
    final cells = <_Cell>[sogCell, cogCell, ...routeCells];
    final numbers = columns
        ? _Columns(cells: cells, position: positionCell)
        : _wrap([...cells, ?positionCell], sizes);
    final note = bearings == BearingMode.trueOnly
        ? null
        : _note(variation ?? f?.var_);
    final body = sizes.isCompact
        ? Row(
            children: [
              Expanded(child: numbers),
              IconButton(
                key: const Key('instrumentsFoldButton'),
                tooltip: 'Hide instruments',
                constraints: BoxConstraints.tightFor(
                  width: sizes.button,
                  height: sizes.button,
                ),
                padding: EdgeInsets.zero,
                onPressed: () => onFoldChanged?.call(true),
                icon: const Icon(Icons.expand_more),
              ),
            ],
          )
        : numbers;
    return _panel(
      context,
      colors,
      Padding(
        padding: EdgeInsets.symmetric(
          horizontal: sizes.gap,
          vertical: sizes.instrumentPadV,
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            body,
            if (note != null)
              Text(
                note,
                key: const Key('magneticNote'),
                style: TextStyle(
                  color: colors.warning,
                  fontSize: sizes.instrumentLabel,
                  fontWeight: FontWeight.w700,
                ),
              ),
          ],
        ),
      ),
    );
  }

  /// [numbers] (or the folded bar) on the panel, with the follow line. The
  /// line adds no Wrap: the height of the first row of numbers is measured
  /// from the first one found.
  Widget _panel(BuildContext context, DhruvaColors colors, Widget numbers) {
    final sizes = DhruvaSizes.of(context);
    final line = followLine;
    var content = numbers;
    if (line != null) {
      final rule = BorderSide(color: Theme.of(context).dividerColor);
      final short = MediaQuery.sizeOf(context).height < sizes.shortScreen;
      final beside = !short && isWide(context);
      final after = FollowLinePlace.lastOf(context) || (short && !lineAbove);
      final boxed = Container(
        width: beside ? sizes.followLineWidth : null,
        // On a phone in columns the line's own height is room enough.
        padding: EdgeInsets.symmetric(
          horizontal: sizes.gap,
          vertical: columns ? 0 : sizes.instrumentPadV,
        ),
        decoration: BoxDecoration(
          border: beside
              ? Border(right: rule)
              : after
              ? Border(top: rule)
              : Border(bottom: rule),
        ),
        child: line,
      );
      final folded = sizes.isCompact && this.folded;
      final marked = _FollowLineBox(
        stacked: !beside && (folded || lineAbove || !short),
        counted: !beside && (folded || !after),
        child: boxed,
      );
      content = beside
          ? Row(
              children: [
                marked,
                Expanded(child: numbers),
              ],
            )
          : Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: after ? [numbers, marked] : [marked, numbers],
            );
    }
    return Material(
      color: colors.panel,
      child: SafeArea(top: false, child: content),
    );
  }

  String? _note(VariationDto? v) =>
      v == null ? null : magneticNote(v, model: model);

  /// A bearing cell in the chosen mode. Compact keeps one big number and
  /// puts the other value in the label; Comfortable stacks two numbers.
  _Cell _bearingCell(
    DhruvaSizes sizes,
    String name,
    String key,
    double? trueDeg,
    double? magDeg,
  ) {
    final t = bearing(trueDeg);
    final m = trueDeg == null || magDeg == null ? '—' : bearing(magDeg);
    final valueKey = Key('${key}Value');
    return switch (bearings) {
      BearingMode.trueOnly => _Cell(
        label: '$name °T',
        value: t,
        samples: const ['888'],
        valueKey: valueKey,
      ),
      BearingMode.magnetic => _Cell(
        label: '$name °M',
        value: m,
        samples: const ['888'],
        valueKey: valueKey,
      ),
      BearingMode.both when sizes.isCompact => _Cell(
        label: '$name °T · $m°M',
        labelSample: '$name °T · 888°M',
        value: t,
        samples: const ['888'],
        valueKey: valueKey,
      ),
      BearingMode.both => _Cell(
        label: name,
        value: '$t°T',
        samples: const ['888°T', '888°M'],
        extraValue: '$m°M',
        valueKey: valueKey,
        extraKey: Key('${key}ValueMag'),
      ),
    };
  }
}

/// Tells the strip to put its follow line after the numbers, where there is
/// no room for it before them.
class FollowLinePlace extends InheritedWidget {
  const FollowLinePlace({super.key, required this.last, required super.child});

  final bool last;

  static bool lastOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<FollowLinePlace>()?.last ??
      false;

  @override
  bool updateShouldNotify(FollowLinePlace old) => last != old.last;
}

/// Marks the follow line in the layout, to be measured.
class _FollowLineBox extends SingleChildRenderObjectWidget {
  const _FollowLineBox({
    required this.stacked,
    required this.counted,
    required super.child,
  });

  final bool stacked;
  final bool counted;

  @override
  RenderFollowLineBox createRenderObject(BuildContext context) =>
      RenderFollowLineBox(stacked, counted);

  @override
  void updateRenderObject(
    BuildContext context,
    RenderFollowLineBox renderObject,
  ) {
    renderObject
      ..stacked = stacked
      ..counted = counted;
  }
}

class RenderFollowLineBox extends RenderProxyBox {
  RenderFollowLineBox(this.stacked, this.counted);

  /// The line is above or below the numbers, where its place is above them.
  bool stacked;

  /// Its height is part of the measured first row.
  bool counted;
}

/// The follow line under [root]; null when there is none.
RenderFollowLineBox? findFollowLineBox(RenderObject root) {
  RenderFollowLineBox? found;
  void find(RenderObject o) {
    if (found != null) return;
    if (o is RenderFollowLineBox) {
      found = o;
    } else {
      o.visitChildren(find);
    }
  }

  root.visitChildren(find);
  return found;
}

Widget _wrap(List<Widget> cells, DhruvaSizes sizes) => Wrap(
  alignment: WrapAlignment.spaceEvenly,
  spacing: sizes.instrumentSpacing,
  runSpacing: sizes.gapSmall / 2,
  children: cells,
);

/// The cells in equal columns, as many as hold the widest label and number,
/// up to three: a figure is never cut. The position goes on a row of its own
/// where a column can't hold it. The cells are one [Wrap]'s children: the
/// safety strips measure the first row from it.
class _Columns extends StatelessWidget {
  const _Columns({required this.cells, this.position});

  final List<_Cell> cells;
  final _PositionCell? position;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return LayoutBuilder(
      builder: (context, box) {
        // Measured with fixed widest samples as well as the values, so the
        // columns don't move as the digits change.
        final measure = _Measure(context);
        var widest = 0.0;
        for (final c in cells) {
          widest = math.max(widest, c.width(measure, sizes));
        }
        var n = ((box.maxWidth + sizes.gapSmall) / (widest + sizes.gapSmall))
            .floor()
            .clamp(1, InstrumentStrip._mostColumns);
        double widthOf(int n) =>
            ((box.maxWidth - (n - 1) * sizes.gapSmall) / n).floorToDouble();
        // Large text: rather than stack every cell, SOG over COG, the
        // numbers give up some of the text scale and stand two across. Never
        // under their own size.
        if (n == 1 &&
            cells.every((c) => c.leastWidth(measure, sizes) <= widthOf(2))) {
          n = 2;
        }
        final column = widthOf(n);
        final pos = position;
        // With one column, that column is a row of its own too.
        final ownRow =
            pos != null && (n == 1 || pos.width(measure, sizes) > column);
        return SizedBox(
          width: box.maxWidth,
          child: Wrap(
            spacing: sizes.gapSmall,
            runSpacing: sizes.gapSmall / 2,
            children: [
              for (final c in cells)
                SizedBox(
                  width: column,
                  // Large text in a narrow window: a number wider than its
                  // column is scaled down to it.
                  child: MergeSemantics(child: c.fitted(widest > column)),
                ),
              if (pos != null)
                SizedBox(
                  width: ownRow ? box.maxWidth : column,
                  child: ownRow
                      ? pos.onOneLine(
                          pos.lineWidth(measure, sizes) <= box.maxWidth,
                        )
                      : pos,
                ),
            ],
          ),
        );
      },
    );
  }
}

/// How wide a text is drawn here: the ambient style, text scale and bold.
class _Measure {
  _Measure(this.context)
    : _base = DefaultTextStyle.of(context).style,
      _scaler = MediaQuery.textScalerOf(context),
      _direction = Directionality.of(context),
      _bold = MediaQuery.boldTextOf(context);

  _Measure._(this.context, this._base, this._direction, this._bold)
    : _scaler = TextScaler.noScaling;

  /// The same at 100 % text.
  _Measure get unscaled => _Measure._(context, _base, _direction, _bold);

  final BuildContext context;
  final TextStyle _base;
  final TextScaler _scaler;
  final TextDirection _direction;
  final bool _bold;

  double call(String text, TextStyle? style) {
    var merged = _base.merge(style);
    if (_bold) merged = merged.copyWith(fontWeight: FontWeight.bold);
    final painter = TextPainter(
      text: TextSpan(text: text, style: merged),
      textScaler: _scaler,
      textDirection: _direction,
      maxLines: 1,
    )..layout();
    final width = painter.width;
    painter.dispose();
    return width.ceilToDouble();
  }

  double widest(Iterable<String> texts, TextStyle? style) =>
      texts.fold(0, (w, t) => math.max(w, this(t, style)));
}

/// The strip folded away: a thin bar that opens it again, saying so while
/// a route is followed, since its numbers are then hidden.
class _FoldedBar extends StatelessWidget {
  const _FoldedBar({required this.following, required this.onTap});

  final bool following;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return Tooltip(
      message: 'Show instruments',
      child: InkWell(
        key: const Key('instrumentsFolded'),
        onTap: onTap,
        child: ConstrainedBox(
          constraints: BoxConstraints(minHeight: sizes.button),
          child: Row(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              const Icon(Icons.expand_less),
              if (following) ...[
                SizedBox(width: sizes.gapSmall),
                Text(
                  'Following route',
                  style: theme.textTheme.titleMedium?.copyWith(
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

class _Cell extends StatelessWidget {
  const _Cell({
    required this.label,
    required this.value,
    this.unit,
    this.valueKey,
    this.extraValue,
    this.extraKey,
    this.labelSample,
    this.samples = const [],
    this.unitSamples = const [],
    this.shrink = false,
  });

  final String label;
  final String value;
  final String? unit;
  final Key? valueKey;

  /// A second numeral under the first (the magnetic bearing).
  final String? extraValue;
  final Key? extraKey;

  /// The widest the label, the numbers and the unit usually are, for the
  /// columns' width.
  final String? labelSample;
  final List<String> samples;
  final List<String> unitSamples;

  /// Scale the number down to the cell if it is wider.
  final bool shrink;

  _Cell fitted(bool shrink) => _Cell(
    label: label,
    value: value,
    unit: unit,
    valueKey: valueKey,
    extraValue: extraValue,
    extraKey: extraKey,
    shrink: shrink,
  );

  static TextStyle _small(Color color, DhruvaSizes sizes) => TextStyle(
    color: color,
    fontSize: sizes.instrumentLabel,
    fontWeight: FontWeight.w600,
  );

  static TextStyle _big(Color color, DhruvaSizes sizes) => TextStyle(
    color: color,
    fontSize: sizes.numeral,
    fontWeight: FontWeight.bold,
    fontFeatures: const [FontFeature.tabularFigures()],
  );

  /// The narrowest the cell may be: the numbers at their own size, whatever
  /// the text scale, and the label wrapped between its words.
  double leastWidth(_Measure measure, DhruvaSizes sizes) => math.max(
    width(measure.unscaled, sizes, labels: false),
    measure.widest([
      ...label.split(' '),
      ...?labelSample?.split(' '),
    ], _small(const Color(0xFF000000), sizes)),
  );

  /// The width this cell needs, whole.
  double width(_Measure measure, DhruvaSizes sizes, {bool labels = true}) {
    const any = Color(0xFF000000);
    final small = _small(any, sizes);
    final big = _big(any, sizes);
    final units = [?unit, ...unitSamples];
    final number =
        measure.widest([value, ...samples], big) +
        (units.isEmpty ? 0 : sizes.gapSmall / 2 + measure.widest(units, small));
    final extra = extraValue;
    return [
      if (labels) measure.widest([label, ?labelSample], small),
      number,
      if (extra != null) measure(extra, big),
    ].reduce(math.max);
  }

  @override
  Widget build(BuildContext context) {
    final color = Theme.of(context).colorScheme.onSurface;
    final sizes = DhruvaSizes.of(context);
    final small = _small(color, sizes);
    Widget fit(Widget child) => shrink
        ? FittedBox(
            fit: BoxFit.scaleDown,
            alignment: Alignment.centerLeft,
            child: child,
          )
        : child;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(label, style: small),
        fit(
          Row(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.baseline,
            textBaseline: TextBaseline.alphabetic,
            children: [
              Text(value, key: valueKey, style: _big(color, sizes)),
              if (unit != null) ...[
                SizedBox(width: sizes.gapSmall / 2),
                Text(unit!, style: small),
              ],
            ],
          ),
        ),
        if (extraValue != null)
          fit(Text(extraValue!, key: extraKey, style: _big(color, sizes))),
      ],
    );
  }
}

/// The boat's position as a cell; tap for the position panel. An [old] one
/// says when it was, and is quieter.
class _PositionCell extends StatelessWidget {
  const _PositionCell({
    required this.fix,
    required this.old,
    this.onTap,
    this.oneLine = false,
  });

  final PositionFixDto fix;
  final bool old;
  final VoidCallback? onTap;

  /// Latitude and longitude side by side, on a row of its own.
  final bool oneLine;

  _PositionCell onOneLine(bool oneLine) =>
      _PositionCell(fix: fix, old: old, onTap: onTap, oneLine: oneLine);

  String get _label => old ? 'LAST POS ${formatFixTime(fix.timeMs)}' : 'POS';

  static TextStyle? _place(ThemeData theme, Color? color, bool bold) =>
      theme.textTheme.titleMedium?.copyWith(
        color: color,
        fontWeight: bold ? FontWeight.bold : FontWeight.normal,
      );

  /// The column it needs, latitude over longitude. The label may wrap, but
  /// not inside "LAST POS". Measured bold, and with the widest hemispheres,
  /// so it doesn't move in and out of its column.
  double width(_Measure measure, DhruvaSizes sizes) {
    final context = measure.context;
    final place = _place(Theme.of(context), null, true);
    return [
      measure(
        old ? 'LAST POS' : 'POS',
        TextStyle(fontSize: sizes.instrumentLabel, fontWeight: FontWeight.w600),
      ),
      measure.widest([
        formatLat(fix.pos.lat),
        formatLon(fix.pos.lon),
        formatLon(-188.888),
      ], place),
      sizes.button,
    ].reduce(math.max);
  }

  /// The width of latitude and longitude on one line.
  double lineWidth(_Measure measure, DhruvaSizes sizes) {
    final place = _place(Theme.of(measure.context), null, true);
    return measure(formatLat(fix.pos.lat), place) +
        sizes.gap +
        measure(formatLon(fix.pos.lon), place);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final color = old
        ? theme.extension<DhruvaColors>()!.stale
        : theme.colorScheme.onSurface;
    final place = _place(theme, color, !old);
    final lat = Text(formatLat(fix.pos.lat), style: place);
    final lon = Text(formatLon(fix.pos.lon), style: place);
    return InkWell(
      key: const Key('positionCell'),
      onTap: onTap,
      child: ConstrainedBox(
        constraints: BoxConstraints(
          minHeight: sizes.button,
          minWidth: sizes.button,
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              _label,
              style: TextStyle(
                color: color,
                fontSize: sizes.instrumentLabel,
                fontWeight: FontWeight.w600,
              ),
            ),
            if (oneLine)
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  lat,
                  SizedBox(width: sizes.gap),
                  lon,
                ],
              )
            else ...[
              lat,
              lon,
            ],
          ],
        ),
      ),
    );
  }
}

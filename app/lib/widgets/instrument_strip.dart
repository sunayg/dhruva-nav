// SPDX-License-Identifier: GPL-3.0-or-later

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
  });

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
    final cells = <Widget>[
      _Cell(
        label: 'SOG',
        value: sog(sogKn),
        unit: 'kn',
        valueKey: const Key('sogValue'),
      ),
      _bearingCell(
        sizes,
        'COG',
        'cog',
        cogDeg,
        cogDeg == null ? null : cogMagDeg,
      ),
      if (following) ...[
        _Cell(
          label: 'DTW',
          value: old ? _noDistance : distance(f.dtwNm),
          unit: 'nm',
        ),
        _bearingCell(
          sizes,
          'BTW',
          'btw',
          old ? null : f.btwDeg,
          old ? null : f.btwMagDeg,
        ),
        _Cell(
          label: 'XTE',
          value: old ? _noDistance : distance(f.xteNm.abs()),
          unit: old ? 'nm' : (f.xteNm >= 0 ? 'nm R' : 'nm L'),
        ),
      ],
      // Last, so SOG and COG make the first row when the screen is narrow
      // (the safety strips keep that row in view, see `firstRowCells`).
      if (fix != null) _PositionCell(fix: fix!, old: old, onTap: onPositionTap),
    ];
    final note = bearings == BearingMode.trueOnly
        ? null
        : _note(variation ?? f?.var_);
    final body = sizes.isCompact
        ? Row(
            children: [
              Expanded(child: _wrap(cells, sizes)),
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
        : _wrap(cells, sizes);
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
      final boxed = Container(
        width: beside ? sizes.followLineWidth : null,
        padding: EdgeInsets.symmetric(
          horizontal: sizes.gap,
          vertical: sizes.instrumentPadV,
        ),
        decoration: BoxDecoration(
          border: beside
              ? Border(right: rule)
              : short || FollowLinePlace.lastOf(context)
              ? Border(top: rule)
              : Border(bottom: rule),
        ),
        child: line,
      );
      final after = short || FollowLinePlace.lastOf(context);
      final folded = sizes.isCompact && this.folded;
      final marked = _FollowLineBox(
        stacked: !beside && (folded || !short),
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
  Widget _bearingCell(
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
        valueKey: valueKey,
      ),
      BearingMode.magnetic => _Cell(
        label: '$name °M',
        value: m,
        valueKey: valueKey,
      ),
      BearingMode.both when sizes.isCompact => _Cell(
        label: '$name °T · $m°M',
        value: t,
        valueKey: valueKey,
      ),
      BearingMode.both => _Cell(
        label: name,
        value: '$t°T',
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
  });

  final String label;
  final String value;
  final String? unit;
  final Key? valueKey;

  /// A second numeral under the first (the magnetic bearing).
  final String? extraValue;
  final Key? extraKey;

  @override
  Widget build(BuildContext context) {
    final color = Theme.of(context).colorScheme.onSurface;
    final sizes = DhruvaSizes.of(context);
    final small = TextStyle(
      color: color,
      fontSize: sizes.instrumentLabel,
      fontWeight: FontWeight.w600,
    );
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(label, style: small),
        Row(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.baseline,
          textBaseline: TextBaseline.alphabetic,
          children: [
            Text(
              value,
              key: valueKey,
              style: TextStyle(
                color: color,
                fontSize: sizes.numeral,
                fontWeight: FontWeight.bold,
                fontFeatures: const [FontFeature.tabularFigures()],
              ),
            ),
            if (unit != null) ...[
              SizedBox(width: sizes.gapSmall / 2),
              Text(unit!, style: small),
            ],
          ],
        ),
        if (extraValue != null)
          Text(
            extraValue!,
            key: extraKey,
            style: TextStyle(
              color: color,
              fontSize: sizes.numeral,
              fontWeight: FontWeight.bold,
              fontFeatures: const [FontFeature.tabularFigures()],
            ),
          ),
      ],
    );
  }
}

/// The boat's position as a cell; tap for the position panel. An [old] one
/// says when it was, and is quieter.
class _PositionCell extends StatelessWidget {
  const _PositionCell({required this.fix, required this.old, this.onTap});

  final PositionFixDto fix;
  final bool old;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final color = old
        ? theme.extension<DhruvaColors>()!.stale
        : theme.colorScheme.onSurface;
    final place = theme.textTheme.titleMedium?.copyWith(
      color: color,
      fontWeight: old ? FontWeight.normal : FontWeight.bold,
    );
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
              old ? 'LAST POS ${formatFixTime(fix.timeMs)}' : 'POS',
              style: TextStyle(
                color: color,
                fontSize: sizes.instrumentLabel,
                fontWeight: FontWeight.w600,
              ),
            ),
            Text(formatLat(fix.pos.lat), style: place),
            Text(formatLon(fix.pos.lon), style: place),
          ],
        ),
      ),
    );
  }
}

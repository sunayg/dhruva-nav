// SPDX-License-Identifier: GPL-3.0-or-later

/// One widget for each kind of panel node. A plugin sends no sizes, colours,
/// fonts or images: every widget here reads [DhruvaSizes] and [DhruvaColors].
/// Everything a plugin sends is plain text (never markup or a link), and a
/// button only tells the engine it was pressed.
library;

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/ui_prefs.dart';
import '../tides/tide_layer.dart' show formatHeight;
import '../theme.dart';
import '../widgets/choice_menu.dart';
import '../widgets/picker_with_mob.dart';
import '../widgets/bearing_text.dart';
import '../widgets/position_text.dart';
import 'area_pick.dart';
import 'view_area.dart';
import 'off_frame.dart';
import 'panel_rows.dart';
import 'panel_units.dart';
import 'place_pick.dart' show PickPlace;
import 'plugin_widgets.dart' show PluginSwitchRow;

/// What the node widgets of one panel need from the panel.
class PanelContext {
  const PanelContext({
    required this.act,
    required this.cancelJob,
    required this.bearings,
    required this.magnetic,
    this.pickPlace,
    this.pickArea,
    this.areaFromView = false,
    this.units = const PanelUnits(),
    this.live,
    this.plugin = '',
  });

  /// A person acted on the node with this id.
  final void Function(String node, UiActionDto action) act;
  final void Function(int job) cancelJob;
  final BearingMode bearings;

  /// The magnetic bearing of a true one at the boat, from the engine (null
  /// when it cannot say).
  final double? Function(double trueDeg) magnetic;

  /// Picks a place on the chart for a position field; none: the field is
  /// not settable here.
  final PickPlace? pickPlace;

  /// Draws a box on the chart, starting from the given one (none: the chart
  /// picks); null when the chart cannot be drawn on here.
  final Future<GeoBoxDto?> Function(GeoBoxDto? initial)? pickArea;

  /// The chart is picking the area of an item that asks for it
  /// ([isViewArea]): that item shows no buttons of its own.
  final bool areaFromView;

  /// The user's height unit and time zone.
  final PanelUnits units;

  /// Ages and values here; [plugin] says whose panel this is.
  final LiveValues? live;
  final String plugin;

  CellContext get cells => CellContext(
    units: units,
    bearings: bearings,
    magnetic: magnetic,
    live: live,
    plugin: plugin,
  );
}

const _knPerMs = 3600 / 1852;

/// "30° starboard", "30° port", "0° ahead", "180° astern". An angle from the
/// boat's heading, turning to starboard (clockwise); never converted.
String relativeAngleText(double deg) {
  var a = (deg % 360 + 360) % 360;
  a = a.roundToDouble() % 360;
  if (a == 0) return '0° ahead';
  if (a == 180) return '180° astern';
  return a < 180 ? '${a.round()}° starboard' : '${(360 - a).round()}° port';
}

String _minutesText(double minutes) {
  final total = minutes.round();
  final h = total ~/ 60, m = total % 60;
  if (h == 0) return '$m min';
  return m == 0 ? '$h h' : '$h h $m min';
}

/// A number in the user's units.
String formatQuantity(
  QuantityDto? q,
  double? v, {
  BearingMode bearings = BearingMode.trueOnly,
  double? Function(double trueDeg)? magnetic,
  PanelUnits units = const PanelUnits(),
}) {
  if (v == null || !v.isFinite) return '—';
  switch (q) {
    case null:
      return v == v.roundToDouble() ? '${v.round()}' : v.toStringAsFixed(2);
    case QuantityDto.distanceNm:
      return '${v.toStringAsFixed(1)} nm';
    case QuantityDto.speedKn:
      return '${v.toStringAsFixed(1)} kn';
    case QuantityDto.bearingDegTrue:
      final m = bearings == BearingMode.trueOnly ? null : magnetic?.call(v);
      return bearingLabel(v, m, bearings);
    case QuantityDto.depthM:
      return '${v.toStringAsFixed(1)} m';
    case QuantityDto.pressureHpa:
      return '${v.round()} hPa';
    case QuantityDto.temperatureC:
      return '${v.toStringAsFixed(1)} °C';
    case QuantityDto.durationH:
      return _minutesText(v * 60);
    case QuantityDto.count:
      return v == v.roundToDouble() ? '${v.round()}' : v.toStringAsFixed(1);
    case QuantityDto.angleRelDeg:
      return relativeAngleText(v);
    case QuantityDto.heightM:
      return formatHeight(v, units.height);
    case QuantityDto.rainMmH:
      return '${v.toStringAsFixed(1)} mm/h';
    case QuantityDto.percent:
      return '${v.round()} %';
    case QuantityDto.speedMps:
      return '${(v * _knPerMs).toStringAsFixed(1)} kn';
    case QuantityDto.timeUtc:
      return units.timeOfDayOf(v);
    case QuantityDto.durationMin:
      return _minutesText(v);
    case QuantityDto.volumeL:
      return '${v.toStringAsFixed(1)} L';
    case QuantityDto.flowLh:
      return '${v.toStringAsFixed(1)} L/h';
  }
}

/// Has the plugin put this display hint on [n]?
bool hasHint(UiNodeDto n, String name, String value) =>
    n.hints.any((h) => h.name == name && h.value == value);

/// Builds the widget of [n] and, for a layout kind, of its children. Used
/// for what sits inside a row; the panel itself lays columns and sections
/// out as a lazy list. [off]: something around it is greyed out, so it is
/// too; the reason is shown there, once.
Widget buildPanelNode(UiNodeDto n, PanelContext c, {bool off = false}) {
  final isOff = off || n.off != null;
  if (_isInput(n.kind)) {
    final control = _inputNode(n, c, enabled: !isOff);
    if (!isOff) return control;
    return OffFrame(reason: off ? '' : n.off!, child: control);
  }
  final key = Key('panelNode_${n.id}');
  // Said once, where the greyed-out part starts.
  final reason = off || n.off == null || n.off!.isEmpty ? null : n.off;
  switch (n.kind) {
    case UiKindDto.column:
      return Column(
        key: key,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (reason != null) OffReason(reason),
          for (final k in n.children) buildPanelNode(k, c, off: isOff),
        ],
      );
    case UiKindDto.row:
      final row = _RowNode(key: key, node: n, ctx: c, off: isOff);
      if (reason == null) return row;
      return Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [row, OffReason(reason)],
      );
    case UiKindDto.section:
      return Column(
        key: key,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SectionHeading(n.label ?? ''),
          if (reason != null) OffReason(reason),
          for (final k in n.children) buildPanelNode(k, c, off: isOff),
        ],
      );
    case UiKindDto.divider:
      return const _DividerNode();
    case UiKindDto.text:
      return _TextNode(key: key, node: n);
    case UiKindDto.value:
      return _ValueNode(key: key, node: n, ctx: c);
    case UiKindDto.facts:
      return _FactsNode(key: key, node: n);
    case UiKindDto.table:
      return _TableNode(key: key, node: n);
    case UiKindDto.chart:
    case UiKindDto.dataChart:
      return _ChartNode(key: key, node: n, ctx: c);
    case UiKindDto.dataTable:
      return _DataTableNode(key: key, node: n, ctx: c);
    case UiKindDto.progress:
      return _ProgressNode(key: key, node: n, ctx: c);
    case UiKindDto.status:
      return _StatusNode(key: key, node: n);
    case UiKindDto.rows:
      return PanelRows(
        key: key,
        node: n,
        ctx: c.cells,
        onPick: off || n.off != null
            ? null
            : (id) => c.act(
                n.id,
                UiActionDto(kind: UiActionKind.pickRow, text: id),
              ),
      );
    case UiKindDto.toggle:
    case UiKindDto.choice:
    case UiKindDto.number:
    case UiKindDto.textField:
    case UiKindDto.dateTime:
    case UiKindDto.position:
    case UiKindDto.area:
    case UiKindDto.file:
    case UiKindDto.button:
      throw StateError('an input: see _inputNode');
  }
}

/// Whether a person acts on this kind. Progress is not here: a plugin can
/// never take a job's Cancel away.
bool _isInput(UiKindDto k) => switch (k) {
  UiKindDto.toggle ||
  UiKindDto.choice ||
  UiKindDto.number ||
  UiKindDto.textField ||
  UiKindDto.dateTime ||
  UiKindDto.position ||
  UiKindDto.area ||
  UiKindDto.file ||
  UiKindDto.button => true,
  _ => false,
};

Widget _inputNode(UiNodeDto n, PanelContext c, {required bool enabled}) {
  final key = Key('panelNode_${n.id}');
  switch (n.kind) {
    case UiKindDto.area:
      if (c.areaFromView && isViewArea(n)) {
        return _ViewAreaNode(key: key, node: n);
      }
      return AreaNode(
        key: key,
        id: n.id,
        label: n.label ?? '',
        area: n.area,
        enabled: enabled,
        pick: c.pickArea,
        set: (box) =>
            c.act(n.id, UiActionDto(kind: UiActionKind.setArea, area: box)),
      );
    case UiKindDto.toggle:
      return _ToggleNode(key: key, node: n, ctx: c, enabled: enabled);
    case UiKindDto.choice:
      return _ChoiceNode(key: key, node: n, ctx: c, enabled: enabled);
    case UiKindDto.number:
      return _NumberNode(key: key, node: n, ctx: c, enabled: enabled);
    case UiKindDto.textField:
      return _TextFieldNode(key: key, node: n, ctx: c, enabled: enabled);
    case UiKindDto.dateTime:
      return _DateTimeNode(key: key, node: n, ctx: c, enabled: enabled);
    case UiKindDto.position:
      return _PositionNode(key: key, node: n, ctx: c, enabled: enabled);
    case UiKindDto.file:
      return _FileNode(key: key, node: n, ctx: c, enabled: enabled);
    case UiKindDto.button:
      return _ButtonNode(key: key, node: n, ctx: c, enabled: enabled);
    default:
      throw StateError('not an input: ${n.kind}');
  }
}

/// The title of a section.
class SectionHeading extends StatelessWidget {
  const SectionHeading(this.text, {super.key});
  final String text;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return Padding(
      padding: EdgeInsets.only(top: sizes.gap, bottom: sizes.gapSmall),
      child: Text(
        text,
        style: Theme.of(context).textTheme.titleMedium
            ?.copyWith(fontWeight: FontWeight.w800),
      ),
    );
  }
}

Widget _pad(BuildContext context, Widget child) => Padding(
  padding: EdgeInsets.symmetric(vertical: DhruvaSizes.of(context).gapSmall),
  child: child,
);

class _DividerNode extends StatelessWidget {
  const _DividerNode();

  @override
  Widget build(BuildContext context) => _pad(context, const Divider(height: 1));
}

class _RowNode extends StatelessWidget {
  const _RowNode({
    super.key,
    required this.node,
    required this.ctx,
    required this.off,
  });
  final UiNodeDto node;
  final PanelContext ctx;
  final bool off;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return _pad(
      context,
      Wrap(
        spacing: sizes.gap,
        runSpacing: sizes.gapSmall,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          for (final k in node.children) buildPanelNode(k, ctx, off: off),
        ],
      ),
    );
  }
}

class _TextNode extends StatelessWidget {
  const _TextNode({super.key, required this.node});
  final UiNodeDto node;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final colors = theme.extension<DhruvaColors>()!;
    final style = switch (node.textStyle ?? TextStyleDto.body) {
      TextStyleDto.body => sizes.rowDetail(theme.textTheme),
      TextStyleDto.caption => theme.textTheme.bodySmall,
      TextStyleDto.heading => theme.textTheme.titleLarge?.copyWith(
        fontWeight: FontWeight.w800,
      ),
      TextStyleDto.warning =>
        sizes
            .rowDetail(theme.textTheme)
            ?.copyWith(color: colors.warning, fontWeight: FontWeight.w700),
    };
    // Text only: what the plugin sent is never read as markup.
    return _pad(context, Text(node.text ?? '', style: style));
  }
}

class _ValueNode extends StatelessWidget {
  const _ValueNode({super.key, required this.node, required this.ctx});
  final UiNodeDto node;
  final PanelContext ctx;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return _pad(
      context,
      Row(
        crossAxisAlignment: CrossAxisAlignment.baseline,
        textBaseline: TextBaseline.alphabetic,
        children: [
          Expanded(
            child: Text(
              node.label ?? '',
              style: sizes.rowDetail(theme.textTheme),
            ),
          ),
          SizedBox(width: sizes.gap),
          Text(
            formatQuantity(
              node.quantity,
              node.number,
              bearings: ctx.bearings,
              magnetic: ctx.magnetic,
              units: ctx.units,
            ),
            style: theme.textTheme.titleLarge?.copyWith(
              fontWeight: FontWeight.w800,
            ),
          ),
        ],
      ),
    );
  }
}

class _FactsNode extends StatelessWidget {
  const _FactsNode({super.key, required this.node});
  final UiNodeDto node;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final style = sizes.rowDetail(theme.textTheme);
    return _pad(
      context,
      Column(
        children: [
          for (final f in node.facts)
            Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.gapSmall / 2),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(child: Text(f.label, style: style)),
                  SizedBox(width: sizes.gap),
                  Flexible(
                    child: Text(
                      f.value,
                      textAlign: TextAlign.end,
                      style: style?.copyWith(fontWeight: FontWeight.w700),
                    ),
                  ),
                ],
              ),
            ),
        ],
      ),
    );
  }
}

class _TableNode extends StatelessWidget {
  const _TableNode({super.key, required this.node});
  final UiNodeDto node;

  @override
  Widget build(BuildContext context) =>
      _TextTable(columns: node.columns, rows: node.rows);
}

/// A table of typed cells: every cell is written in the user's units,
/// position format and time zone.
class _DataTableNode extends StatelessWidget {
  const _DataTableNode({super.key, required this.node, required this.ctx});
  final UiNodeDto node;
  final PanelContext ctx;

  @override
  Widget build(BuildContext context) {
    // Only what can be shown is formatted.
    final cells = ctx.cells;
    final rows = [
      for (final r in node.cells.take(_TextTable.maxRows))
        [for (final c in r) cells.text(c)],
    ];
    final caption = hereCaption(
      cells,
      node.cells.take(_TextTable.maxRows).expand((r) => r),
    );
    final table = _TextTable(
      columns: node.columns,
      rows: rows,
      total: node.cells.length,
    );
    if (caption == null) return table;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        table,
        Text(caption, style: Theme.of(context).textTheme.bodySmall),
      ],
    );
  }
}

/// The columns and rows of a table as text, 500 rows at most; the rest is
/// counted.
class _TextTable extends StatelessWidget {
  const _TextTable({required this.columns, required this.rows, int? total})
    : total = total ?? 0;
  final List<String> columns;
  final List<List<String>> rows;

  /// How many rows the plugin sent (0: as many as [rows]).
  final int total;

  /// A table shows this many rows; the rest is counted.
  static const maxRows = 500;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final style = sizes.rowDetail(theme.textTheme);
    final colWidth = sizes.tile * 2;
    final shown = rows.take(maxRows).toList();
    final all = math.max(total, rows.length);
    Widget cell(String t, {bool bold = false}) => SizedBox(
      width: colWidth,
      child: Padding(
        padding: EdgeInsets.symmetric(
          horizontal: sizes.gapSmall,
          vertical: sizes.gapSmall / 2,
        ),
        child: Text(
          t,
          style: bold ? style?.copyWith(fontWeight: FontWeight.w800) : style,
        ),
      ),
    );
    return _pad(
      context,
      Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(children: [for (final c in columns) cell(c, bold: true)]),
                const Divider(height: 1),
                for (final r in shown)
                  Row(children: [for (final c in r) cell(c)]),
              ],
            ),
          ),
          if (all > maxRows) Text('${all - maxRows} more rows', style: style),
        ],
      ),
    );
  }
}

class _ChartNode extends StatelessWidget {
  const _ChartNode({super.key, required this.node, required this.ctx});
  final UiNodeDto node;
  final PanelContext ctx;

  static String _axis(UiAxisDto a, double v, PanelUnits units) {
    if (a == UiAxisDto.distanceNm) return '${v.toStringAsFixed(1)} nm';
    // A time axis is UTC milliseconds since 1970 (the WIT says so): every
    // value is a time, none is guessed from its size.
    return units.timeOfDayOf(v);
  }

  @override
  Widget build(BuildContext context) {
    final chart = node.chart;
    if (chart == null) return const SizedBox.shrink();
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final colors = theme.extension<DhruvaColors>()!;
    final palette = [
      colors.tideCurve,
      colors.tideMarker,
      colors.currentMarker,
      colors.warning,
    ];
    var minX = double.infinity, maxX = -double.infinity;
    var minY = double.infinity, maxY = -double.infinity;
    for (final s in chart.series) {
      for (final p in s.points) {
        if (p.x.isFinite) {
          minX = math.min(minX, p.x);
          maxX = math.max(maxX, p.x);
        }
        if (p.y.isFinite) {
          minY = math.min(minY, p.y);
          maxY = math.max(maxY, p.y);
        }
      }
    }
    final style = theme.textTheme.bodySmall;
    // A data chart says what its y axis is: the top and the bottom of the
    // range, in the user's units.
    final yq = chart.y;
    final showY =
        node.kind == UiKindDto.dataChart && yq != null && minY.isFinite;
    String yText(double v) => formatQuantity(
      yq,
      v,
      bearings: ctx.bearings,
      magnetic: ctx.magnetic,
      units: ctx.units,
    );
    final plot = SizedBox(
      height: sizes.tile * 3,
      width: double.infinity,
      child: CustomPaint(
        painter: _ChartPainter(
          chart: chart,
          colours: palette,
          axis: theme.colorScheme.onSurface,
          line: sizes.outlineWidth,
        ),
      ),
    );
    return _pad(
      context,
      Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (showY)
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                SizedBox(
                  height: sizes.tile * 3,
                  width: sizes.tile * 1.5,
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.spaceBetween,
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        yText(maxY),
                        key: Key('chartYMax_${node.id}'),
                        style: style,
                      ),
                      Text(
                        yText(minY),
                        key: Key('chartYMin_${node.id}'),
                        style: style,
                      ),
                    ],
                  ),
                ),
                Expanded(child: plot),
              ],
            )
          else
            plot,
          if (minX.isFinite)
            Padding(
              padding: EdgeInsets.only(left: showY ? sizes.tile * 1.5 : 0),
              child: Row(
                mainAxisAlignment: MainAxisAlignment.spaceBetween,
                children: [
                  Text(_axis(chart.x, minX, ctx.units), style: style),
                  Text(_axis(chart.x, maxX, ctx.units), style: style),
                ],
              ),
            ),
          Wrap(
            spacing: sizes.gap,
            children: [
              for (var i = 0; i < chart.series.length; i++)
                Text(
                  chart.series[i].name,
                  style: style?.copyWith(
                    color: palette[i % palette.length],
                    fontWeight: FontWeight.w700,
                  ),
                ),
            ],
          ),
        ],
      ),
    );
  }
}

class _ChartPainter extends CustomPainter {
  _ChartPainter({
    required this.chart,
    required this.colours,
    required this.axis,
    required this.line,
  });

  final UiChartDto chart;
  final List<Color> colours;
  final Color axis;
  final double line;

  @override
  void paint(Canvas canvas, Size size) {
    var minX = double.infinity, maxX = -double.infinity;
    var minY = double.infinity, maxY = -double.infinity;
    for (final s in chart.series) {
      for (final p in s.points) {
        if (!p.x.isFinite || !p.y.isFinite) continue;
        minX = math.min(minX, p.x);
        maxX = math.max(maxX, p.x);
        minY = math.min(minY, p.y);
        maxY = math.max(maxY, p.y);
      }
    }
    final base = Paint()
      ..color = axis
      ..strokeWidth = 1;
    canvas.drawLine(
      Offset(0, size.height),
      Offset(size.width, size.height),
      base,
    );
    canvas.drawLine(Offset.zero, Offset(0, size.height), base);
    if (!minX.isFinite) return;
    final w = maxX - minX == 0 ? 1.0 : maxX - minX;
    final h = maxY - minY == 0 ? 1.0 : maxY - minY;
    Offset at(UiPointDto p) => Offset(
      (p.x - minX) / w * (size.width - 2) + 1,
      size.height - 2 - (p.y - minY) / h * (size.height - 4),
    );
    for (var i = 0; i < chart.series.length; i++) {
      final pts = [
        for (final p in chart.series[i].points)
          if (p.x.isFinite && p.y.isFinite) at(p),
      ];
      final paint = Paint()
        ..color = colours[i % colours.length]
        ..strokeWidth = line
        ..style = PaintingStyle.stroke;
      if (chart.kind == UiChartKindDto.bar) {
        final bar = Paint()..color = colours[i % colours.length];
        final bw = math.max(2.0, size.width / math.max(pts.length, 1) * 0.6);
        for (final p in pts) {
          canvas.drawRect(
            Rect.fromLTRB(p.dx - bw / 2, p.dy, p.dx + bw / 2, size.height),
            bar,
          );
        }
      } else if (pts.length > 1) {
        final path = Path()..moveTo(pts.first.dx, pts.first.dy);
        for (final p in pts.skip(1)) {
          path.lineTo(p.dx, p.dy);
        }
        canvas.drawPath(path, paint);
      } else if (pts.length == 1) {
        canvas.drawCircle(pts.first, line, Paint()..color = paint.color);
      }
    }
  }

  @override
  bool shouldRepaint(_ChartPainter old) =>
      old.chart != chart || old.axis != axis || old.line != line;
}

class _ProgressNode extends StatelessWidget {
  const _ProgressNode({super.key, required this.node, required this.ctx});
  final UiNodeDto node;
  final PanelContext ctx;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final job = node.job;
    return _pad(
      context,
      Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(node.text ?? '', style: sizes.rowDetail(theme.textTheme)),
          SizedBox(height: sizes.gapSmall),
          Row(
            children: [
              Expanded(
                // No fraction: unknown, so it moves without a value.
                child: LinearProgressIndicator(value: node.fraction),
              ),
              if (job != null) ...[
                SizedBox(width: sizes.gap),
                TextButton(
                  style: TextButton.styleFrom(minimumSize: sizes.rowButton),
                  onPressed: () => ctx.cancelJob(job),
                  child: const Text('Cancel'),
                ),
              ],
            ],
          ),
        ],
      ),
    );
  }
}

class _StatusNode extends StatelessWidget {
  const _StatusNode({super.key, required this.node});
  final UiNodeDto node;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final colors = theme.extension<DhruvaColors>()!;
    final warn = node.level == PluginLevelDto.warning;
    final colour = warn ? colors.warning : theme.colorScheme.onSurface;
    return _pad(
      context,
      Row(
        children: [
          Icon(warn ? Icons.warning_amber : Icons.info_outline, color: colour),
          SizedBox(width: sizes.gap),
          Expanded(
            child: Text(
              node.text ?? '',
              style: sizes
                  .rowDetail(theme.textTheme)
                  ?.copyWith(color: colour, fontWeight: FontWeight.w700),
            ),
          ),
        ],
      ),
    );
  }
}

class _ToggleNode extends StatelessWidget {
  const _ToggleNode({
    super.key,
    required this.node,
    required this.ctx,
    required this.enabled,
  });
  final UiNodeDto node;
  final PanelContext ctx;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final on = node.on_ ?? false;
    return PluginSwitchRow(
      switchKey: Key('panelSwitch_${node.id}'),
      title: node.label ?? '',
      value: on,
      onChanged: enabled
          ? (v) => ctx.act(
              node.id,
              UiActionDto(kind: UiActionKind.setBool, on_: v),
            )
          : null,
    );
  }
}

class _ChoiceNode extends StatelessWidget {
  const _ChoiceNode({
    super.key,
    required this.node,
    required this.ctx,
    required this.enabled,
  });
  final UiNodeDto node;
  final PanelContext ctx;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final sel = node.selected;
    final value = sel != null && sel >= 0 && sel < node.options.length
        ? sel
        : null;
    void pick(int i) =>
        ctx.act(node.id, UiActionDto(kind: UiActionKind.setChoice, index: i));
    final label = Text(
      node.label ?? '',
      style: sizes.rowDetail(theme.textTheme),
    );
    if (hasHint(node, 'look', 'chips')) {
      return _pad(
        context,
        Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            label,
            SizedBox(height: sizes.gapSmall),
            _Chips(
              id: node.id,
              options: node.options,
              selected: value,
              onChanged: enabled ? pick : null,
            ),
          ],
        ),
      );
    }
    return _pad(
      context,
      LayoutBuilder(
        builder: (context, box) {
          if (_fitsInARow(context, box.maxWidth)) {
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                label,
                SizedBox(height: sizes.gapSmall),
                _Segments(
                  id: node.id,
                  options: node.options,
                  selected: value,
                  onChanged: enabled ? pick : null,
                ),
              ],
            );
          }
          return Row(
            children: [
              Expanded(child: label),
              SizedBox(width: sizes.gap),
              // The value sits at the row's end, in up to half of it.
              Expanded(
                child: Align(
                  alignment: AlignmentDirectional.centerEnd,
                  child: ChoiceButton(
                    key: Key('panelChoice_${node.id}'),
                    options: node.options,
                    selected: value,
                    onChanged: enabled ? pick : null,
                  ),
                ),
              ),
            ],
          );
        },
      ),
    );
  }

  /// 2 to 5 options whose words each fit on one line of an equal share of
  /// [width], at the text size in use.
  bool _fitsInARow(BuildContext context, double width) {
    final n = node.options.length;
    if (n < 2 || n > 5 || !width.isFinite) return false;
    final sizes = DhruvaSizes.of(context);
    final share = (width - 2) / n;
    if (share < sizes.tapFloor) return false;
    // Room for the tick, whichever is picked.
    final room = share - 3 * sizes.shortGap - _Segments.tick(context);
    final painter = TextPainter(
      textDirection: Directionality.of(context),
      textScaler: MediaQuery.textScalerOf(context),
      maxLines: 1,
    );
    try {
      for (final o in node.options) {
        if (o.contains('\n')) return false;
        painter
          ..text = TextSpan(text: o, style: _Segments.style(context))
          ..layout();
        if (painter.width > room) return false;
      }
    } finally {
      painter.dispose();
    }
    return true;
  }
}

/// A short choice as one row of buttons. The picked one is filled and
/// ticked, so colour is not the only sign.
class _Segments extends StatelessWidget {
  const _Segments({
    required this.id,
    required this.options,
    required this.selected,
    required this.onChanged,
  });

  final String id;
  final List<String> options;
  final int? selected;

  /// Null: the control is off.
  final ValueChanged<int>? onChanged;

  static TextStyle style(BuildContext context) =>
      Theme.of(context).textTheme.titleMedium!
          .copyWith(fontWeight: FontWeight.w700);

  /// As tall as the words beside it.
  static double tick(BuildContext context) =>
      MediaQuery.textScalerOf(context).scale(style(context).fontSize ?? 16);

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final colors = theme.colorScheme;
    final on = onChanged != null;
    // At Night filled red is for MOB only.
    final filled = theme.extension<DhruvaColors>()?.filledButtons ?? true;
    final pickedInk = filled ? colors.onPrimary : colors.primary;
    final radius = BorderRadius.circular(sizes.gapSmall);
    return Material(
      type: MaterialType.transparency,
      shape: RoundedRectangleBorder(
        borderRadius: radius,
        side: BorderSide(color: colors.outline),
      ),
      clipBehavior: Clip.antiAlias,
      child: IntrinsicHeight(
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            for (final (i, o) in options.indexed)
              Expanded(
                child: Semantics(
                  button: true,
                  enabled: on,
                  selected: i == selected,
                  inMutuallyExclusiveGroup: true,
                  child: Ink(
                    decoration: BoxDecoration(
                      color: i == selected && filled
                          ? (on ? colors.primary : theme.disabledColor)
                          : null,
                      border: i == selected && !filled
                          ? Border.all(
                              color: on ? colors.primary : theme.disabledColor,
                              width: sizes.outlineWidth,
                            )
                          : null,
                    ),
                    child: InkWell(
                      key: Key('choiceSegment_${id}_$i'),
                      onTap: on ? () => onChanged!(i) : null,
                      child: ConstrainedBox(
                        constraints: BoxConstraints(minHeight: sizes.button),
                        child: Row(
                          mainAxisAlignment: MainAxisAlignment.center,
                          children: [
                            if (i == selected)
                              Icon(
                                Icons.check,
                                size: tick(context),
                                color: on ? pickedInk : theme.disabledColor,
                              ),
                            if (i == selected) SizedBox(width: sizes.shortGap),
                            Flexible(
                              child: Text(
                                o,
                                maxLines: 1,
                                style: style(context).copyWith(
                                  color: i == selected && on
                                      ? pickedInk
                                      : on
                                      ? colors.onSurface
                                      : theme.disabledColor,
                                ),
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// A choice as chips that wrap, for any number of options. The picked one is
/// filled and ticked, as in [_Segments].
class _Chips extends StatelessWidget {
  const _Chips({
    required this.id,
    required this.options,
    required this.selected,
    required this.onChanged,
  });

  final String id;
  final List<String> options;
  final int? selected;

  /// Null: the control is off.
  final ValueChanged<int>? onChanged;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final colors = theme.colorScheme;
    final on = onChanged != null;
    // At Night filled red is for MOB only.
    final filled = theme.extension<DhruvaColors>()?.filledButtons ?? true;
    final radius = BorderRadius.circular(sizes.gapSmall);
    return Wrap(
      spacing: sizes.gapSmall,
      runSpacing: sizes.gapSmall,
      children: [
        for (final (i, o) in options.indexed)
          MergeSemantics(
            child: Semantics(
              button: true,
              enabled: on,
              selected: i == selected,
              inMutuallyExclusiveGroup: true,
              child: Material(
                type: MaterialType.transparency,
                child: Ink(
                  decoration: BoxDecoration(
                    borderRadius: radius,
                    color: i == selected && filled
                        ? (on ? colors.primary : theme.disabledColor)
                        : null,
                    border: Border.all(
                      color: i == selected && on
                          ? colors.primary
                          : colors.outline,
                      width: i == selected ? sizes.outlineWidth : 1,
                    ),
                  ),
                  child: InkWell(
                    key: Key('choiceChip_${id}_$i'),
                    borderRadius: radius,
                    onTap: on ? () => onChanged!(i) : null,
                    child: ConstrainedBox(
                      constraints: BoxConstraints(
                        minWidth: sizes.tapFloor,
                        minHeight: sizes.smallButton,
                      ),
                      child: Padding(
                        padding: EdgeInsets.symmetric(
                          horizontal: sizes.gap,
                          vertical: sizes.shortGap,
                        ),
                        child: _words(context, i, o, on, filled),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
      ],
    );
  }

  Widget _words(
    BuildContext context,
    int i,
    String text,
    bool on,
    bool filled,
  ) {
    final theme = Theme.of(context);
    final colors = theme.colorScheme;
    final ink = !on
        ? theme.disabledColor
        : i != selected
        ? colors.onSurface
        : filled
        ? colors.onPrimary
        : colors.primary;
    return Row(
      mainAxisSize: MainAxisSize.min,
      mainAxisAlignment: MainAxisAlignment.center,
      children: [
        if (i == selected) ...[
          Icon(Icons.check, size: _Segments.tick(context), color: ink),
          SizedBox(width: DhruvaSizes.of(context).shortGap),
        ],
        Flexible(
          child: Text(
            text,
            style: _Segments.style(context).copyWith(color: ink),
          ),
        ),
      ],
    );
  }
}

/// A field drawn as a row of a list (`look` = `row`): its name, its value,
/// and the whole row picks.
class _FieldRow extends StatelessWidget {
  const _FieldRow({
    required this.tapKey,
    required this.label,
    required this.value,
    required this.onTap,
  });

  final Key tapKey;
  final String label;
  final String value;

  /// Null: nothing to pick, and no arrow.
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return MergeSemantics(
      child: Semantics(
        button: true,
        enabled: onTap != null,
        child: Material(
          type: MaterialType.transparency,
          child: InkWell(
            key: tapKey,
            onTap: onTap,
            child: ConstrainedBox(
              constraints: BoxConstraints(minHeight: sizes.tile),
              child: Padding(
                padding: EdgeInsets.symmetric(vertical: sizes.shortGap),
                child: Row(
                  children: [
                    // One width, so the values of a list line up.
                    SizedBox(
                      width: MediaQuery.textScalerOf(context).scale(sizes.tile),
                      child: Text(label, style: theme.textTheme.bodyMedium),
                    ),
                    SizedBox(width: sizes.gap),
                    Expanded(
                      child: Text(
                        value,
                        style: theme.textTheme.titleMedium?.copyWith(
                          fontWeight: FontWeight.w800,
                        ),
                      ),
                    ),
                    if (onTap != null) const Icon(Icons.chevron_right),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _NumberNode extends StatefulWidget {
  const _NumberNode({
    super.key,
    required this.node,
    required this.ctx,
    required this.enabled,
  });
  final UiNodeDto node;
  final PanelContext ctx;
  final bool enabled;

  @override
  State<_NumberNode> createState() => _NumberNodeState();
}

class _NumberNodeState extends State<_NumberNode> {
  double? _drag;
  late final TextEditingController _text = TextEditingController(
    text: _plain(widget.node.number),
  );
  String? _error;

  static String _plain(double? v) => v == null || !v.isFinite
      ? ''
      : (v == v.roundToDouble() ? '${v.round()}' : '$v');

  @override
  void didUpdateWidget(_NumberNode old) {
    super.didUpdateWidget(old);
    if (old.node.number != widget.node.number) {
      _text.text = _plain(widget.node.number);
      _drag = null;
    }
    // A slide under way when it was greyed out goes nowhere.
    if (!widget.enabled) _drag = null;
  }

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  void _send(double v) => widget.ctx.act(
    widget.node.id,
    UiActionDto(kind: UiActionKind.setNumber, number: v),
  );

  @override
  Widget build(BuildContext context) {
    final n = widget.node;
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final min = n.min ?? 0, max = n.max ?? 1;
    final bad = !(min.isFinite && max.isFinite && max > min);
    final label = Text(n.label ?? '', style: sizes.rowDetail(theme.textTheme));
    String show(double v) => formatQuantity(
      n.quantity,
      v,
      bearings: widget.ctx.bearings,
      magnetic: widget.ctx.magnetic,
      units: widget.ctx.units,
    );
    if (n.slider ?? false) {
      if (bad) return _pad(context, label);
      final v = (_drag ?? n.number ?? min).clamp(min, max).toDouble();
      final step = n.step ?? 0;
      final divisions = step > 0 && (max - min) / step <= 1000
          ? ((max - min) / step).round()
          : null;
      return _pad(
        context,
        Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Expanded(child: label),
                Text(
                  show(v),
                  style: theme.textTheme.titleMedium?.copyWith(
                    fontWeight: FontWeight.w800,
                  ),
                ),
              ],
            ),
            SizedBox(
              height: sizes.tile,
              child: Slider(
                key: Key('panelSlider_${n.id}'),
                value: v,
                min: min,
                max: max,
                divisions: divisions,
                onChanged: widget.enabled
                    ? (x) => setState(() => _drag = x)
                    : null,
                onChangeEnd: _send,
              ),
            ),
          ],
        ),
      );
    }
    return _pad(
      context,
      Row(
        children: [
          Expanded(child: label),
          SizedBox(width: sizes.gap),
          SizedBox(
            width: sizes.tile * 2.5,
            child: TextField(
              key: Key('panelNumber_${n.id}'),
              controller: _text,
              enabled: widget.enabled,
              keyboardType: const TextInputType.numberWithOptions(
                decimal: true,
                signed: true,
              ),
              textInputAction: TextInputAction.done,
              decoration: InputDecoration(
                isDense: false,
                errorText: _error,
                suffixText: switch (n.quantity) {
                  QuantityDto.distanceNm => 'nm',
                  QuantityDto.speedKn => 'kn',
                  QuantityDto.depthM => 'm',
                  QuantityDto.pressureHpa => 'hPa',
                  QuantityDto.temperatureC => '°C',
                  QuantityDto.durationH => 'h',
                  QuantityDto.bearingDegTrue => '°',
                  QuantityDto.angleRelDeg => '°',
                  QuantityDto.heightM => 'm',
                  QuantityDto.speedMps => 'm/s',
                  QuantityDto.rainMmH => 'mm/h',
                  QuantityDto.percent => '%',
                  QuantityDto.durationMin => 'min',
                  QuantityDto.volumeL => 'L',
                  QuantityDto.flowLh => 'L/h',
                  _ => null,
                },
              ),
              onSubmitted: (s) {
                final v = double.tryParse(s.trim().replaceAll(',', '.'));
                if (v == null || !v.isFinite || v < min || v > max) {
                  setState(
                    () => _error = 'From ${_plain(min)} to ${_plain(max)}',
                  );
                  return;
                }
                setState(() => _error = null);
                _send(v);
              },
            ),
          ),
        ],
      ),
    );
  }
}

class _TextFieldNode extends StatefulWidget {
  const _TextFieldNode({
    super.key,
    required this.node,
    required this.ctx,
    required this.enabled,
  });
  final UiNodeDto node;
  final PanelContext ctx;
  final bool enabled;

  @override
  State<_TextFieldNode> createState() => _TextFieldNodeState();
}

class _TextFieldNodeState extends State<_TextFieldNode> {
  late final TextEditingController _c = TextEditingController(
    text: widget.node.text ?? '',
  );
  final _focus = FocusNode();

  @override
  void didUpdateWidget(_TextFieldNode old) {
    super.didUpdateWidget(old);
    // The plugin's value wins unless the person is typing.
    if (old.node.text != widget.node.text && !_focus.hasFocus) {
      _c.text = widget.node.text ?? '';
    }
  }

  @override
  void dispose() {
    _c.dispose();
    _focus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final n = widget.node;
    return _pad(
      context,
      TextField(
        key: Key('panelText_${n.id}'),
        controller: _c,
        enabled: widget.enabled,
        focusNode: _focus,
        maxLength: n.maxLen != null && n.maxLen! > 0 ? n.maxLen : null,
        buildCounter: (
          _, {
          required currentLength,
          required isFocused,
          maxLength,
        }) => null,
        decoration: InputDecoration(labelText: n.label),
        textInputAction: TextInputAction.done,
        onSubmitted: (s) => widget.ctx.act(
          n.id,
          UiActionDto(kind: UiActionKind.setText, text: s),
        ),
      ),
    );
  }
}

String _localText(int utcMs) {
  if (!PanelUnits.canShow(utcMs)) return PanelUnits.noTime;
  final t = DateTime.fromMillisecondsSinceEpoch(utcMs);
  String two(int v) => v.toString().padLeft(2, '0');
  return '${t.year}-${two(t.month)}-${two(t.day)} ${two(t.hour)}:${two(t.minute)}';
}

/// The time of day of [_localText].
String _localTime(int utcMs) => PanelUnits.canShow(utcMs)
    ? _localText(utcMs).split(' ').last
    : PanelUnits.noTime;

class _DateTimeNode extends StatelessWidget {
  const _DateTimeNode({
    super.key,
    required this.node,
    required this.ctx,
    required this.enabled,
  });
  final UiNodeDto node;
  final PanelContext ctx;
  final bool enabled;

  /// `look` = `time`: only the time is asked, on the day already there.
  bool get _timeOnly => hasHint(node, 'look', 'time');

  Future<void> _pick(BuildContext context) async {
    final now = LiveValues.clock();
    // A time the plugin sent that a date cannot hold starts the picker at
    // now.
    // The picker covers what the host lets a plugin send: 1970 to 9999.
    final first = DateTime(1970);
    final last = DateTime(9999, 12, 31);
    var start = node.utcMs == null || !PanelUnits.canShow(node.utcMs!)
        ? now
        : DateTime.fromMillisecondsSinceEpoch(node.utcMs!);
    if (start.isBefore(first)) start = first;
    if (start.isAfter(last)) start = last;
    // These are too big to leave MOB in its place: they carry it.
    final mob = pickerWithMob(context);
    final day = _timeOnly
        ? start
        : await showDatePicker(
            context: context,
            routeSettings: mob.settings,
            builder: mob.builder,
            initialDate: start,
            firstDate: first,
            lastDate: last,
          );
    if (day == null || !context.mounted) return;
    final time = await showTimePicker(
      context: context,
      routeSettings: mob.settings,
      builder: mob.builder,
      initialTime: TimeOfDay.fromDateTime(start),
    );
    if (time == null) return;
    final local = DateTime(
      day.year,
      day.month,
      day.day,
      time.hour,
      time.minute,
    );
    ctx.act(
      node.id,
      UiActionDto(
        kind: UiActionKind.setDateTime,
        utcMs: local.toUtc().millisecondsSinceEpoch,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final ms = node.utcMs;
    final text = ms == null
        ? null
        : _timeOnly
        ? _localTime(ms)
        : _localText(ms);
    final open = enabled ? () => _pick(context) : null;
    final key = Key('panelDate_${node.id}');
    if (hasHint(node, 'look', 'row')) {
      return _FieldRow(
        tapKey: key,
        label: node.label ?? '',
        value: text ?? 'Not set',
        onTap: open,
      );
    }
    return _pad(
      context,
      Row(
        children: [
          Expanded(
            child: Text(
              node.label ?? '',
              style: sizes.rowDetail(theme.textTheme),
            ),
          ),
          SizedBox(width: sizes.gap),
          OutlinedButton(
            key: key,
            style: OutlinedButton.styleFrom(minimumSize: sizes.rowButton),
            onPressed: open,
            child: Text(text ?? 'Set'),
          ),
        ],
      ),
    );
  }
}

class _PositionNode extends StatelessWidget {
  const _PositionNode({
    super.key,
    required this.node,
    required this.ctx,
    required this.enabled,
  });
  final UiNodeDto node;
  final PanelContext ctx;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final at = node.at;
    final name = node.placeName ?? '';
    final pick = ctx.pickPlace;
    final where = at == null
        ? 'Not set'
        : name.isNotEmpty
        ? name
        : '${formatLat(at.lat)} ${formatLon(at.lon)}';
    final open = !enabled || pick == null
        ? null
        : () async {
            final p = await pick(node.id);
            if (p == null) return;
            ctx.act(
              node.id,
              UiActionDto(
                kind: UiActionKind.setPosition,
                at: p.at,
                name: p.name,
              ),
            );
          };
    final key = Key('panelPosition_${node.id}');
    if (hasHint(node, 'look', 'row')) {
      return _FieldRow(
        tapKey: key,
        label: node.label ?? '',
        value: where,
        onTap: open,
      );
    }
    return _pad(
      context,
      Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(node.label ?? '', style: sizes.rowDetail(theme.textTheme)),
          Text(
            where,
            style: theme.textTheme.titleMedium?.copyWith(
              fontWeight: FontWeight.w800,
            ),
          ),
          if (pick != null)
            Padding(
              padding: EdgeInsets.only(top: sizes.gapSmall),
              child: OutlinedButton(
                key: key,
                style: OutlinedButton.styleFrom(minimumSize: sizes.rowButton),
                onPressed: open,
                child: const Text('Pick'),
              ),
            ),
        ],
      ),
    );
  }
}

class _FileNode extends StatelessWidget {
  const _FileNode({
    super.key,
    required this.node,
    required this.ctx,
    required this.enabled,
  });
  final UiNodeDto node;
  final PanelContext ctx;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final name = node.text;
    return _pad(
      context,
      Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(node.label ?? '', style: sizes.rowDetail(theme.textTheme)),
                if (name != null && name.isNotEmpty)
                  Text(
                    name,
                    style: theme.textTheme.titleMedium?.copyWith(
                      fontWeight: FontWeight.w800,
                    ),
                  ),
              ],
            ),
          ),
          SizedBox(width: sizes.gap),
          // The plugin asks for the file (a pick-file event); the app's
          // picker answers it. Here the person only presses.
          OutlinedButton(
            key: Key('panelFile_${node.id}'),
            style: OutlinedButton.styleFrom(minimumSize: sizes.rowButton),
            onPressed: enabled
                ? () => ctx.act(
                    node.id,
                    const UiActionDto(kind: UiActionKind.press),
                  )
                : null,
            child: const Text('Choose file'),
          ),
        ],
      ),
    );
  }
}

class _ButtonNode extends StatelessWidget {
  const _ButtonNode({
    super.key,
    required this.node,
    required this.ctx,
    required this.enabled,
  });
  final UiNodeDto node;
  final PanelContext ctx;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    void press() =>
        ctx.act(node.id, const UiActionDto(kind: UiActionKind.press));
    final key = Key('panelButton_${node.id}');
    final label = Text(node.label ?? '');
    final Widget b = switch (node.buttonStyle ?? ButtonStyleDto.normal) {
      // A lesser button: plain text, the same size to tap.
      // It starts at the left, where the panel's words do.
      ButtonStyleDto.normal when hasHint(node, 'look', 'quiet') => Align(
        alignment: AlignmentDirectional.centerStart,
        widthFactor: 1,
        child: TextButton(
          key: key,
          style: TextButton.styleFrom(
            minimumSize: sizes.dialogButton,
            padding: EdgeInsets.zero,
            alignment: AlignmentDirectional.centerStart,
          ),
          onPressed: enabled ? press : null,
          child: label,
        ),
      ),
      ButtonStyleDto.normal => OutlinedButton(
        key: key,
        style: OutlinedButton.styleFrom(minimumSize: sizes.dialogButton),
        onPressed: enabled ? press : null,
        child: label,
      ),
      ButtonStyleDto.primary => FilledButton(
        key: key,
        style: FilledButton.styleFrom(minimumSize: sizes.dialogButton),
        onPressed: enabled ? press : null,
        child: label,
      ),
      ButtonStyleDto.danger => FilledButton(
        key: key,
        style: FilledButton.styleFrom(
          minimumSize: sizes.dialogButton,
          backgroundColor: colors.mob,
          foregroundColor: colors.onMob,
        ),
        onPressed: enabled ? press : null,
        child: label,
      ),
    };
    return _pad(context, b);
  }
}

/// One row of a panel's flat list: a node, or (with no node) the [reason]
/// the rows after it are greyed out. [off]: something around the node is
/// greyed out.
typedef PanelItem = ({UiNodeDto? node, bool off, String? reason});

/// Every node of a panel in reading order, with whether something around it
/// is greyed out. Without recursion: a tree may be deep.
Iterable<(UiNodeDto, bool)> _walk(
  UiNodeDto root,
  bool Function(UiNodeDto) opens,
) sync* {
  final todo = <(UiNodeDto, bool)>[(root, false)];
  while (todo.isNotEmpty) {
    final (n, off) = todo.removeLast();
    yield (n, off);
    if (!opens(n)) continue;
    final inside = off || n.off != null;
    for (final k in n.children.reversed) {
      todo.add((k, inside));
    }
  }
}

/// The nodes of a panel as a flat list in reading order. Columns and
/// sections vanish into their children, so a long column becomes a long,
/// flat, lazily built list. A greyed-out one leaves its reason there, once.
List<PanelItem> flattenPanel(UiNodeDto root) {
  final out = <PanelItem>[];
  // A pinned column or section stays whole, to be pinned as one.
  bool opens(UiNodeDto n) =>
      (n.kind == UiKindDto.column || n.kind == UiKindDto.section) &&
      !hasHint(n, 'pin', 'bottom');
  for (final (n, off) in _walk(root, opens)) {
    if (n.kind != UiKindDto.column || !opens(n)) {
      out.add((node: n, off: off, reason: null));
    }
    final why = n.off ?? '';
    if (opens(n) && !off && why.isNotEmpty) {
      out.add((node: null, off: false, reason: why));
    }
  }
  return out;
}

/// Whether the panel has a position field [id] a person can set now.
bool canPickPlace(UiNodeDto root, String id) => _walk(root, (_) => true).any(
  (e) =>
      e.$1.id == id &&
      e.$1.kind == UiKindDto.position &&
      !e.$2 &&
      e.$1.off == null,
);

/// The area item while the chart picks it: what it is, and how.
class _ViewAreaNode extends StatelessWidget {
  const _ViewAreaNode({super.key, required this.node});

  final UiNodeDto node;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final box = node.area;
    return Padding(
      padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(node.label ?? '', style: theme.textTheme.titleSmall),
          Text(
            box == null
                ? 'Move the chart to choose the area'
                : 'Move the chart to choose the area: ${boxSize(box)}',
            style: sizes.rowDetail(theme.textTheme),
          ),
        ],
      ),
    );
  }
}

// SPDX-License-Identifier: GPL-3.0-or-later

/// Typed cells as text (chart buttons, rows and data tables write them the
/// same way), the values that change by themselves (ages, a field's value
/// here), and a plugin's list of rows to pick from.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/ui_prefs.dart';
import '../theme.dart';
import '../widgets/position_text.dart';
import 'field_format.dart';
import 'panel_units.dart';
import 'panel_widgets.dart';

/// Reads for the cells that change by themselves: the clock for ages, and
/// the value of a field at the boat or mid-chart. Listeners hear when
/// either may read differently.
class LiveValues extends ChangeNotifier {
  LiveValues({required this.api, required this.mid, required this.boat});

  final EngineApi api;

  /// The middle of the chart; null before there is a map.
  final LatLonDto? Function() mid;
  final LatLonDto? Function() boat;

  /// The clock ages are counted by (a test sets it).
  @visibleForTesting
  static DateTime Function() now = DateTime.now;

  /// [now], read.
  static DateTime clock() => now();

  int get nowMs => now().millisecondsSinceEpoch;

  /// The engine is asked no more often than this for the same field.
  static const gap = Duration(milliseconds: 250);

  /// How often ages are written again.
  static const ageTick = Duration(seconds: 10);

  static const _most = 256;

  final _here =
      <String, ({String plugin, List<String> ids, FieldHereDto? value})>{};
  Timer? _age;
  Timer? _wait;
  bool _again = false;
  bool _disposed = false;

  /// The value here of the first of [ids] with data, as last read; asked for
  /// if it never was.
  FieldHereDto? here(String plugin, List<String> ids) {
    final key = '$plugin|${ids.join(',')}';
    final known = _here[key];
    if (known != null) return known.value;
    if (_here.length >= _most) _here.remove(_here.keys.first);
    _here[key] = (plugin: plugin, ids: ids, value: null);
    unawaited(_read(key));
    return null;
  }

  /// The chart time the captions were last written with.
  int? _seenTime;

  /// The chart moved, the boat did, or the fields or the chart time changed.
  void changed() {
    final time = api.chartTime();
    final at = time.isNow ? -1 : time.utcMs;
    if (at != _seenTime) {
      _seenTime = at;
      // The captions name the time, even where the values stay.
      if (_here.isNotEmpty) notifyListeners();
    }
    if (_here.isEmpty) return;
    if (_wait != null) {
      _again = true;
      return;
    }
    for (final key in _here.keys.toList()) {
      unawaited(_read(key));
    }
    _wait = Timer(gap, () {
      _wait = null;
      if (_again) {
        _again = false;
        changed();
      }
    });
  }

  Future<void> _read(String key) async {
    final k = _here[key];
    final at = mid();
    if (k == null || at == null) return;
    FieldHereDto? value;
    try {
      value = await api.fieldHere(k.plugin, k.ids, boat(), at);
    } catch (e) {
      debugPrint('Could not read a field: $e');
      return;
    }
    if (_disposed || !_here.containsKey(key) || _here[key]!.value == value) {
      return;
    }
    _here[key] = (plugin: k.plugin, ids: k.ids, value: value);
    notifyListeners();
  }

  @override
  void addListener(VoidCallback listener) {
    super.addListener(listener);
    _age ??= Timer.periodic(ageTick, (_) => notifyListeners());
  }

  @override
  void removeListener(VoidCallback listener) {
    super.removeListener(listener);
    if (!_disposed && !hasListeners) {
      _age?.cancel();
      _age = null;
      _wait?.cancel();
      _wait = null;
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _age?.cancel();
    _wait?.cancel();
    super.dispose();
  }
}

/// What writing a cell needs.
class CellContext {
  const CellContext({
    this.units = const PanelUnits(),
    this.bearings = BearingMode.trueOnly,
    this.magnetic,
    this.live,
    this.plugin = '',
  });

  final PanelUnits units;
  final BearingMode bearings;
  final double? Function(double trueDeg)? magnetic;
  final LiveValues? live;

  /// Whose cells these are.
  final String plugin;

  /// The value here a field cell shows, if there is one.
  FieldHereDto? hereOf(UiCellDto c) =>
      c.kind == UiCellKind.fieldHere ? live?.here(plugin, c.fieldIds) : null;

  int get nowMs => live?.nowMs ?? LiveValues.now().millisecondsSinceEpoch;

  /// Is [c] an age past what its plugin calls old?
  bool isOld(UiCellDto c) {
    final since = c.utcMs, old = c.oldAfterMs;
    return c.kind == UiCellKind.age &&
        since != null &&
        old != null &&
        nowMs - since > old;
  }

  String text(UiCellDto c) {
    switch (c.kind) {
      case UiCellKind.number:
        return formatQuantity(
          c.quantity,
          c.number,
          bearings: bearings,
          magnetic: magnetic,
          units: units,
        );
      case UiCellKind.time:
        final ms = c.utcMs;
        return ms == null ? PanelUnits.noTime : units.dateTime(ms);
      case UiCellKind.position:
        final p = c.at;
        return p == null
            ? PanelUnits.noTime
            : '${formatLat(p.lat)} ${formatLon(p.lon)}';
      case UiCellKind.text:
        return c.text ?? '';
      case UiCellKind.age:
        final ms = c.utcMs;
        return ms == null || !PanelUnits.canShow(ms)
            ? PanelUnits.noTime
            : ageText(ms, nowMs);
      case UiCellKind.fieldHere:
        final h = hereOf(c);
        return h == null ? PanelUnits.noTime : hereText(h, units);
    }
  }

  /// As [text], but a time near now is just its day and time.
  String rowText(UiCellDto c) {
    final ms = c.utcMs;
    return c.kind == UiCellKind.time && ms != null
        ? shortTime(ms, units, nowMs)
        : text(c);
  }

  /// Do the words at or after [i] belong to what follows, with a space only?
  /// Words lead to a time or a number ("ends Sun 09:00", "wind 12 kn"), and
  /// words between two numbers join both ("12 kn from 225°T"). Text that
  /// starts with a figure ("3 h 20 min") is a value, not words that lead to a
  /// number.
  static bool _runsOn(List<UiCellDto> cells, int i) {
    bool isA(int at, UiCellKind kind) =>
        at >= 0 && at < cells.length && cells[at].kind == kind;
    bool words(int at) =>
        isA(at, UiCellKind.text) && !_figure.hasMatch(cells[at].text ?? '');
    final kind = cells[i].kind;
    return (kind == UiCellKind.time && isA(i - 1, UiCellKind.text)) ||
        (kind == UiCellKind.number && words(i - 1)) ||
        (words(i) &&
            isA(i - 1, UiCellKind.number) &&
            isA(i + 1, UiCellKind.number));
  }

  static final _figure = RegExp(r'^\d');

  /// [cells] as a row writes them: short times, a comma between, but only a
  /// space where the words and values read as one ([_runsOn]).
  TextSpan rowLine(List<UiCellDto> cells, Color caution) => TextSpan(
    children: [
      for (final (i, c) in cells.indexed) ...[
        if (i > 0) TextSpan(text: _runsOn(cells, i) ? ' ' : ', '),
        TextSpan(
          text: rowText(c),
          style: isOld(c) ? TextStyle(color: caution) : null,
        ),
      ],
    ],
  );

  /// [cells] in one line with " · " between, an old age in [caution]. A
  /// time near now is short, and words run on to it ("arrives Wed 10:00",
  /// see [_runsOn]).
  TextSpan line(List<UiCellDto> cells, Color caution) => TextSpan(
    children: [
      for (final (i, c) in cells.indexed) ...[
        if (i > 0) TextSpan(text: _runsOn(cells, i) ? ' ' : ' · '),
        TextSpan(
          text: rowText(c),
          style: isOld(c) ? TextStyle(color: caution) : null,
        ),
      ],
    ],
  );
}

/// Day and time alone within six days of now, else the full date.
String shortTime(int utcMs, PanelUnits units, int nowMs) =>
    (utcMs - nowMs).abs() <= const Duration(days: 6).inMilliseconds
    ? dayTime(utcMs, units)
    : units.dateTime(utcMs);

/// The one caption with things that show a field's value: where it was
/// read and for what time. Null when none of [cells] shows one.
String? hereCaption(CellContext ctx, Iterable<UiCellDto> cells) {
  for (final c in cells) {
    if (ctx.hereOf(c) case final h?) {
      final where = h.atBoat ? 'At the boat' : 'Middle of the chart';
      final time = ctx.live!.api.chartTime();
      final when = time.isNow
          ? 'now'
          : shortTime(time.utcMs, ctx.units, ctx.nowMs);
      return '$where, $when';
    }
  }
  return null;
}

/// A plugin's rows: a title, a line under it, a value at the right. A tap
/// sends the row's id. The hint `look` = `big` draws them side by side as
/// figures, and `columns` (with `heads`) lines their first cells up.
class PanelRows extends StatelessWidget {
  const PanelRows({
    super.key,
    required this.node,
    required this.ctx,
    required this.onPick,
  });

  final UiNodeDto node;
  final CellContext ctx;

  /// Null: greyed out, nothing to pick.
  final void Function(String id)? onPick;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final caution = theme.extension<DhruvaColors>()!.warning;
    final label = node.label;
    final caption = hereCaption(ctx, [
      for (final r in node.pickRows) ...[...r.detail, ?r.value],
    ]);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (label != null && label.isNotEmpty)
          Padding(
            padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
            child: Text(label, style: theme.textTheme.titleSmall),
          ),
        if (caption != null)
          Padding(
            padding: EdgeInsets.symmetric(vertical: sizes.shortGap),
            child: Text(
              caption,
              textAlign: TextAlign.end,
              style: theme.textTheme.bodySmall,
            ),
          ),
        if (hasHint(node, 'look', 'big'))
          _figures(context, caution)
        else if (_columns case final n?)
          LayoutBuilder(
            builder: (context, box) {
              final table = _fit(context, n, box.maxWidth);
              return Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: table == null
                    ? [for (final r in node.pickRows) _row(context, r, caution)]
                    : [
                        if (table.heads.any((h) => h.isNotEmpty))
                          _headings(context, table),
                        for (final r in node.pickRows)
                          _tableRow(context, table, r, caution),
                      ],
              );
            },
          )
        else
          for (final r in node.pickRows) _row(context, r, caution),
      ],
    );
  }

  /// Rows that open something end in an arrow, and keep no room for a tick.
  bool get _opens => hasHint(node, 'opens', 'more');

  /// Rows that only tell (`look` = `facts`): nothing to press or point at.
  bool get _facts => hasHint(node, 'look', 'facts');

  /// How many detail cells stand in columns; null without a good hint.
  int? get _columns =>
      [1, 2, 3].where((n) => hasHint(node, 'columns', '$n')).firstOrNull;

  /// A row's tap target, marked as picked for a screen reader.
  Widget _tappable(UiRowDto r, Widget child) => _facts
      ? child
      : Semantics(
          selected: r.id == node.pickedRow,
          child: Material(
            type: MaterialType.transparency,
            child: InkWell(
              key: Key('pickRow_${r.id}'),
              onTap: onPick == null ? null : () => onPick!(r.id),
              child: child,
            ),
          ),
        );

  /// The rows side by side, each a small title over a large value; they wrap
  /// when there is no room.
  Widget _figures(BuildContext context, Color caution) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return Wrap(
      alignment: WrapAlignment.spaceBetween,
      spacing: sizes.gapLarge,
      runSpacing: sizes.gapSmall,
      children: [
        for (final r in node.pickRows)
          MergeSemantics(
            child: _tappable(
              r,
              ConstrainedBox(
                constraints: BoxConstraints(
                  minWidth: sizes.tapFloor,
                  minHeight: sizes.tile,
                ),
                child: Padding(
                  padding: EdgeInsets.symmetric(vertical: sizes.shortGap),
                  child: _figure(context, r, theme, sizes, caution),
                ),
              ),
            ),
          ),
      ],
    );
  }

  Widget _figure(
    BuildContext context,
    UiRowDto r,
    ThemeData theme,
    DhruvaSizes sizes,
    Color caution,
  ) {
    final warning = r.level == PluginLevelDto.warning;
    final value = r.value;
    final titled = r.title.isNotEmpty;
    // The picked one is marked by shape, not colour alone.
    final tick = r.id == node.pickedRow
        ? Icon(Icons.check, size: sizes.gapLarge)
        : null;
    final words = Column(
      mainAxisSize: MainAxisSize.min,
      // With no title, what is left stands in the middle of the tile.
      mainAxisAlignment: titled
          ? MainAxisAlignment.start
          : MainAxisAlignment.center,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (titled)
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Flexible(
                child: Text(
                  r.title,
                  style: theme.textTheme.bodyMedium?.copyWith(
                    color: warning ? caution : null,
                  ),
                ),
              ),
              ?tick,
            ],
          ),
        if (value != null)
          Text(
            ctx.rowText(value),
            style: sizes
                .figure(theme.textTheme)
                ?.copyWith(color: ctx.isOld(value) || warning ? caution : null),
          ),
        if (r.detail.isNotEmpty)
          Text.rich(
            ctx.rowLine(r.detail, caution),
            style: theme.textTheme.bodySmall,
          ),
      ],
    );
    if (titled || tick == null) return words;
    // Beside the words, so it takes no line of its own.
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Flexible(child: words),
        tick,
      ],
    );
  }

  /// The column widths that hold every cell on one line in [width]; null when
  /// there are none (large text, a narrow panel), so the rows stay plain.
  _Table? _fit(BuildContext context, int n, double width) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final words = [
      for (final h in node.hints)
        if (h.name == 'heads') ...h.value.split('|'),
    ];
    final valued = node.pickRows.any((r) => r.value != null);
    final count = n + (valued ? 1 : 0);
    final heads = [
      for (var i = 0; i < count; i++) i < words.length ? words[i].trim() : '',
    ];
    final lead = _opens || _facts ? 0.0 : sizes.gapLarge * 2;
    final trail = _opens ? IconTheme.of(context).size ?? sizes.icon : 0.0;
    final base = DefaultTextStyle.of(context).style;
    final bold = MediaQuery.boldTextOf(context);
    final scaler = MediaQuery.textScalerOf(context);
    final direction = Directionality.of(context);
    double measure(String text, TextStyle? style) {
      var s = base.merge(style);
      if (bold) s = s.copyWith(fontWeight: FontWeight.bold);
      final painter = TextPainter(
        text: TextSpan(text: text, style: s),
        textDirection: direction,
        textScaler: scaler,
      )..layout();
      final w = painter.width.ceilToDouble();
      painter.dispose();
      return w;
    }

    // The usual list text, else one size down.
    for (final style in [
      sizes.rowDetail(theme.textTheme),
      theme.textTheme.bodyMedium,
    ]) {
      final titleStyle = style?.copyWith(fontWeight: FontWeight.w600);
      var title = 0.0;
      final widths = [
        for (final h in heads) measure(h, theme.textTheme.bodySmall),
      ];
      for (final r in node.pickRows) {
        title = math.max(title, measure(r.title, titleStyle));
        for (var i = 0; i < count; i++) {
          final c = _cellAt(r, n, i);
          if (c != null) {
            widths[i] = math.max(widths[i], measure(ctx.rowText(c), style));
          }
        }
      }
      final used =
          lead +
          title +
          trail +
          sizes.gapSmall * count +
          widths.fold(0.0, (a, b) => a + b);
      if (used <= width) {
        final spare = (width - used) / count;
        return _Table(
          detail: n,
          heads: heads,
          widths: [for (final w in widths) w + spare],
          lead: lead,
          title: title,
          trail: trail,
          style: style,
          titleStyle: titleStyle,
        );
      }
    }
    return null;
  }

  /// Column [i] of [r]: a detail cell, or after the [n] of those the value.
  static UiCellDto? _cellAt(UiRowDto r, int n, int i) =>
      i == n ? r.value : r.detail.elementAtOrNull(i);

  /// The headings. A screen reader hears each with its cell instead.
  Widget _headings(BuildContext context, _Table t) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return ExcludeSemantics(
      child: Row(
        children: [
          SizedBox(width: t.lead + t.title),
          for (final (i, head) in t.heads.indexed) ...[
            SizedBox(width: sizes.gapSmall),
            SizedBox(
              width: t.widths[i],
              child: Text(
                head,
                textAlign: i == t.detail ? TextAlign.end : TextAlign.start,
                style: theme.textTheme.bodySmall,
              ),
            ),
          ],
          SizedBox(width: t.trail),
        ],
      ),
    );
  }

  Widget _tableRow(BuildContext context, _Table t, UiRowDto r, Color caution) {
    final sizes = DhruvaSizes.of(context);
    final warning = r.level == PluginLevelDto.warning;
    final ink = warning ? caution : null;
    final rest = r.detail.skip(t.detail).toList();
    Widget cell(int i) {
      final c = _cellAt(r, t.detail, i);
      if (c == null) return const SizedBox.shrink();
      final text = ctx.rowText(c);
      return Text(
        text,
        semanticsLabel: t.heads[i].isEmpty ? null : '${t.heads[i]} $text',
        textAlign: i == t.detail ? TextAlign.end : TextAlign.start,
        style: t.style?.copyWith(color: ctx.isOld(c) ? caution : ink),
      );
    }

    return MergeSemantics(
      child: _tappable(
        r,
        ConstrainedBox(
          constraints: BoxConstraints(minHeight: sizes.tile),
          child: Padding(
            padding: EdgeInsets.symmetric(vertical: sizes.shortGap),
            child: Row(
              children: [
                if (!_opens && !_facts)
                  SizedBox(
                    width: t.lead,
                    child: r.id == node.pickedRow
                        ? const Icon(Icons.check)
                        : null,
                  ),
                SizedBox(
                  width: t.title,
                  child: Text(
                    r.title,
                    style: t.titleStyle?.copyWith(color: ink),
                  ),
                ),
                SizedBox(width: sizes.gapSmall),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          for (var i = 0; i < t.widths.length; i++) ...[
                            if (i > 0) SizedBox(width: sizes.gapSmall),
                            SizedBox(width: t.widths[i], child: cell(i)),
                          ],
                        ],
                      ),
                      if (rest.isNotEmpty)
                        Text.rich(
                          ctx.rowLine(rest, caution),
                          style: sizes.rowDetail(Theme.of(context).textTheme),
                        ),
                    ],
                  ),
                ),
                if (_opens)
                  SizedBox(
                    width: t.trail,
                    child: const Icon(Icons.chevron_right),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _row(BuildContext context, UiRowDto r, Color caution) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final picked = r.id == node.pickedRow;
    final warning = r.level == PluginLevelDto.warning;
    final value = r.value;
    return _tappable(
      r,
      ConstrainedBox(
        constraints: BoxConstraints(minHeight: sizes.tile),
        child: Padding(
          padding: EdgeInsets.symmetric(vertical: sizes.shortGap),
          child: LayoutBuilder(
            builder: (context, box) => Row(
              children: [
                // The picked row is marked by shape, not colour alone.
                if (!_opens && !_facts)
                  SizedBox(
                    width: sizes.gapLarge * 2,
                    child: picked ? const Icon(Icons.check) : null,
                  ),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      if (r.title.isNotEmpty)
                        Text(
                          r.title,
                          style: sizes
                              .rowTitle(theme.textTheme)
                              ?.copyWith(color: warning ? caution : null),
                        ),
                      if (r.detail.isNotEmpty)
                        Text.rich(
                          ctx.rowLine(r.detail, caution),
                          style: sizes.rowDetail(theme.textTheme),
                        ),
                    ],
                  ),
                ),
                if (value != null) ...[
                  SizedBox(width: sizes.gapSmall),
                  // As wide as it needs, up to half, at the row's end.
                  ConstrainedBox(
                    constraints: BoxConstraints(maxWidth: box.maxWidth / 2),
                    child: Text(
                      ctx.rowText(value),
                      textAlign: TextAlign.end,
                      style: theme.textTheme.titleMedium?.copyWith(
                        color: ctx.isOld(value) || warning ? caution : null,
                      ),
                    ),
                  ),
                ],
                if (_opens) const Icon(Icons.chevron_right),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// How the columns of one list are laid out.
class _Table {
  const _Table({
    required this.detail,
    required this.heads,
    required this.widths,
    required this.lead,
    required this.title,
    required this.trail,
    required this.style,
    required this.titleStyle,
  });

  /// How many of a row's detail cells stand in columns.
  final int detail;

  /// One heading and one width a column, the value's last.
  final List<String> heads;
  final List<double> widths;

  /// The widths of the tick, of the titles and of the arrow.
  final double lead;
  final double title;
  final double trail;

  final TextStyle? style;
  final TextStyle? titleStyle;
}

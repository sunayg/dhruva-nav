// SPDX-License-Identifier: GPL-3.0-or-later

/// Typed cells as text (chart buttons, rows and data tables write them the
/// same way), the values that change by themselves (ages, a field's value
/// here), and a plugin's list of rows to pick from.
library;

import 'dart:async';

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

  /// [cells] as a row writes them: short times, a comma between, but only a
  /// space between words and the time they lead to ("ends Sun 09:00").
  TextSpan rowLine(List<UiCellDto> cells, Color caution) => TextSpan(
    children: [
      for (final (i, c) in cells.indexed) ...[
        if (i > 0)
          TextSpan(
            text:
                c.kind == UiCellKind.time &&
                    cells[i - 1].kind == UiCellKind.text
                ? ' '
                : ', ',
          ),
        TextSpan(
          text: rowText(c),
          style: isOld(c) ? TextStyle(color: caution) : null,
        ),
      ],
    ],
  );

  /// [cells] in one line with " · " between, an old age in [caution].
  TextSpan line(List<UiCellDto> cells, Color caution) => TextSpan(
    children: [
      for (final (i, c) in cells.indexed) ...[
        if (i > 0) const TextSpan(text: ' · '),
        TextSpan(
          text: text(c),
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
/// sends the row's id.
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
        for (final r in node.pickRows) _row(context, r, caution),
      ],
    );
  }

  Widget _row(BuildContext context, UiRowDto r, Color caution) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final picked = r.id == node.pickedRow;
    final warning = r.level == PluginLevelDto.warning;
    final value = r.value;
    // Rows that open something end in an arrow, and keep no room for a tick.
    final opens = node.hints.any((h) => h.name == 'opens' && h.value == 'more');
    return Semantics(
      selected: picked,
      child: Material(
        type: MaterialType.transparency,
        child: InkWell(
          key: Key('pickRow_${r.id}'),
          onTap: onPick == null ? null : () => onPick!(r.id),
          child: ConstrainedBox(
            constraints: BoxConstraints(minHeight: sizes.tile),
            child: Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.shortGap),
              child: LayoutBuilder(
                builder: (context, box) => Row(
                  children: [
                    // The picked row is marked by shape, not colour alone.
                    if (!opens)
                      SizedBox(
                        width: sizes.gapLarge * 2,
                        child: picked ? const Icon(Icons.check) : null,
                      ),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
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
                    if (opens) const Icon(Icons.chevron_right),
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

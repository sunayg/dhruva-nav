// SPDX-License-Identifier: GPL-3.0-or-later

/// The station panel: name, distance, the day's curve with a now line and
/// event marks, the event list, day buttons, units and time zone, source
/// and the disclaimer. All numbers come from the engine; this file only
/// shows them. Tides are information, not an alarm.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../mob/mob_scope.dart';
import '../theme.dart';
import '../widgets/dhruva_sheet.dart';
import 'tide_layer.dart' show formatHeight;
import 'tide_prefs.dart';

const _msPerHour = 3600000;
const _tickEveryH = 6;

/// "05:30" for [ms] shifted by [offsetMs].
String clockText(int ms, int offsetMs) {
  final t = DateTime.fromMillisecondsSinceEpoch(ms + offsetMs, isUtc: true);
  return '${t.hour.toString().padLeft(2, '0')}:'
      '${t.minute.toString().padLeft(2, '0')}';
}

String _deg(double d) => '${(d.round() % 360).toString().padLeft(3, '0')}°T';

String _offsetText(int offsetMs) {
  final mins = offsetMs ~/ 60000;
  final sign = mins < 0 ? '-' : '+';
  final a = mins.abs();
  return 'UTC$sign${(a ~/ 60).toString().padLeft(2, '0')}:'
      '${(a % 60).toString().padLeft(2, '0')}';
}

const _days = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
const _months = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];

String _dateText(DateTime d) =>
    '${_days[d.weekday - 1]} ${d.day} ${_months[d.month - 1]} ${d.year}';

/// Opens the panel for [id]: in Compact [openSide] puts it beside the
/// chart; in Comfortable it is a bottom sheet. The sheet is never taller
/// than `sheetMaxScreenFraction` of the screen, like the other sheets, so
/// the strips and the SIMULATOR banner at the top stay in view. It is
/// draggable, so it cannot use `showDhruvaSheet`; its header carries the
/// same MOB hold button instead.
Future<void> showTidePanel(
  BuildContext context, {
  required EngineApi api,
  required TidePrefsController prefs,
  required String id,
  required ValueChanged<String> openSide,
}) {
  // Wide window: the panel opens in the sidebar, under a ‹ and the one MOB.
  final inSidebar = openSheetInSidebar<void>(
    context,
    (sheet) => TidePanel(
      api: api,
      stationId: id,
      prefs: prefs,
      onClose: () => Navigator.of(sheet).pop(),
    ),
    bodyScrolls: true,
  );
  if (inSidebar != null) return inSidebar;
  final sizes = DhruvaSizes.of(context);
  if (sizes.isCompact) {
    openSide(id);
    return Future.value();
  }
  final maxHeight =
      MediaQuery.sizeOf(context).height * sizes.sheetMaxScreenFraction;
  return showBesideStrips<void>(
    context: context,
    isScrollControlled: true,
    enableDrag: false, // the sheet's own drag scrolls the panel
    constraints: BoxConstraints(maxHeight: maxHeight),
    builder: (sheet) => DraggableScrollableSheet(
      expand: false,
      initialChildSize: 0.75,
      minChildSize: 0.4,
      maxChildSize: 1,
      builder: (context, scroll) => TidePanel(
        api: api,
        stationId: id,
        prefs: prefs,
        scrollController: scroll,
        mobInHeader: true,
        onClose: () => Navigator.of(sheet).pop(),
      ),
    ),
  );
}

/// Takes the place of the `Expanded` around the chart in the screen's
/// column: the chart, with the station panel beside it when one is open.
/// The chart keeps the rest of the width.
class TideBeside extends StatelessWidget {
  const TideBeside({
    super.key,
    required this.child,
    required this.api,
    required this.prefs,
    required this.stationId,
    required this.onClose,
    this.sidePanel,
  });

  final Widget child;
  final EngineApi api;
  final TidePrefsController prefs;
  final String? stationId;
  final VoidCallback onClose;

  /// Another panel beside the chart (a plugin's); never shown together with
  /// a station panel.
  /// Given the width of the chart page; may answer null (no room).
  final Widget? Function(double pageWidth)? sidePanel;

  @override
  Widget build(BuildContext context) {
    final id = stationId;
    return Expanded(
      child: LayoutBuilder(
        builder: (context, box) => Row(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(child: child),
            if (id != null)
              TideSidePanel(
                key: ValueKey(id),
                availableWidth: box.maxWidth,
                api: api,
                prefs: prefs,
                stationId: id,
                onClose: onClose,
              ),
            ?sidePanel?.call(box.maxWidth),
          ],
        ),
      ),
    );
  }
}

/// The Compact panel: [DhruvaSizes.tidePanelWidth] wide, with a close
/// button.
class TideSidePanel extends StatelessWidget {
  const TideSidePanel({
    super.key,
    this.availableWidth = double.infinity,
    required this.api,
    required this.prefs,
    required this.stationId,
    required this.onClose,
  });

  /// The width the chart and the panel share; the panel takes at most 60%.
  final double availableWidth;
  final EngineApi api;
  final TidePrefsController prefs;
  final String stationId;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).extension<DhruvaColors>()!;
    return SizedBox(
      key: const Key('tideSidePanel'),
      width: math.min(
        DhruvaSizes.of(context).tidePanelWidth,
        0.6 * availableWidth,
      ),
      child: Material(
        color: colors.panel,
        child: TidePanel(
          api: api,
          stationId: stationId,
          prefs: prefs,
          onClose: onClose,
        ),
      ),
    );
  }
}

class TidePanel extends StatefulWidget {
  const TidePanel({
    super.key,
    required this.api,
    required this.stationId,
    required this.prefs,
    this.onClose,
    this.scrollController,
    this.mobInHeader = false,
    this.now,
    this.deviceOffset,
  });

  final EngineApi api;
  final String stationId;
  final TidePrefsController prefs;
  final VoidCallback? onClose;
  final ScrollController? scrollController;

  /// Put the MOB hold button in the header, as `showDhruvaSheet` does for
  /// every other sheet. Only for the bottom sheet: the side panel sits
  /// beside the chart, whose own button stays in view.
  final bool mobInHeader;

  /// The clock; tests set it. UTC.
  final DateTime Function()? now;

  /// The device zone's offset at a UTC time; tests set it.
  final Duration Function(DateTime utc)? deviceOffset;

  @override
  State<TidePanel> createState() => _TidePanelState();
}

class _TidePanelState extends State<TidePanel> {
  late int _y, _m, _d;
  int _request = 0;
  bool _loading = true;
  String? _error;
  TidePredictionDto? _result;
  Int64List _times = Int64List(0);
  int _fromMs = 0;
  int _toMs = 0;
  late TideTimeZone _zone = widget.prefs.value.zone;

  DateTime _nowUtc() => (widget.now ?? () => DateTime.now().toUtc())();

  int _deviceMs(int utcMs) {
    final at = DateTime.fromMillisecondsSinceEpoch(utcMs, isUtc: true);
    final off = widget.deviceOffset?.call(at) ?? at.toLocal().timeZoneOffset;
    return off.inMilliseconds;
  }

  @override
  void initState() {
    super.initState();
    _setToday();
    widget.prefs.addListener(_prefsChanged);
    _load();
  }

  @override
  void dispose() {
    widget.prefs.removeListener(_prefsChanged);
    _request++;
    super.dispose();
  }

  void _setToday() {
    final now = _nowUtc();
    final shifted = _zone == TideTimeZone.utc
        ? now
        : now.add(
            Duration(milliseconds: _deviceMs(now.millisecondsSinceEpoch)),
          );
    _y = shifted.year;
    _m = shifted.month;
    _d = shifted.day;
    if (_zone != TideTimeZone.station) return;
    // The station's date can differ from the device's by a day: take the
    // station day (from the engine) that holds now.
    final nowMs = now.millisecondsSinceEpoch;
    for (final by in [0, -1, 1]) {
      final day = DateTime.utc(shifted.year, shifted.month, shifted.day + by);
      try {
        final r = widget.api.tideStationDay(
          widget.stationId,
          day.year,
          day.month,
          day.day,
        );
        if (r.startMs <= nowMs && nowMs < r.endMs) {
          _y = day.year;
          _m = day.month;
          _d = day.day;
          return;
        }
      } catch (_) {
        return; // keep the device date; the load shows the error
      }
    }
  }

  void _prefsChanged() {
    final z = widget.prefs.value.zone;
    if (z != _zone) {
      _zone = z;
      _setToday();
      _load();
    } else {
      setState(() {});
    }
  }

  void _moveDay(int by) {
    final next = DateTime.utc(_y, _m, _d + by);
    _y = next.year;
    _m = next.month;
    _d = next.day;
    _load();
  }

  (int, int) _range() {
    switch (_zone) {
      case TideTimeZone.device:
        return (
          DateTime(_y, _m, _d).millisecondsSinceEpoch,
          DateTime(_y, _m, _d + 1).millisecondsSinceEpoch,
        );
      case TideTimeZone.utc:
        return (
          DateTime.utc(_y, _m, _d).millisecondsSinceEpoch,
          DateTime.utc(_y, _m, _d + 1).millisecondsSinceEpoch,
        );
      case TideTimeZone.station:
        final day = widget.api.tideStationDay(widget.stationId, _y, _m, _d);
        return (day.startMs, day.endMs);
    }
  }

  Future<void> _load() async {
    final request = ++_request;
    setState(() => _loading = true);
    try {
      final (from, to) = _range();
      final p = await widget.api.tidePrediction(widget.stationId, from, to);
      if (!mounted || request != _request) return;
      setState(() {
        _result = p;
        _times = p.pointsMs.inner;
        _fromMs = from;
        _toMs = to;
        _error = null;
        _loading = false;
      });
    } catch (e) {
      if (!mounted || request != _request) return;
      setState(() {
        _error = _noPrediction(e is BridgeError ? e.message : '$e');
        _loading = false;
      });
    }
  }

  /// Every prediction error reads "No prediction: `<reason>`".
  static String _noPrediction(String reason) =>
      reason.startsWith('No prediction') ? reason : 'No prediction: $reason';

  /// Offset in ms of the time shown at UTC time [ms].
  int _offsetMs(int ms, TidePredictionDto p, [int? eventOffsetS]) =>
      switch (_zone) {
        TideTimeZone.utc => 0,
        TideTimeZone.device => _deviceMs(ms),
        TideTimeZone.station =>
          p.info.zoneKnown ? (eventOffsetS ?? p.stationOffsetS) * 1000 : 0,
      };

  String _zoneText(TidePredictionDto? p) {
    switch (_zone) {
      case TideTimeZone.utc:
        return 'Times in UTC';
      case TideTimeZone.device:
        final off = _deviceMs(
          _fromMs == 0 ? _nowUtc().millisecondsSinceEpoch : _fromMs,
        );
        return 'Times in device time (${_offsetText(off)})';
      case TideTimeZone.station:
        if (p != null && !p.info.zoneKnown) {
          return 'Station time zone unknown: times are UTC';
        }
        return 'Times in station time'
            '${p == null ? '' : ' (${p.info.zone}, ${_offsetText(p.stationOffsetS * 1000)})'}';
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final colors = theme.extension<DhruvaColors>()!;
    final prefs = widget.prefs.value;
    final p = _result;
    final info = p?.info;
    final isCurrent = info?.kind == TideStationKindDto.current;
    final body = theme.textTheme.bodyLarge;

    Widget choice(Key key, String label, bool on, VoidCallback onTap) {
      final style = ButtonStyle(
        minimumSize: WidgetStatePropertyAll(
          Size(sizes.smallButton, sizes.smallButton),
        ),
        tapTargetSize: MaterialTapTargetSize.shrinkWrap,
        // Desktop density would shrink the floor.
        visualDensity: VisualDensity.standard,
      );
      return on
          ? FilledButton(
              key: key,
              style: style,
              onPressed: onTap,
              child: Text(label),
            )
          : OutlinedButton(
              key: key,
              style: style,
              onPressed: onTap,
              child: Text(label),
            );
    }

    Widget iconBtn(Key key, IconData icon, String tip, VoidCallback onTap) =>
        IconButton(
          key: key,
          tooltip: tip,
          icon: Icon(icon),
          constraints: BoxConstraints.tightFor(
            width: sizes.smallButton,
            height: sizes.smallButton,
          ),
          onPressed: onTap,
        );

    final events = <Widget>[];
    if (p != null && _error == null && !_loading) {
      for (final e in p.events) {
        final off = _offsetMs(e.tMs, p, e.stationOffsetS);
        final label = switch (e.kind) {
          TideEventKindDto.high => 'High',
          TideEventKindDto.low => 'Low',
          TideEventKindDto.slack => 'Slack',
          TideEventKindDto.maxFlood => 'Max flood',
          TideEventKindDto.maxEbb => 'Max ebb',
        };
        var text = '$label  ${clockText(e.tMs, off)}';
        if (e.value.isFinite && e.kind != TideEventKindDto.slack) {
          text +=
              '  ${isCurrent ? '${e.value.abs().toStringAsFixed(1)} kn' : formatHeight(e.value, prefs.unit)}';
        }
        events.add(
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 2),
            child: Text(
              text,
              style: body?.copyWith(fontSize: sizes.tideEventText),
            ),
          ),
        );
      }
    }

    Widget graphOrMessage() {
      if (_loading) {
        // Never the old curve under the new date.
        return SizedBox(
          height: sizes.tideGraphHeight,
          child: const Center(child: CircularProgressIndicator()),
        );
      }
      if (_error != null) {
        return Padding(
          padding: const EdgeInsets.symmetric(vertical: 12),
          child: Text(_error!, style: body),
        );
      }
      if (p == null || _times.isEmpty || p.values.isEmpty) {
        return Padding(
          padding: const EdgeInsets.symmetric(vertical: 12),
          child: Text('No predictions for this day', style: body),
        );
      }
      return SizedBox(
        key: const Key('tideGraph'),
        height: sizes.tideGraphHeight,
        width: double.infinity,
        child: CustomPaint(
          painter: TideGraphPainter(
            timesMs: _times,
            values: p.values,
            fromMs: _fromMs,
            toMs: _toMs,
            nowMs: _nowUtc().millisecondsSinceEpoch,
            eventTimesMs: [for (final e in p.events) e.tMs],
            eventValues: [for (final e in p.events) e.value],
            zeroLine: isCurrent,
            colors: colors,
            axisColor: theme.colorScheme.onSurface,
            offsetMsAt: (ms) {
              // Station time: the offset of the nearest event, so a day that
              // changes summer time labels right.
              int? near;
              var best = double.infinity;
              for (final e in p.events) {
                final dist = (e.tMs - ms).abs().toDouble();
                if (dist < best) {
                  best = dist;
                  near = e.stationOffsetS;
                }
              }
              return _offsetMs(ms, p, near);
            },
          ),
        ),
      );
    }

    String? direction() {
      if (info == null || !isCurrent) return null;
      final f = info.floodDirDeg;
      final e = info.ebbDirDeg;
      if (f == null && e == null) return 'Flood and ebb direction unknown';
      return '${f == null ? 'Flood direction unknown' : 'Flood ${_deg(f)}'}, '
          '${e == null ? 'ebb direction unknown' : 'ebb ${_deg(e)}'}';
    }

    final dist = p?.distanceNm;
    final bearing = p?.bearingDeg;
    final dir = direction();

    // Big text: one line of the name, so the pinned header leaves the sheet
    // some room even at its least size.
    final big = MediaQuery.textScalerOf(context).scale(10) > 13;
    Widget header = Padding(
      padding: const EdgeInsets.fromLTRB(16, 16, 16, 0),
      child: Row(
        children: [
          Expanded(
            child: Text(
              info?.name ?? 'Tide or current station',
              maxLines: widget.mobInHeader ? (big ? 1 : 2) : null,
              overflow: widget.mobInHeader ? TextOverflow.ellipsis : null,
              style: theme.textTheme.titleLarge,
            ),
          ),
          if (widget.mobInHeader && MobScope.maybeOf(context) != null) ...[
            SizedBox(width: sizes.gapSmall),
            const MobHeaderButton(),
            SizedBox(width: sizes.gapSmall),
          ],
          if (widget.onClose != null)
            iconBtn(
              const Key('tidePanelClose'),
              Icons.close,
              'Close',
              widget.onClose!,
            ),
        ],
      ),
    );
    // In the sheet the header stays while the rest scrolls, so MOB never
    // scrolls away. It is part of the scroll view: the sheet drags by it.
    if (widget.mobInHeader) {
      final sheet = theme.bottomSheetTheme;
      header = PinnedHeaderSliver(
        child: Material(
          key: const Key('tideHeader'),
          color:
              sheet.modalBackgroundColor ??
              sheet.backgroundColor ??
              theme.colorScheme.surfaceContainerLow,
          // The sheet's own top corners.
          borderRadius: const BorderRadius.vertical(top: Radius.circular(28)),
          child: Padding(
            padding: EdgeInsets.only(bottom: sizes.gapSmall),
            child: header,
          ),
        ),
      );
    } else {
      header = SliverToBoxAdapter(child: header);
    }

    final rest = <Widget>[
      if (info != null)
        Text(
          '${isCurrent ? 'Current' : 'Tide'} station'
          '${info.isReference ? '' : ' (subordinate)'}',
          style: body,
        ),
      if (dist != null && bearing != null && dist.isFinite && bearing.isFinite)
        Text(
          '${dist.toStringAsFixed(1)} nm, ${_deg(bearing)} from the boat',
          style: body,
        ),
      if (dir != null) Text(dir, style: body),
      const SizedBox(height: 8),
      Wrap(
        spacing: 8,
        runSpacing: 8,
        children: [
          choice(
            const Key('tideZoneDevice'),
            'Device',
            prefs.zone == TideTimeZone.device,
            () =>
                widget.prefs.value = prefs.copyWith(zone: TideTimeZone.device),
          ),
          choice(
            const Key('tideZoneStation'),
            'Station',
            prefs.zone == TideTimeZone.station,
            () =>
                widget.prefs.value = prefs.copyWith(zone: TideTimeZone.station),
          ),
          choice(
            const Key('tideZoneUtc'),
            'UTC',
            prefs.zone == TideTimeZone.utc,
            () => widget.prefs.value = prefs.copyWith(zone: TideTimeZone.utc),
          ),
          if (!isCurrent) ...[
            choice(
              const Key('tideUnitMetres'),
              'm',
              prefs.unit == HeightUnit.metres,
              () =>
                  widget.prefs.value = prefs.copyWith(unit: HeightUnit.metres),
            ),
            choice(
              const Key('tideUnitFeet'),
              'ft',
              prefs.unit == HeightUnit.feet,
              () => widget.prefs.value = prefs.copyWith(unit: HeightUnit.feet),
            ),
          ],
        ],
      ),
      const SizedBox(height: 4),
      Text(_zoneText(p), style: theme.textTheme.bodyMedium),
      const SizedBox(height: 8),
      Row(
        children: [
          iconBtn(
            const Key('tidePrevDay'),
            Icons.chevron_left,
            'Previous day',
            () => _moveDay(-1),
          ),
          Expanded(
            child: Text(
              _dateText(DateTime.utc(_y, _m, _d)),
              textAlign: TextAlign.center,
              style: theme.textTheme.titleMedium,
            ),
          ),
          iconBtn(
            const Key('tideNextDay'),
            Icons.chevron_right,
            'Next day',
            () => _moveDay(1),
          ),
          const SizedBox(width: 8),
          choice(const Key('tideToday'), 'Today', false, () {
            _setToday();
            _load();
          }),
        ],
      ),
      graphOrMessage(),
      ...events,
      const SizedBox(height: 12),
      if (info != null) ...[
        Text(
          'Source file: ${info.sourceName}',
          style: theme.textTheme.bodyMedium,
        ),
        Text('Data: ${info.dataSource}', style: theme.textTheme.bodyMedium),
        if (info.referenceName != null)
          Text(
            'Reference station: ${info.referenceName}',
            style: theme.textTheme.bodyMedium,
          ),
      ],
      const SizedBox(height: 8),
      Text(
        'Predictions, not for primary navigation',
        style: theme.textTheme.bodyMedium?.copyWith(
          fontWeight: FontWeight.w700,
        ),
      ),
    ];

    return CustomScrollView(
      controller: widget.scrollController,
      slivers: [
        header,
        SliverPadding(
          padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
          sliver: SliverList.list(children: rest),
        ),
      ],
    );
  }
}

/// The day's curve. Colours come from the theme; [colours] lists exactly
/// the ones `paint` uses, so tests can check them. Safe for empty lists,
/// NaN and infinite values: they are skipped, never thrown on.
class TideGraphPainter extends CustomPainter {
  TideGraphPainter({
    required this.timesMs,
    required this.values,
    required this.fromMs,
    required this.toMs,
    required this.nowMs,
    required this.eventTimesMs,
    required this.eventValues,
    required this.zeroLine,
    required this.colors,
    required this.axisColor,
    this.offsetMsAt,
  });

  final Int64List timesMs;
  final Float64List values;
  final int fromMs;
  final int toMs;
  final int nowMs;
  final List<int> eventTimesMs;
  final List<double> eventValues;

  /// Currents: a zero line (slack) is drawn and always in range.
  final bool zeroLine;
  final DhruvaColors colors;
  final Color axisColor;

  /// The shift of the shown clock at a UTC time, for the hour labels.
  final int Function(int ms)? offsetMsAt;

  Color get curveColor => colors.tideCurve;
  Color get fillColor => colors.tideFill;
  Color get nowColor => colors.tideNow;
  Color get markColor => colors.tideMarker;

  /// Every colour `paint` uses.
  List<Color> get colours => [
    curveColor,
    fillColor,
    nowColor,
    markColor,
    axisColor,
  ];

  @override
  void paint(Canvas canvas, Size size) {
    if (size.width <= 0 || size.height <= 0 || toMs <= fromMs) return;
    final n = math.min(timesMs.length, values.length);
    final unit = size.height / 160; // line widths and text scale with height
    final plotH = math.max(1.0, size.height - 22 * unit);

    var lo = double.infinity;
    var hi = double.negativeInfinity;
    for (var i = 0; i < n; i++) {
      final v = values[i];
      if (v.isFinite) {
        lo = math.min(lo, v);
        hi = math.max(hi, v);
      }
    }
    if (zeroLine) {
      lo = math.min(lo, 0);
      hi = math.max(hi, 0);
    }
    final haveData = lo.isFinite && hi.isFinite;
    if (haveData && hi - lo < 1e-9) {
      lo -= 1;
      hi += 1;
    }
    final span = haveData ? (hi - lo) : 1.0;
    final pad = span * 0.08;
    final vMin = haveData ? lo - pad : 0.0;
    final vMax = haveData ? hi + pad : 1.0;

    double x(int ms) => (ms - fromMs) / (toMs - fromMs) * size.width;
    double y(double v) => plotH - (v - vMin) / (vMax - vMin) * plotH;

    canvas.save();
    canvas.clipRect(Offset.zero & size);

    // Hour ticks and labels.
    final axis = Paint()
      ..color = axisColor
      ..strokeWidth = math.max(1, unit);
    for (var t = fromMs; t <= toMs; t += _tickEveryH * _msPerHour) {
      final tx = x(t);
      canvas.drawLine(Offset(tx, plotH), Offset(tx, plotH + 4 * unit), axis);
      final label = clockText(t, offsetMsAt?.call(t) ?? 0);
      final tp = TextPainter(
        text: TextSpan(
          text: label,
          style: TextStyle(color: axisColor, fontSize: 12 * unit),
        ),
        textDirection: TextDirection.ltr,
      )..layout();
      final lx = math.min(
        math.max(0.0, tx - tp.width / 2),
        math.max(0.0, size.width - tp.width),
      );
      tp.paint(canvas, Offset(lx, plotH + 4 * unit));
    }
    canvas.drawLine(Offset(0, plotH), Offset(size.width, plotH), axis);

    if (haveData) {
      if (zeroLine) {
        canvas.drawLine(Offset(0, y(0)), Offset(size.width, y(0)), axis);
      }
      final base = y(zeroLine ? 0 : vMin);
      final line = Path();
      final fill = Path();
      var open = false;
      double lastX = 0;
      void closeRun() {
        if (open) {
          fill.lineTo(lastX, base);
          fill.close();
          open = false;
        }
      }

      for (var i = 0; i < n; i++) {
        final v = values[i];
        if (!v.isFinite) {
          closeRun();
          continue;
        }
        final px = x(timesMs[i]);
        final py = y(v);
        if (!open) {
          line.moveTo(px, py);
          fill.moveTo(px, base);
          fill.lineTo(px, py);
          open = true;
        } else {
          line.lineTo(px, py);
          fill.lineTo(px, py);
        }
        lastX = px;
      }
      closeRun();
      canvas.drawPath(fill, Paint()..color = fillColor);
      canvas.drawPath(
        line,
        Paint()
          ..color = curveColor
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2.5 * unit
          ..strokeJoin = StrokeJoin.round,
      );

      final mark = Paint()..color = markColor;
      for (
        var i = 0;
        i < math.min(eventTimesMs.length, eventValues.length);
        i++
      ) {
        final v = eventValues[i];
        if (!v.isFinite) continue;
        canvas.drawCircle(Offset(x(eventTimesMs[i]), y(v)), 4 * unit, mark);
      }
    }

    if (nowMs >= fromMs && nowMs <= toMs) {
      final nx = x(nowMs);
      canvas.drawLine(
        Offset(nx, 0),
        Offset(nx, plotH),
        Paint()
          ..color = nowColor
          ..strokeWidth = 2 * unit,
      );
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(TideGraphPainter old) => true;
}

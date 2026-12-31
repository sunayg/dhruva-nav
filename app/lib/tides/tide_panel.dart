// SPDX-License-Identifier: GPL-3.0-or-later

/// The station panel, top to bottom: name and distance (pinned, with MOB
/// and close), the height or speed now with the next turn, the day with its
/// curve and events, the folded time and units, source and disclaimer. All
/// numbers come from the engine; this file only shows them. Tides are
/// information, not an alarm.
///
/// With a time chosen on the time bar, the value, the next turn and the line
/// on the curve are for that time, and the panel says "not now".
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/chart_panel.dart';
import '../layout/places.dart';
import '../layout/wide.dart';
import '../mob/mob_scope.dart';
import '../theme.dart';
import '../widgets/dhruva_sheet.dart';
import '../widgets/fade_edge.dart';
import '../widgets/label_fit.dart';
import 'tide_layer.dart' show formatHeight, heightFactor;
import 'tide_prefs.dart';

const _msPerHour = 3600000;
const _tickEveryH = 6;

/// How often the value now is asked of the engine again.
const tideNowEvery = Duration(minutes: 1);

/// A value older than this is not shown any more, whatever the reason it
/// was not renewed.
const _tideNowOldest = Duration(minutes: 2);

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

/// "Wed 30 Dec", with the year only when it is not [thisYear].
String _dateText(DateTime d, int thisYear) =>
    '${_days[d.weekday - 1]} ${d.day} ${_months[d.month - 1]}'
    '${d.year == thisYear ? '' : ' ${d.year}'}';

/// "2 h 10 min".
String _until(int ms) {
  final m = math.max(0, (ms / 60000).round());
  return '${m > 59 ? '${m ~/ 60} h ' : ''}${m % 60} min';
}

String _kn(double v) => '${v.abs().toStringAsFixed(1)} kn';

/// Opens the panel for [id]. On a narrow window it is the panel over the
/// live chart. On a wide one without the sidebar, in Compact [openSide] puts
/// it beside the chart and in Comfortable it is a bottom sheet, never taller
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
  void Function(Rect sheet)? onCovers,
  ValueListenable<int?>? at,
}) {
  // Wide window: the panel opens in the sidebar, under a ‹ and the one MOB.
  final inSidebar = openSheetInSidebar<void>(
    context,
    (sheet) => TidePanel(
      api: api,
      stationId: id,
      prefs: prefs,
      at: at,
      onBack: () => Navigator.of(sheet).maybePop(),
    ),
    // The arrow goes in the panel's own header, beside the name.
    ownHeader: true,
  );
  if (inSidebar != null) return inSidebar;
  final inPanel = openSheetInChartPanel<void>(
    context,
    (sheet) => TidePanel(
      api: api,
      stationId: id,
      prefs: prefs,
      at: at,
      inChartPanel: true,
      mobInHeader: true,
      onClose: () => Navigator.of(sheet).pop(),
    ),
    ownHeader: true,
    bodyScrolls: true,
    // Beside the chart: room for the value and the curve side by side.
    sideWidth: DhruvaSizes.of(context).tideColumnsMin,
  );
  if (inPanel != null) return inPanel;
  final sizes = DhruvaSizes.of(context);
  if (sizes.isCompact) {
    openSide(id);
    return Future.value();
  }
  final media = MediaQuery.of(context);
  // On its side, with the strips beside it, the sheet may take all the
  // height under the status bar. With large text it opens as high as it goes.
  final side = isOnItsSide(context) && stripsBeside(context);
  final big = media.textScaler.scale(10) > 13;
  final maxHeight = side
      ? media.size.height - media.padding.top
      : media.size.height * sizes.sheetMaxScreenFraction;
  return showBesideStrips<void>(
    context: context,
    isScrollControlled: true,
    enableDrag: false, // the sheet's own drag scrolls the panel
    constraints: BoxConstraints(maxHeight: maxHeight),
    builder: (sheet) => DraggableScrollableSheet(
      expand: false,
      initialChildSize: side || big ? 1 : 0.75,
      // Its least height is the same however high it may go.
      minChildSize:
          0.4 * media.size.height * sizes.sheetMaxScreenFraction / maxHeight,
      maxChildSize: 1,
      builder: (context, scroll) => SheetCovers(
        onCovers: onCovers,
        child: TidePanel(
          api: api,
          stationId: id,
          prefs: prefs,
          at: at,
          scrollController: scroll,
          mobInHeader: true,
          onClose: () => Navigator.of(sheet).pop(),
        ),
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
    this.at,
  });

  final Widget child;
  final EngineApi api;
  final TidePrefsController prefs;
  final String? stationId;
  final VoidCallback onClose;

  /// The time chosen on the time bar; null while the chart is on now.
  final ValueListenable<int?>? at;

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
                at: at,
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
    this.at,
  });

  /// The width the chart and the panel share; the panel takes at most 60%.
  final double availableWidth;
  final EngineApi api;
  final TidePrefsController prefs;
  final String stationId;
  final VoidCallback onClose;
  final ValueListenable<int?>? at;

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
          at: at,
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
    this.onBack,
    this.scrollController,
    this.mobInHeader = false,
    this.inChartPanel = false,
    this.now,
    this.deviceOffset,
    this.at,
  });

  final EngineApi api;
  final String stationId;
  final TidePrefsController prefs;
  final VoidCallback? onClose;

  /// In the sidebar: a back arrow beside the name, which is then shown in
  /// full. There is no close button there.
  final VoidCallback? onBack;
  final ScrollController? scrollController;

  /// Put the MOB hold button in the header, as `showDhruvaSheet` does for
  /// every other sheet. Only for the bottom sheet: the side panel sits
  /// beside the chart, whose own button stays in view.
  final bool mobInHeader;

  /// In the panel over the live chart: the header drags it.
  final bool inChartPanel;

  /// The clock; tests set it. UTC.
  final DateTime Function()? now;

  /// The device zone's offset at a UTC time; tests set it.
  final Duration Function(DateTime utc)? deviceOffset;

  /// The time chosen on the time bar; null while the chart is on now.
  final ValueListenable<int?>? at;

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

  /// The value shown: for now, or for the chosen time [_nowFor]. Null before
  /// the first reply and after a failure.
  TideNowDto? _now;

  /// The chosen time the last reply was asked for; null if asked for now.
  int? _nowFor;
  bool _nowFailed = false;
  int _nowRequest = 0;

  /// The newest request whose reply was used.
  int _nowApplied = 0;

  /// Bumped when the panel turns to another station.
  int _station = 0;

  /// When the time bar last came back to now.
  int? _backAtNowMs;

  /// The shown day was not picked with the arrows: it moves at midnight.
  bool _followToday = true;
  bool _unfolded = false;
  Timer? _minute;
  late final AppLifecycleListener _lifecycle;

  /// What the panel over the chart opens high enough to show: down to the
  /// foot of the curve.
  final _first = GlobalKey();

  /// The curve's height as built, and what [_first] holds besides it.
  double _curve = 0;
  double _aboveCurve = 0;

  DateTime _nowUtc() => (widget.now ?? () => DateTime.now().toUtc())();

  int _deviceMs(int utcMs) {
    final at = DateTime.fromMillisecondsSinceEpoch(utcMs, isUtc: true);
    final off = widget.deviceOffset?.call(at) ?? at.toLocal().timeZoneOffset;
    return off.inMilliseconds;
  }

  int? get _chosen => widget.at?.value;

  /// The time the panel is about.
  DateTime _target() => switch (_chosen) {
    final ms? => DateTime.fromMillisecondsSinceEpoch(ms, isUtc: true),
    null => _nowUtc(),
  };

  @override
  void initState() {
    super.initState();
    _setDay(_target());
    widget.prefs.addListener(_prefsChanged);
    widget.at?.addListener(_chosenChanged);
    _load();
    _loadNow();
    _minute = Timer.periodic(tideNowEvery, (_) => _tick());
    // Timers sleep with the app.
    _lifecycle = AppLifecycleListener(onResume: _tick);
  }

  @override
  void didUpdateWidget(TidePanel old) {
    super.didUpdateWidget(old);
    if (old.prefs != widget.prefs) {
      old.prefs.removeListener(_prefsChanged);
      widget.prefs.addListener(_prefsChanged);
    }
    if (old.at != widget.at) {
      old.at?.removeListener(_chosenChanged);
      widget.at?.addListener(_chosenChanged);
      _chosenChanged();
    }
    if (old.stationId != widget.stationId || old.api != widget.api) {
      // Nothing of the old station stays, and its late replies are dropped.
      _station++;
      _now = null;
      _nowFor = null;
      _nowFailed = false;
      _result = null;
      _error = null;
      _followToday = true;
      _setDay(_target());
      _load();
      _loadNow();
    }
  }

  @override
  void dispose() {
    _minute?.cancel();
    _lifecycle.dispose();
    widget.prefs.removeListener(_prefsChanged);
    widget.at?.removeListener(_chosenChanged);
    _request++;
    super.dispose();
  }

  void _tick() {
    final nowMs = _nowUtc().millisecondsSinceEpoch;
    // A value for now ages. One for a chosen time does not, until the bar is
    // back at now and nothing newer has come.
    final since = _nowFor == null
        ? _now?.atMs
        : _chosen == null
        ? _backAtNowMs
        : null;
    // Also redraws what is past and where now is on the curve.
    setState(() {
      if (since != null && nowMs - since > _tideNowOldest.inMilliseconds) {
        _now = null;
      }
    });
    _loadNow();
    if (_followToday && _chosen == null && _toMs != 0 && nowMs >= _toMs) {
      final before = (_y, _m, _d);
      _setDay(_nowUtc());
      if (before != (_y, _m, _d)) _load();
    }
  }

  /// The time bar moved: read the value again and show the day of that time.
  void _chosenChanged() {
    final chosen = _chosen;
    if (chosen == null) _backAtNowMs = _nowUtc().millisecondsSinceEpoch;
    _followToday = true;
    var newDay = false;
    // Play moves often: nothing to work out while the day shown holds it.
    if (chosen == null || chosen < _fromMs || chosen >= _toMs) {
      final before = (_y, _m, _d);
      _setDay(_target());
      newDay = before != (_y, _m, _d);
    }
    if (newDay) {
      _load();
    } else {
      setState(() {});
    }
    _loadNow();
  }

  Future<void> _loadNow() async {
    final request = ++_nowRequest;
    final station = _station;
    final chosen = _chosen;
    final asked = chosen ?? _nowUtc().millisecondsSinceEpoch;
    TideNowDto? got;
    try {
      got = await widget.api.tideNow(widget.stationId, asked);
    } catch (e) {
      debugPrint('Tide now not read: $e');
    }
    // A reply carries its own time, so an older one may show while nothing
    // newer has: under Play a slow device still updates.
    if (!mounted || station != _station || request < _nowApplied) return;
    if (chosen == null &&
        _nowUtc().millisecondsSinceEpoch - asked >
            _tideNowOldest.inMilliseconds) {
      return;
    }
    _nowApplied = request;
    setState(() {
      _now = got;
      _nowFor = chosen;
      _nowFailed = got == null;
    });
  }

  /// Show the day, in the panel's zone, that holds [now] (a UTC time).
  void _setDay(DateTime now) {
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
      _followToday = true;
      _setDay(_target());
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
    _followToday = false;
    _load();
  }

  void _today() {
    _followToday = true;
    _setDay(_nowUtc());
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
      _fromMs = _toMs = 0;
      final (from, to) = _range();
      _fromMs = from;
      _toMs = to;
      final p = await widget.api.tidePrediction(widget.stationId, from, to);
      if (!mounted || request != _request) return;
      setState(() {
        _result = p;
        _times = p.pointsMs.inner;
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

  /// Offset in ms of the time shown at UTC time [ms]. [stationOffsetS] is
  /// the station's own offset then, from the engine.
  int _offsetMs(int ms, TideStationInfoDto? info, int? stationOffsetS) =>
      switch (_zone) {
        TideTimeZone.utc => 0,
        TideTimeZone.device => _deviceMs(ms),
        TideTimeZone.station =>
          (info?.zoneKnown ?? false) ? (stationOffsetS ?? 0) * 1000 : 0,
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
        return 'Times in station time'
            '${p == null ? '' : ' (${p.info.zone}, ${_offsetText(p.stationOffsetS * 1000)})'}';
    }
  }

  /// Asks the chart panel for the height of [_first], once it is laid out.
  /// More below fades the last row, so that goes on top of it.
  void _keepFirst() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final box = _first.currentContext?.findRenderObject();
      if (!mounted || box is! RenderBox || !box.hasSize) return;
      final above = box.size.height - _curve;
      if (_result != null && !_loading && above != _aboveCurve) {
        setState(() => _aboveCurve = above);
      }
      ChartPanelScope.keep(
        context,
        box.size.height + DhruvaSizes.of(context).tapFloor,
      );
    });
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(builder: _panel);

  Widget _panel(BuildContext context, BoxConstraints box) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    // Wide and low (a sheet on a phone on its side): the value on the left,
    // the day and its curve on the right. From the box given, not the screen.
    // Beside the chart the panel is as wide as was asked, less its handle.
    final sideways =
        box.maxHeight < sizes.shortScreen &&
        (widget.inChartPanel
            ? isOnItsSide(context) &&
                  box.maxWidth >= sizes.tideColumnsMin - sizes.tapFloor
            : box.maxWidth >= sizes.tideColumnsMin &&
                  box.maxWidth >= box.maxHeight * 1.5);
    final panel = widget.inChartPanel ? ChartPanelScope.maybeOf(context) : null;
    final colors = theme.extension<DhruvaColors>()!;
    final prefs = widget.prefs.value;
    final p = _result;
    final now = _now;
    final info = now?.info ?? p?.info;
    final isCurrent = info?.kind == TideStationKindDto.current;
    final body = theme.textTheme.bodyLarge;
    final small = theme.textTheme.bodyMedium;
    final strong = body?.copyWith(fontWeight: FontWeight.w700);
    final nowMs = _nowUtc().millisecondsSinceEpoch;
    final isToday = _fromMs <= nowMs && nowMs < _toMs;
    // Big text: stack what would not fit side by side.
    final big = MediaQuery.textScalerOf(context).scale(10) > 13;
    final line = BorderSide(color: theme.dividerColor);
    final zoneUnknown =
        _zone == TideTimeZone.station && info != null && !info.zoneKnown;
    final stationOffsetS = now?.next?.stationOffsetS ?? p?.stationOffsetS;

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

    /// Choices of one setting, in one row of equal parts.
    Widget choices(List<Widget> all) => big
        ? Wrap(spacing: sizes.gap, runSpacing: sizes.gap, children: all)
        : Row(
            children: [
              for (var i = 0; i < all.length; i++) ...[
                if (i > 0) SizedBox(width: sizes.gapSmall),
                Expanded(child: all[i]),
              ],
            ],
          );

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

    /// The value and the next turn, now or at the chosen time. No number
    /// without an answer from the engine.
    List<Widget> nowBlock() {
      if (now == null) {
        return [
          Padding(
            padding: EdgeInsets.symmetric(vertical: sizes.gap),
            child: _nowFailed
                ? Text(
                    'No prediction for ${_nowFor == null ? 'now' : 'this time'}',
                    style: theme.textTheme.titleLarge,
                  )
                : SizedBox(height: sizes.tideNowText),
          ),
        ];
      }
      final number = isCurrent
          ? _kn(now.value)
          : formatHeight(now.value, prefs.unit);
      final space = number.lastIndexOf(' ');
      final dir = now.directionDeg;
      final state = !isCurrent
          ? (now.rising ? 'Rising' : 'Falling')
          : now.slack
          ? 'Slack'
          : '${now.value > 0 ? 'Flood' : 'Ebb'}, '
                '${dir == null ? 'direction unknown' : _deg(dir)}';
      final next = now.next;
      // Without the station's offset a station time cannot be told.
      final timed =
          _zone != TideTimeZone.station ||
          stationOffsetS != null ||
          zoneUnknown;
      // What this reply was asked for, so a late one is never mislabelled.
      final chosen = _nowFor != null;
      final off = _offsetMs(now.atMs, info, stationOffsetS);
      final day = DateTime.fromMillisecondsSinceEpoch(
        now.atMs + off,
        isUtc: true,
      );
      final what = isCurrent ? 'Current' : 'Height';
      final clock = clockText(now.atMs, off);
      final when = chosen
          ? '$what${timed ? ' ${_days[day.weekday - 1]} $clock' : ''}, not now'
          : '$what now${timed ? ', $clock' : ''}';
      String? nextText;
      if (next != null) {
        final turn = switch (next.kind) {
          TideEventKindDto.high => 'High',
          TideEventKindDto.low => 'Low',
          TideEventKindDto.slack => 'Slack',
          TideEventKindDto.maxFlood => 'Max flood',
          TideEventKindDto.maxEbb => 'Max ebb',
        };
        final height = isCurrent || !next.value.isFinite
            ? ''
            : ' ${formatHeight(next.value, prefs.unit)}';
        final off = _offsetMs(next.tMs, info, next.stationOffsetS);
        final wait = _until(next.tMs - now.atMs);
        nextText =
            '$turn$height at ${clockText(next.tMs, off)}, '
            '${chosen ? '$wait later' : 'in $wait'}';
      }
      return [
        SizedBox(height: widget.inChartPanel ? sizes.gapSmall : sizes.gap),
        Wrap(
          spacing: sizes.sectionGap,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: [
            Text.rich(
              key: const Key('tideNowValue'),
              // Huge already: in the sheet it stops growing with a title, to
              // leave room for the curve.
              textScaler: widget.mobInHeader
                  ? MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.5)
                  : null,
              TextSpan(
                text: number.substring(0, space),
                style: theme.textTheme.displayMedium?.copyWith(
                  fontSize: sizes.tideNowText,
                  fontWeight: FontWeight.w700,
                  height: 1.1,
                  fontFeatures: const [FontFeature.tabularFigures()],
                ),
                children: [
                  TextSpan(
                    text: number.substring(space),
                    style: TextStyle(fontSize: sizes.tideNowUnit),
                  ),
                ],
              ),
            ),
            Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    if (!isCurrent) ...[
                      Icon(
                        now.rising ? Icons.arrow_upward : Icons.arrow_downward,
                        size: sizes.tideNowUnit,
                      ),
                      SizedBox(width: sizes.gapSmall),
                    ],
                    Flexible(
                      child: Text(
                        state,
                        key: const Key('tideNowState'),
                        style: theme.textTheme.titleMedium?.copyWith(
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                    ),
                  ],
                ),
                Text(
                  when,
                  style: chosen
                      ? small?.copyWith(
                          color: colors.warning,
                          fontWeight: FontWeight.bold,
                        )
                      : small,
                ),
              ],
            ),
          ],
        ),
        if (nextText != null)
          Padding(
            padding: EdgeInsets.only(top: sizes.gapSmall),
            child: Text(nextText, style: strong),
          ),
      ];
    }

    final events = <Widget>[];
    if (p != null && _error == null && !_loading) {
      for (var i = 0; i < p.events.length; i++) {
        final e = p.events[i];
        final off = _offsetMs(e.tMs, p.info, e.stationOffsetS);
        final label = switch (e.kind) {
          TideEventKindDto.high => 'High',
          TideEventKindDto.low => 'Low',
          TideEventKindDto.slack => 'Slack',
          TideEventKindDto.maxFlood => 'Max flood',
          TideEventKindDto.maxEbb => 'Max ebb',
        };
        final value = !e.value.isFinite || e.kind == TideEventKindDto.slack
            ? ''
            : isCurrent
            ? _kn(e.value)
            : formatHeight(e.value, prefs.unit);
        // Greyed once past, on today only.
        final past = isToday && e.tMs < nowMs;
        final style = body?.copyWith(
          fontSize: sizes.tideEventText,
          color: past ? colors.tidePast : null,
        );
        final name = Text(label, style: style);
        final time = Text(
          clockText(e.tMs, off),
          style: style?.copyWith(
            fontWeight: past ? FontWeight.w400 : FontWeight.w700,
            fontFeatures: const [FontFeature.tabularFigures()],
          ),
        );
        final amount = Text(value, textAlign: TextAlign.end, style: style);
        events.add(
          Padding(
            key: Key('tideEvent$i'),
            padding: EdgeInsets.symmetric(vertical: sizes.gapSmall / 2),
            child: big
                ? Wrap(spacing: sizes.gap, children: [name, time, amount])
                : Row(
                    crossAxisAlignment: CrossAxisAlignment.baseline,
                    textBaseline: TextBaseline.alphabetic,
                    children: [
                      Expanded(flex: 4, child: name),
                      Expanded(flex: 3, child: time),
                      Expanded(flex: 3, child: amount),
                    ],
                  ),
          ),
        );
      }
    }

    Widget graphOrMessage([double? given]) {
      var height = given ?? sizes.tideGraphHeight;
      if (given == null && panel != null) {
        // Lower where even a full panel would not hold it above the fade.
        final room = panel.fullRoom - _aboveCurve - sizes.tapFloor;
        height = math.max(
          sizes.tideGraphMin,
          math.min(
            math.min(height, room),
            MediaQuery.sizeOf(context).height * sizes.tideGraphShare,
          ),
        );
        _curve = height;
      }
      if (_loading) {
        // Never the old curve under the new date.
        return SizedBox(
          height: height,
          child: const Center(child: CircularProgressIndicator()),
        );
      }
      if (_error != null) {
        return Padding(
          padding: EdgeInsets.symmetric(vertical: sizes.gap),
          child: Text(_error!, style: body),
        );
      }
      if (p == null || _times.isEmpty || p.values.isEmpty) {
        return Padding(
          padding: EdgeInsets.symmetric(vertical: sizes.gap),
          child: Text('No predictions for this day', style: body),
        );
      }
      int offsetAt(int ms) {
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
        return _offsetMs(ms, p.info, near ?? p.stationOffsetS);
      }

      final chosen = _chosen;
      return SizedBox(
        key: const Key('tideGraph'),
        height: height,
        width: double.infinity,
        child: CustomPaint(
          painter: TideGraphPainter(
            timesMs: _times,
            values: p.values,
            fromMs: _fromMs,
            toMs: _toMs,
            nowMs: chosen ?? nowMs,
            nowLabel: chosen == null
                ? 'Now'
                : clockText(chosen, offsetAt(chosen)),
            // The dot only when the value held is of the line's time.
            nowValue: _nowFor == chosen && (chosen != null || isToday)
                ? now?.value
                : null,
            scaleFactor: isCurrent ? 1 : heightFactor(prefs.unit),
            scaleUnit: isCurrent
                ? 'kn'
                : prefs.unit == HeightUnit.feet
                ? 'ft'
                : 'm',
            ringColor: theme.colorScheme.surface,
            fontFamily: theme.textTheme.bodyMedium?.fontFamily,
            eventTimesMs: [for (final e in p.events) e.tMs],
            eventValues: [for (final e in p.events) e.value],
            zeroLine: isCurrent,
            colors: colors,
            axisColor: theme.colorScheme.onSurface,
            offsetMsAt: offsetAt,
          ),
        ),
      );
    }

    // From the engine with the value now; the day's answer until then.
    final dist = now != null ? now.distanceNm : p?.distanceNm;
    final bearing = now != null ? now.bearingDeg : p?.bearingDeg;
    final away = info == null
        ? null
        : dist != null && bearing != null && dist.isFinite && bearing.isFinite
        ? '${dist.toStringAsFixed(1)} nm, ${_deg(bearing)} from the boat'
        : 'Distance needs GPS';

    final back = widget.onBack;
    final showMob = widget.mobInHeader && MobScope.maybeOf(context) != null;
    final close = widget.onClose == null
        ? null
        : iconBtn(
            const Key('tidePanelClose'),
            Icons.close,
            'Close',
            widget.onClose!,
          );
    Widget header = Padding(
      padding: back == null
          ? EdgeInsets.fromLTRB(
              16,
              // Under the panel's handle there is room enough already.
              widget.inChartPanel
                  ? 0
                  : sideways || (big && widget.mobInHeader)
                  ? sizes.gapSmall
                  : 16,
              // MOB at the same place as in every panel.
              widget.inChartPanel ? sizes.gapSmall : 16,
              0,
            )
          : EdgeInsets.fromLTRB(
              sizes.pageHeaderPad,
              widget.inChartPanel ? 0 : sizes.pageHeaderPad,
              widget.inChartPanel ? sizes.gapSmall : sizes.pagePad,
              0,
            ),
      child: Row(
        crossAxisAlignment: big || back != null
            ? CrossAxisAlignment.start
            : CrossAxisAlignment.center,
        children: [
          if (back != null) ...[
            IconButton(
              key: const Key('backButton'),
              tooltip: 'Back',
              constraints: BoxConstraints.tightFor(
                width: sizes.button,
                height: sizes.button,
              ),
              onPressed: back,
              icon: const Icon(Icons.chevron_left),
            ),
            SizedBox(width: sizes.gapSmall),
          ],
          Expanded(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                // Big text: one line of the name, and the distance scrolls,
                // so the pinned header leaves the sheet some room even at
                // its least size.
                // In the sidebar the whole name; its text grows less,
                // as a sheet's title does, so it cannot fill the sidebar.
                if (back == null && !widget.mobInHeader)
                  Text(
                    info?.name ?? 'Tide or current station',
                    maxLines: big ? 1 : 2,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.titleLarge,
                  )
                else if (back == null)
                  // The sheet: two lines beside MOB and ✕, its text growing
                  // no more than a sheet's title.
                  MediaQuery.withClampedTextScaling(
                    maxScaleFactor: 1.5,
                    child: Text(
                      info?.name ?? 'Tide or current station',
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.titleLarge,
                    ),
                  )
                else
                  MediaQuery.withClampedTextScaling(
                    maxScaleFactor: 1.5,
                    child: Text(
                      info?.name ?? 'Tide or current station',
                      style: theme.textTheme.titleLarge,
                    ),
                  ),
                if (away != null && !big) Text(away, style: small),
              ],
            ),
          ),
          // Over the chart MOB is at the edge, as in every panel.
          if (widget.inChartPanel) ...[
            ?close,
            if (showMob) ...[
              SizedBox(width: sizes.gap),
              const MobHeaderButton(),
            ],
          ] else ...[
            if (showMob) ...[
              SizedBox(width: sizes.gapSmall),
              const MobHeaderButton(),
              SizedBox(width: sizes.gapSmall),
            ],
            ?close,
          ],
        ],
      ),
    );
    // The header stays while the rest scrolls, so MOB never scrolls away.
    // It is part of the scroll view: the sheet drags by it.
    final sheet = theme.bottomSheetTheme;
    final Widget ground = Material(
      key: const Key('tideHeader'),
      color: widget.inChartPanel
          ? colors.panel.withValues(alpha: 1)
          : widget.mobInHeader
          ? sheet.modalBackgroundColor ??
                sheet.backgroundColor ??
                theme.colorScheme.surfaceContainerLow
          : theme.colorScheme.surface,
      // The sheet's own top corners.
      borderRadius: widget.mobInHeader && !widget.inChartPanel
          ? const BorderRadius.vertical(top: Radius.circular(28))
          : null,
      child: Padding(
        padding: EdgeInsets.only(bottom: sizes.gapSmall),
        child: header,
      ),
    );
    // Outside the chart panel the handle is just the header.
    header = PinnedHeaderSliver(child: ChartPanelHandle(child: ground));

    // Today goes under the date where the two do not fit beside it.
    final todayUnder = big || (widget.inChartPanel && sideways);
    final today = Visibility(
      visible: !isToday,
      maintainSize: !todayUnder,
      maintainAnimation: !todayUnder,
      maintainState: !todayUnder,
      child: choice(const Key('tideToday'), 'Today', false, _today),
    );
    final present = [
      switch (_zone) {
        TideTimeZone.device => 'Device time',
        TideTimeZone.station => 'Station time',
        TideTimeZone.utc => 'UTC',
      },
      if (!isCurrent) prefs.unit == HeightUnit.feet ? 'feet' : 'metres',
    ].join(', ');

    void set(TidePrefs next) => widget.prefs.value = next;

    final value = <Widget>[
      if (away != null && big) Text(away, style: small),
      ...nowBlock(),
      if (zoneUnknown)
        Text('Station time zone unknown: times are UTC', style: strong),
    ];
    final dayRows = <Widget>[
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
              _dateText(DateTime.utc(_y, _m, _d), _nowUtc().year),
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
          if (!todayUnder) ...[SizedBox(width: sizes.gapSmall), today],
        ],
      ),
      if (todayUnder) Align(alignment: Alignment.center, child: today),
    ];

    /// The first view of [sideways]: the two columns, filling [height].
    Widget columns(double height) => Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Expanded(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: value,
          ),
        ),
        SizedBox(width: sizes.gapLarge),
        Expanded(
          child: SizedBox(
            height: height,
            child: Column(
              children: [
                ...dayRows,
                Expanded(
                  child: LayoutBuilder(
                    builder: (context, room) =>
                        ClipRect(child: graphOrMessage(room.maxHeight)),
                  ),
                ),
              ],
            ),
          ),
        ),
      ],
    );

    final upright = <Widget>[
      ...value,
      SizedBox(
        height: widget.inChartPanel
            ? sizes.gapSmall
            : big
            ? sizes.shortGap
            : sizes.gap,
      ),
      ...dayRows,
      graphOrMessage(),
    ];
    if (widget.inChartPanel && !sideways) _keepFirst();
    final rest = <Widget>[
      if (!sideways)
        // One box in the chart panel, so that its height can be read.
        if (widget.inChartPanel)
          Column(
            key: _first,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: upright,
          )
        else
          ...upright,
      SizedBox(height: sizes.gapSmall),
      ...events,
      SizedBox(height: sizes.gap),
      DecoratedBox(
        decoration: BoxDecoration(border: Border(top: line)),
        child: InkWell(
          key: const Key('tideTimeUnits'),
          onTap: () => setState(() => _unfolded = !_unfolded),
          child: ConstrainedBox(
            constraints: BoxConstraints(minHeight: sizes.button),
            child: Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
              child: Row(
                children: [
                  Expanded(
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          isCurrent ? 'Time' : 'Time and units',
                          style: strong,
                        ),
                        Text(present, style: small),
                      ],
                    ),
                  ),
                  Icon(_unfolded ? Icons.expand_less : Icons.expand_more),
                ],
              ),
            ),
          ),
        ),
      ),
      if (_unfolded) ...[
        choices([
          choice(
            const Key('tideZoneDevice'),
            'Device',
            prefs.zone == TideTimeZone.device,
            () => set(prefs.copyWith(zone: TideTimeZone.device)),
          ),
          choice(
            const Key('tideZoneStation'),
            'Station',
            prefs.zone == TideTimeZone.station,
            () => set(prefs.copyWith(zone: TideTimeZone.station)),
          ),
          choice(
            const Key('tideZoneUtc'),
            'UTC',
            prefs.zone == TideTimeZone.utc,
            () => set(prefs.copyWith(zone: TideTimeZone.utc)),
          ),
        ]),
        if (!isCurrent) ...[
          SizedBox(height: sizes.gap),
          choices([
            choice(
              const Key('tideUnitMetres'),
              'Metres',
              prefs.unit == HeightUnit.metres,
              () => set(prefs.copyWith(unit: HeightUnit.metres)),
            ),
            choice(
              const Key('tideUnitFeet'),
              'Feet',
              prefs.unit == HeightUnit.feet,
              () => set(prefs.copyWith(unit: HeightUnit.feet)),
            ),
          ]),
        ],
        if (!zoneUnknown) ...[
          SizedBox(height: sizes.gapSmall),
          Text(_zoneText(p), style: small),
        ],
      ],
      SizedBox(height: sizes.gap),
      if (info != null) ...[
        Text('Source file: ${info.sourceName}', style: small),
        Text('Data: ${_sourceShown(info.dataSource)}', style: small),
        if (info.referenceName != null)
          Text('Reference station: ${info.referenceName}', style: small),
      ],
      Text(
        'Predictions, not for primary navigation',
        style: small?.copyWith(fontWeight: FontWeight.w700),
      ),
    ];

    final list = CustomScrollView(
      controller: widget.scrollController,
      slivers: [
        header,
        if (sideways)
          SliverLayoutBuilder(
            builder: (context, c) => SliverPadding(
              padding: const EdgeInsets.symmetric(horizontal: 16),
              sliver: SliverToBoxAdapter(
                child: columns(
                  // All that is left under the pinned header.
                  math.max(
                    sizes.anchorDrawingMin,
                    c.viewportMainAxisExtent -
                        c.precedingScrollExtent -
                        sizes.gapSmall,
                  ),
                ),
              ),
            ),
          ),
        SliverPadding(
          // Under a ‹ it is a page: the words keep a page's margin.
          padding: EdgeInsets.fromLTRB(
            widget.onBack == null ? 16 : sizes.pagePad,
            0,
            widget.onBack == null ? 16 : sizes.pagePad,
            16,
          ),
          sliver: SliverList.list(children: rest),
        ),
      ],
    );
    if (!widget.inChartPanel) return list;
    // Not while low: the header is all that shows, and it must not fade.
    return FadeEdge(on: !(panel?.isLow ?? false), child: list);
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
    this.nowLabel = 'Now',
    this.nowValue,
    this.scaleFactor = 1,
    this.scaleUnit = '',
    this.ringColor,
    this.fontFamily,
  });

  final Int64List timesMs;
  final Float64List values;
  final int fromMs;
  final int toMs;

  /// Where the line is: now, or the chosen time, under [nowLabel].
  final int nowMs;
  final String nowLabel;
  final List<int> eventTimesMs;
  final List<double> eventValues;

  /// Currents: a zero line (slack) is drawn and always in range.
  final bool zeroLine;
  final DhruvaColors colors;
  final Color axisColor;

  /// The shift of the shown clock at a UTC time, for the hour labels.
  final int Function(int ms)? offsetMsAt;

  /// The value at [nowMs] from the engine, for the dot; none, no dot.
  final double? nowValue;

  /// The height scale: values times [scaleFactor], labelled [scaleUnit].
  final double scaleFactor;
  final String scaleUnit;

  /// Around the now dot, the ground colour.
  final Color? ringColor;

  /// The theme's font, for the words on the curve.
  final String? fontFamily;

  Color get gridColor => axisColor.withValues(alpha: 0.3);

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
    gridColor,
    ?ringColor,
  ];

  /// Round values of the height scale between [lo] and [hi], at most five.
  static (List<double>, int decimals) scaleTicks(double lo, double hi) {
    var step = 0.1;
    var decimals = 1;
    outer:
    for (var mag = 0.1; mag < 1e6; mag *= 10) {
      for (final k in const [1, 2, 5]) {
        step = mag * k;
        decimals = step < 1 ? 1 : 0;
        if ((hi - lo) / step <= 4) break outer;
      }
    }
    return (
      [for (var i = (lo / step).ceil(); i * step <= hi + 1e-9; i++) i * step],
      decimals,
    );
  }

  @override
  void paint(Canvas canvas, Size size) {
    if (size.width <= 0 || size.height <= 0 || toMs <= fromMs) return;
    final n = math.min(timesMs.length, values.length);
    final unit = size.height / 160; // line widths and text scale with height
    final plotH = math.max(1.0, size.height - 22 * unit);
    final top = math.min(18 * unit, plotH / 2); // room for "Now"

    TextPainter words(String text, {bool bold = false}) => TextPainter(
      text: TextSpan(
        text: text,
        style: TextStyle(
          color: axisColor,
          fontFamily: fontFamily,
          fontSize: 12 * unit,
          fontWeight: bold ? FontWeight.w700 : null,
        ),
      ),
      textDirection: TextDirection.ltr,
    )..layout();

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

    // The height scale, and the room its labels need.
    final labels = <(double, TextPainter)>[];
    if (haveData) {
      final (ticks, decimals) = scaleTicks(
        vMin * scaleFactor,
        vMax * scaleFactor,
      );
      for (final t in ticks) {
        // A current's ebb side is a speed too: no minus.
        final shown = (zeroLine ? t.abs() : t) + 0.0;
        final digits = t == 0 ? 0 : decimals;
        labels.add((
          t / scaleFactor,
          words('${shown.toStringAsFixed(digits)} $scaleUnit'.trim()),
        ));
      }
    }
    var left = 0.0;
    for (final (_, tp) in labels) {
      left = math.max(left, tp.width + 6 * unit);
    }
    left = math.min(left, size.width / 3);

    double x(int ms) =>
        left + (ms - fromMs) / (toMs - fromMs) * (size.width - left);
    double y(double v) => plotH - (v - vMin) / (vMax - vMin) * (plotH - top);

    canvas.save();
    canvas.clipRect(Offset.zero & size);

    final grid = Paint()
      ..color = gridColor
      ..strokeWidth = math.max(1, unit);
    for (final (v, tp) in labels) {
      canvas.drawLine(Offset(left, y(v)), Offset(size.width, y(v)), grid);
      tp.paint(canvas, Offset(0, y(v) - tp.height / 2));
    }

    // Hour ticks and labels.
    final axis = Paint()
      ..color = axisColor
      ..strokeWidth = math.max(1, unit);
    final hours = <(double, TextPainter)>[];
    for (var t = fromMs; t <= toMs; t += _tickEveryH * _msPerHour) {
      final tx = x(t);
      canvas.drawLine(Offset(tx, plotH), Offset(tx, plotH + 4 * unit), axis);
      final tp = words(clockText(t, offsetMsAt?.call(t) ?? 0));
      final lx = math.min(
        math.max(0.0, tx - tp.width / 2),
        math.max(0.0, size.width - tp.width),
      );
      hours.add((lx, tp));
    }
    // A narrow curve names fewer hours, so that no two touch.
    for (final i in labelsThatFit([
      for (final (lx, tp) in hours) (lx, tp.width),
    ], 4 * unit)) {
      hours[i].$2.paint(canvas, Offset(hours[i].$1, plotH + 4 * unit));
    }
    canvas.drawLine(Offset(left, plotH), Offset(size.width, plotH), axis);

    if (haveData) {
      if (zeroLine) {
        canvas.drawLine(Offset(left, y(0)), Offset(size.width, y(0)), axis);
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
        Offset(nx, top),
        Offset(nx, plotH),
        Paint()
          ..color = nowColor
          ..strokeWidth = 2 * unit,
      );
      final tp = words(nowLabel, bold: true);
      tp.paint(
        canvas,
        Offset(
          math.min(
            math.max(left, nx - tp.width / 2),
            math.max(0.0, size.width - tp.width),
          ),
          0,
        ),
      );
      final v = nowValue;
      if (haveData && v != null && v.isFinite) {
        final at = Offset(nx, y(v));
        final ring = ringColor;
        if (ring != null) {
          canvas.drawCircle(at, 7 * unit, Paint()..color = ring);
        }
        canvas.drawCircle(at, 5 * unit, Paint()..color = nowColor);
      }
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(TideGraphPainter old) => true;
}

/// A station's data source as shown: the agency, not the name of its web
/// service. The credits page keeps the full words.
String _sourceShown(String source) =>
    source.contains('CO-OPS') ? 'NOAA' : source;

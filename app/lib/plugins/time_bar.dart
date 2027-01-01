// SPDX-License-Identifier: GPL-3.0-or-later

/// The chart time and the bar that moves it (design
/// §5.3). The time lives in the engine; [ChartTimeController] only asks for
/// it and asks to change it. The bar shows while a field layer
/// or a time-based plugin layer is on. The boat, track, route and alarms
/// always stay at now: what moves is the fields, the timed layers, the tides
/// and what a tapped place says.
///
/// The engine's `set_chart_time` does nothing where there is no plugin
/// system. The controller therefore never assumes a change took: after each
/// one it reads the chart time back, and it stops playing if the time did
/// not move.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/wide.dart';
import '../theme.dart';
import '../widgets/label_fit.dart';
import 'panel_units.dart';
import 'field_format.dart';

/// Reads the field layers, the steps and the chart time, and moves the
/// chart time. One for the chart screen, which tells it to read again on the
/// plugin system's events.
class ChartTimeController extends ChangeNotifier {
  ChartTimeController({
    required this.api,
    this.playStep = const Duration(hours: 1),
    this.playEvery = const Duration(milliseconds: 500),
    int Function()? nowMs,
    this.place,
  }) : _nowMs = nowMs ?? (() => DateTime.now().millisecondsSinceEpoch) {
    _time = api.chartTime();
  }

  final EngineApi api;

  /// How much time one play tick moves (1 h, every 0.5 s).
  final Duration playStep;
  final Duration playEvery;
  final int Function() _nowMs;

  /// The field layers, as the engine had them at the last read.
  List<FieldLayerDto> fields = const [];

  /// The middle of the chart: where the data may have ended.
  final LatLonDto Function()? place;

  /// The plugins whose shown fields have no data at [time] there.
  List<FieldGapDto> gaps = const [];

  /// A time-based plugin layer is on.
  bool timedPlugin = false;

  /// The steps of the layers that are on, sorted.
  List<int> steps = const [];

  /// The chart time as the engine has it.
  ChartTimeDto get time => _shown;
  late ChartTimeDto _shown;
  set _time(ChartTimeDto t) {
    _shown = t;
    _chosen.value = t.isNow ? null : t.utcMs;
  }

  final _chosen = ValueNotifier<int?>(null);

  /// The UTC ms the chart was moved to; null while it is on now.
  ValueListenable<int?> get chosen => _chosen;
  bool playing = false;

  Timer? _play;
  Timer? _minute;
  int _gen = 0;
  bool _disposed = false;

  /// Some layer that moves with time is on: the bar shows.
  bool get visible => fields.any((f) => f.on_) || timedPlugin;

  /// The engine's clock, as far as the app can tell.
  int get nowMs => time.isNow ? time.utcMs : _nowMs();

  /// The steps' first and last, if there are any.
  int? get first => steps.isEmpty ? null : steps.first;
  int? get last => steps.isEmpty ? null : steps.last;

  /// The step before the time shown, if there is one.
  int? get previousStep {
    int? best;
    for (final s in steps) {
      if (s < time.utcMs - 1000) best = s;
    }
    return best;
  }

  /// The step after the time shown, if there is one.
  int? get nextStep {
    for (final s in steps) {
      if (s > time.utcMs + 1000) return s;
    }
    return null;
  }

  /// Read everything again. An older read that finishes late is dropped.
  Future<void> refresh() async {
    final gen = ++_gen;
    try {
      final f = await api.fieldLayers();
      final p = await api.pluginLayers();
      final s = await api.chartTimeSteps();
      if (_disposed || gen != _gen) return;
      fields = f;
      timedPlugin = p.any(
        (l) => l.on_ && l.timed && api.pluginOnChart(l.plugin),
      );
      steps = s;
      var t = api.chartTime();
      if (!visible) {
        // Nothing moves with time any more: the chart goes back to now, so
        // no later time is left behind where no bar can bring it back.
        _stopPlaying();
        if (!t.isNow) {
          api.setChartTime(null);
          t = api.chartTime();
        }
      }
      _time = t;
      _syncMinute();
      _findGaps();
      notifyListeners();
    } catch (e) {
      debugPrint('Could not read the field layers: $e');
    }
  }

  void _findGaps() {
    final at = place?.call();
    try {
      gaps = at == null || !fields.any((f) => f.on_)
          ? const []
          : api.fieldGaps(at.lat, at.lon, time.utcMs);
    } catch (e) {
      debugPrint('Could not read where the data ends: $e');
    }
  }

  /// The chart came to rest: the data there may end at another time.
  void readGaps() {
    final before = gaps;
    _findGaps();
    if (!listEquals(before, gaps)) notifyListeners();
  }

  void _syncMinute() {
    if (visible) {
      _minute ??= Timer.periodic(const Duration(minutes: 1), (_) {
        if (!playing) unawaited(refresh());
      });
    } else {
      _minute?.cancel();
      _minute = null;
    }
  }

  /// Ask for [ms] (null: now) and read back what the engine has. True if it
  /// took.
  bool _set(int? ms) {
    api.setChartTime(ms);
    final t = api.chartTime();
    final took = ms == null ? t.isNow : !t.isNow && t.utcMs == ms;
    _time = t;
    _findGaps();
    notifyListeners();
    return took;
  }

  /// Move to [ms], kept within the steps.
  void seek(int ms) {
    stopPlay();
    final a = first, b = last;
    if (a == null || b == null) return;
    _set(ms.clamp(a, b));
    _reread();
  }

  /// The rows again after a move by hand: at another time a layer may show
  /// another run (an older one where the newest has no data), and the
  /// row names the run shown. Not on every Play tick; at its end.
  void _reread() {
    if (!_disposed) unawaited(refresh());
  }

  void previous() {
    final s = previousStep;
    if (s != null) seek(s);
  }

  void next() {
    final s = nextStep;
    if (s != null) seek(s);
  }

  /// Back to now.
  void now() {
    stopPlay();
    _set(null);
    _reread();
  }

  void togglePlay() => playing ? stopPlay() : _startPlay();

  void _startPlay() {
    final a = first, b = last;
    if (a == null || b == null || a == b) return;
    // From the end, play starts again from the beginning.
    if (time.utcMs >= b && !_set(a)) return;
    playing = true;
    _play = Timer.periodic(playEvery, (_) => _tick());
    notifyListeners();
  }

  void _tick() {
    final b = last;
    if (b == null) return stopPlay();
    final want = time.utcMs + playStep.inMilliseconds;
    if (want >= b) {
      _set(b);
      return stopPlay();
    }
    if (!_set(want)) stopPlay();
  }

  void _stopPlaying() {
    _play?.cancel();
    _play = null;
    playing = false;
  }

  void stopPlay() {
    if (!playing) return;
    _stopPlaying();
    if (!_disposed) notifyListeners();
    _reread();
  }

  @override
  void dispose() {
    _disposed = true;
    _play?.cancel();
    _minute?.cancel();
    _chosen.dispose();
    super.dispose();
  }
}

/// What the bar says of the chart time.
String chartTimeText(ChartTimeDto time, PanelUnits units) => time.isNow
    ? '${dayTime(time.utcMs, units)}  now'
    : 'Showing ${dayTime(time.utcMs, units)}, not now';

/// The words for data that has ended (for example, "Buoys: no wind data
/// after Fri 12:00"), so that an empty chart is never read as calm.
String fieldGapText(FieldGapDto g, PanelUnits units) {
  final what = {
    for (final q in g.quantities)
      if (quantityName(q).isNotEmpty) quantityName(q).toLowerCase(),
  };
  return '${g.pluginName}: no ${what.isEmpty ? '' : '${what.join(' or ')} '}'
      'data ${g.before ? 'before' : 'after'} '
      '${dayTime(g.edgeMs.toInt(), units)}';
}

/// Where the slider's line is, as a part of its height, with the day names
/// under it.
const _trackAt = 0.36;

/// Which of the bar a [TimeBar] shows: all of it, or, for a phone on its
/// side, the lines and the time in one place and the slider in another.
enum TimeBarPart { all, line, slider }

/// The time bar: Previous, Next, Now, Play and a slider with day ticks. It
/// shows nothing while no time-based layer is on. It lives in the chart
/// page's column, above the instrument strip, so it covers no strip.
class TimeBar extends StatelessWidget {
  const TimeBar({
    super.key,
    required this.controller,
    required this.units,
    this.onGap,
    this.folded = false,
    this.onFold,
    this.part = TimeBarPart.all,
  });

  /// Only with [onFold]: the slider's row is put away.
  final bool folded;

  /// Makes the time's line a button that folds the slider away and back.
  final ValueChanged<bool>? onFold;

  final TimeBarPart part;

  final ChartTimeController controller;
  final PanelUnits units;

  /// What a tap on a plugin's line does; none where there is nowhere to go.
  final VoidCallback? Function(String plugin)? onGap;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: controller,
    builder: (context, _) {
      if (!controller.visible) return const SizedBox.shrink();
      final open = onFold == null || !folded;
      if (part == TimeBarPart.slider && !open) return const SizedBox.shrink();
      return _TimeBarBody(
        controller: controller,
        units: units,
        onGap: onGap,
        open: open,
        onFold: onFold,
        part: part,
      );
    },
  );
}

class _TimeBarBody extends StatelessWidget {
  const _TimeBarBody({
    required this.controller,
    required this.units,
    required this.onGap,
    required this.open,
    required this.onFold,
    required this.part,
  });

  /// The slider's row is shown.
  final bool open;
  final ValueChanged<bool>? onFold;
  final TimeBarPart part;

  final ChartTimeController controller;
  final PanelUnits units;
  final VoidCallback? Function(String plugin)? onGap;

  /// The line that says the data has ended.
  Widget _gapLine(BuildContext context, FieldGapDto g, Color caution) {
    final sizes = DhruvaSizes.of(context);
    final words = fieldGapText(g, units);
    final tap = onGap?.call(g.plugin);
    return InkWell(
      key: Key('fieldGap_${g.plugin}'),
      onTap: tap,
      child: ConstrainedBox(
        constraints: BoxConstraints(minHeight: sizes.tapFloor),
        child: Row(
          children: [
            Icon(Icons.warning_amber, color: caution),
            SizedBox(width: sizes.gapSmall),
            Expanded(
              child: Text(
                words,
                style: Theme.of(context).textTheme.titleMedium
                    ?.copyWith(color: caution, fontWeight: FontWeight.w800),
              ),
            ),
            // A tap opens the plugin's panel.
            if (tap != null) Icon(Icons.chevron_right, color: caution),
          ],
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final c = controller;
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final caution =
        theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.error;
    final isNow = c.time.isNow;
    final button = Size.square(sizes.timeBarButton);
    final style = IconButton.styleFrom(
      minimumSize: button,
      fixedSize: button,
      visualDensity: VisualDensity.standard,
      tapTargetSize: MaterialTapTargetSize.padded,
    );
    // In a wide window the arrows and Play are centred on the slider's line:
    // the line is at the buttons' middle, and the day names hang below.
    final level = isWide(context);
    final rowHeight = level
        ? sizes.timeBarButton * (1.5 - _trackAt)
        : sizes.timeBarButton;
    final text = chartTimeText(c.time, units);
    final line = theme.textTheme.titleMedium;
    // The whole time always shows. If it does not fit beside Now, it wraps
    // to a second line; it is never cut.
    final words = Wrap(
      crossAxisAlignment: WrapCrossAlignment.center,
      spacing: sizes.gapSmall,
      children: [
        Text(
          text,
          key: const Key('timeBarText'),
          style: isNow
              ? line
              : line?.copyWith(color: caution, fontWeight: FontWeight.bold),
        ),
        if (!isNow)
          Text(
            hoursFromNow(c.time.utcMs, c.nowMs),
            key: const Key('timeBarOffset'),
            style: line,
          ),
      ],
    );
    final timeLine = ConstrainedBox(
      // The same height with and without the Now button, so the bar does not
      // jump when the time moves off now.
      constraints: BoxConstraints(minHeight: sizes.timeBarButton),
      child: Row(
        children: [
          Expanded(child: onFold == null ? words : _foldButton(context, words)),
          if (!isNow)
            TextButton(
              key: const Key('timeBarNow'),
              style: TextButton.styleFrom(
                // The normal text colour of the mode: red in
                // Night, as strong as the other actions there.
                foregroundColor: theme.colorScheme.onSurface,
                minimumSize: Size(
                  sizes.timeBarButton * 1.5,
                  sizes.timeBarButton,
                ),
                visualDensity: VisualDensity.standard,
              ),
              onPressed: c.now,
              child: const Text('Now'),
            ),
        ],
      ),
    );
    return Material(
      key: Key(part == TimeBarPart.slider ? 'timeBarSliderPart' : 'timeBar'),
      color: theme.scaffoldBackgroundColor,
      child: ConstrainedBox(
        constraints: BoxConstraints(
          minHeight: part == TimeBarPart.all && open ? sizes.timeBarHeight : 0,
        ),
        child: Padding(
          padding: EdgeInsets.symmetric(horizontal: sizes.gapSmall),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (part != TimeBarPart.slider) ...[
                for (final g in c.gaps) _gapLine(context, g, caution),
                timeLine,
              ],
              if (part != TimeBarPart.line && open)
                SizedBox(
                  height: rowHeight,
                  child: Row(
                    crossAxisAlignment: level
                        ? CrossAxisAlignment.start
                        : CrossAxisAlignment.center,
                    children: [
                      SizedBox(
                        height: sizes.timeBarButton,
                        child: IconButton(
                          key: const Key('timeBarPrevious'),
                          tooltip: 'Previous step',
                          style: style,
                          icon: const Icon(Icons.chevron_left),
                          onPressed: c.previousStep == null ? null : c.previous,
                        ),
                      ),
                      Expanded(
                        child: _TimeSlider(
                          controller: c,
                          units: units,
                          height: rowHeight,
                          trackY: level
                              ? sizes.timeBarButton / 2
                              : sizes.timeBarButton * _trackAt,
                        ),
                      ),
                      SizedBox(
                        height: sizes.timeBarButton,
                        child: IconButton(
                          key: const Key('timeBarNext'),
                          tooltip: 'Next step',
                          style: style,
                          icon: const Icon(Icons.chevron_right),
                          onPressed: c.nextStep == null ? null : c.next,
                        ),
                      ),
                      SizedBox(
                        height: sizes.timeBarButton,
                        child: IconButton(
                          key: const Key('timeBarPlay'),
                          tooltip: c.playing ? 'Pause' : 'Play',
                          style: style,
                          icon: Icon(
                            c.playing ? Icons.pause : Icons.play_arrow,
                          ),
                          onPressed: c.first == c.last ? null : c.togglePlay,
                        ),
                      ),
                    ],
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }

  /// The time's line as a button for the slider: the whole width but Now's.
  Widget _foldButton(BuildContext context, Widget words) {
    final sizes = DhruvaSizes.of(context);
    return MergeSemantics(
      child: Semantics(
        button: true,
        expanded: open,
        child: Tooltip(
          message: open ? 'Hide slider' : 'Change time',
          child: InkWell(
            key: const Key('timeBarFold'),
            onTap: () => onFold!(open),
            child: ConstrainedBox(
              constraints: BoxConstraints(minHeight: sizes.timeBarButton),
              child: Row(
                children: [
                  Expanded(child: words),
                  SizedBox(width: sizes.gapSmall),
                  // Points the way the bar will go, as the instruments' does.
                  Icon(open ? Icons.expand_more : Icons.expand_less),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The slider: the data's span, a thumb at the chart time if the span has it,
/// a thin mark at now and a tick with its weekday at each midnight.
class _TimeSlider extends StatefulWidget {
  const _TimeSlider({
    required this.controller,
    required this.units,
    required this.height,
    required this.trackY,
  });

  final ChartTimeController controller;
  final PanelUnits units;

  /// The slider's height, and where its line is in it.
  final double height;
  final double trackY;

  @override
  State<_TimeSlider> createState() => _TimeSliderState();
}

class _TimeSliderState extends State<_TimeSlider> {
  /// While a finger is down: the time it points at (committed on lift).
  int? _drag;

  int? _at(double dx, double width, int a, int b) {
    if (width <= 0) return null;
    final f = (dx / width).clamp(0.0, 1.0);
    final ms = a + ((b - a) * f).round();
    // Whole minutes.
    return ms - ms % 60000;
  }

  @override
  Widget build(BuildContext context) {
    final c = widget.controller;
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final a = c.first, b = c.last;
    if (a == null || b == null || a == b) {
      return const SizedBox.shrink(key: Key('timeSlider'));
    }
    final shown = _drag ?? c.time.utcMs;
    final now = c.nowMs;
    final ticks = dayTicks(a, b, widget.units);
    return LayoutBuilder(
      builder: (context, box) {
        final w = box.maxWidth;
        return Semantics(
          slider: true,
          label: 'Chart time',
          value: dayTime(shown, widget.units),
          increasedValue: c.nextStep == null
              ? null
              : dayTime(c.nextStep!, widget.units),
          decreasedValue: c.previousStep == null
              ? null
              : dayTime(c.previousStep!, widget.units),
          onIncrease: c.nextStep == null ? null : c.next,
          onDecrease: c.previousStep == null ? null : c.previous,
          child: GestureDetector(
            key: const Key('timeSlider'),
            behavior: HitTestBehavior.opaque,
            onTapUp: (d) {
              final ms = _at(d.localPosition.dx, w, a, b);
              if (ms != null) c.seek(ms);
            },
            onHorizontalDragUpdate: (d) {
              final ms = _at(d.localPosition.dx, w, a, b);
              if (ms != null) setState(() => _drag = ms);
            },
            onHorizontalDragEnd: (_) {
              final ms = _drag;
              setState(() => _drag = null);
              if (ms != null) c.seek(ms);
            },
            onHorizontalDragCancel: () => setState(() => _drag = null),
            child: CustomPaint(
              size: Size(w, widget.height),
              painter: _SliderPainter(
                from: a,
                to: b,
                at: shown,
                now: now >= a && now <= b ? now : null,
                ticks: ticks,
                track: theme.colorScheme.outlineVariant,
                thumb: theme.colorScheme.primary,
                tickColour: theme.colorScheme.onSurface,
                nowColour:
                    theme.extension<DhruvaColors>()?.warning ??
                    theme.colorScheme.error,
                labelStyle: (theme.textTheme.labelSmall ?? const TextStyle())
                    .copyWith(color: theme.colorScheme.onSurface),
                height: widget.height,
                trackY: widget.trackY,
                radius: sizes.timeBarButton * 0.2,
                trackWidth: sizes.sliderTrackWidth,
                nowWidth: sizes.sliderNowWidth,
                tickWidth: sizes.sliderTickWidth,
                labelInset: sizes.sliderLabelInset,
              ),
            ),
          ),
        );
      },
    );
  }
}

class _SliderPainter extends CustomPainter {
  _SliderPainter({
    required this.from,
    required this.to,
    required this.at,
    required this.now,
    required this.ticks,
    required this.track,
    required this.thumb,
    required this.tickColour,
    required this.nowColour,
    required this.labelStyle,
    required this.height,
    required this.trackY,
    required this.radius,
    required this.trackWidth,
    required this.nowWidth,
    required this.tickWidth,
    required this.labelInset,
  });

  final int from;
  final int to;
  final int at;
  final int? now;
  final List<(int, String)> ticks;
  final Color track;
  final Color thumb;
  final Color tickColour;
  final Color nowColour;
  final TextStyle labelStyle;
  final double height;
  final double trackY;
  final double radius;
  final double trackWidth;
  final double nowWidth;
  final double tickWidth;
  final double labelInset;

  double _x(int ms, double w) => (ms - from) / (to - from) * w;

  @override
  void paint(Canvas canvas, Size size) {
    final w = size.width;
    canvas.drawLine(
      Offset(0, trackY),
      Offset(w, trackY),
      Paint()
        ..color = track
        ..strokeWidth = trackWidth
        ..strokeCap = StrokeCap.round,
    );
    final tickPaint = Paint()
      ..color = tickColour
      ..strokeWidth = tickWidth;
    for (final (ms, _) in ticks) {
      final x = _x(ms, w);
      canvas.drawLine(
        Offset(x, trackY - radius * 0.6),
        Offset(x, trackY + radius * 0.6),
        tickPaint,
      );
    }
    // On a narrow bar some days have no name, so that no two touch.
    final names = [
      for (final (_, name) in ticks)
        TextPainter(
          text: TextSpan(text: name, style: labelStyle),
          textDirection: TextDirection.ltr,
          maxLines: 1,
        )..layout(),
    ];
    final places = [
      for (final (i, p) in names.indexed)
        (
          (_x(ticks[i].$1, w) - p.width / 2)
              .clamp(0.0, math.max(0.0, w - p.width))
              .toDouble(),
          p.width,
        ),
    ];
    final gap = names.isEmpty ? 0.0 : names.first.height / 4;
    for (final i in labelsThatFit(places, gap)) {
      final p = names[i];
      p.paint(canvas, Offset(places[i].$1, height - p.height - labelInset));
    }
    final n = now;
    if (n != null) {
      final x = _x(n, w);
      canvas.drawLine(
        Offset(x, trackY - radius * 1.2),
        Offset(x, trackY + radius * 1.2),
        Paint()
          ..color = nowColour
          ..strokeWidth = nowWidth,
      );
    }
    // At a time the slider doesn't have (now, once the data has ended) there
    // is no thumb: on the last step it would say that the chart is there.
    if (at >= from && at <= to) {
      canvas.drawCircle(
        Offset(_x(at, w), trackY),
        radius,
        Paint()..color = thumb,
      );
    }
  }

  @override
  bool shouldRepaint(_SliderPainter o) =>
      o.from != from ||
      o.to != to ||
      o.at != at ||
      o.now != now ||
      !listEquals(o.ticks, ticks) ||
      o.track != track ||
      o.thumb != thumb ||
      o.labelStyle != labelStyle ||
      o.height != height ||
      o.trackY != trackY ||
      o.trackWidth != trackWidth ||
      o.nowWidth != nowWidth ||
      o.tickWidth != tickWidth ||
      o.labelInset != labelInset;
}

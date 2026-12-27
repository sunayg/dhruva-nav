// SPDX-License-Identifier: GPL-3.0-or-later

/// The full-screen man-overboard screen, over every page, as the anchor
/// alarm screen is. It is red on black at night (no white) and light on red
/// by day. Silence is full size; Clear MOB is small, away from it, and needs
/// a hold and a confirm.
library;

import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/ui_prefs.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart' show confirmDelete, errorText;
import '../widgets/simulator_banner.dart';
import 'hold_detector.dart';
import 'mob_button.dart';
import 'mob_text.dart';
import 'mob_watch.dart';

/// The MOB screen above every page, and the question that follows a clear.
/// Place it in the app's `builder`, after the anchor alarm overlay, so MOB
/// comes first.
class MobOverlay extends StatefulWidget {
  const MobOverlay({
    super.key,
    required this.mob,
    this.bearings,
    this.onPlaceByHand,
  });

  final MobWatch mob;
  final ValueListenable<BearingMode>? bearings;

  /// Start placing mark [id] by hand: shrink the screen and pick on the chart.
  final void Function(String id)? onPlaceByHand;

  @override
  State<MobOverlay> createState() => _MobOverlayState();
}

class _MobOverlayState extends State<MobOverlay> {
  /// What the last clear said, until the crew has answered it.
  MobClearReportDto? _report;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.mob,
    builder: (context, _) {
      if (widget.mob.active && widget.mob.showFullScreen) {
        // Its own Navigator: the confirm dialog needs one, and the app's
        // Navigator is below this overlay.
        return HeroControllerScope.none(
          child: Navigator(
            onGenerateRoute: (_) => PageRouteBuilder<void>(
              transitionDuration: Duration.zero,
              reverseTransitionDuration: Duration.zero,
              pageBuilder: (_, _, _) => MobScreen(
                mob: widget.mob,
                bearings: widget.bearings,
                onPlaceByHand: widget.onPlaceByHand,
                onCleared: (r) => setState(() => _report = r),
              ),
            ),
          ),
        );
      }
      final report = _report;
      if (report != null &&
          (report.resumeRouteName != null || report.skipped.isNotEmpty)) {
        return _ClearedPanel(
          mob: widget.mob,
          report: report,
          onDone: () => setState(() => _report = null),
        );
      }
      return const SizedBox.shrink();
    },
  );
}

/// The colours of an alarm screen, from the theme.
class _Look {
  _Look(BuildContext context)
    : colors = Theme.of(context).extension<DhruvaColors>()!,
      sizes = DhruvaSizes.of(context),
      text = Theme.of(context).textTheme;

  final DhruvaColors colors;
  final DhruvaSizes sizes;
  final TextTheme text;

  Color get bg => colors.alarmBackground;
  Color get fg => colors.alarmText;

  TextStyle get title =>
      text.headlineMedium!.copyWith(color: fg, fontWeight: FontWeight.w900);
  TextStyle get body => text.titleLarge!.copyWith(color: fg);
  TextStyle get notice =>
      text.titleLarge!.copyWith(color: fg, fontWeight: FontWeight.w900);
  TextStyle get label => text.titleMedium!.copyWith(color: fg);
  TextStyle get blockTitle =>
      text.headlineSmall!.copyWith(color: fg, fontWeight: FontWeight.w900);
  TextStyle get figure => TextStyle(
    color: fg,
    fontSize: sizes.mobFigure,
    fontWeight: FontWeight.w900,
    height: 1.1,
  );
  TextStyle get number => TextStyle(
    color: fg,
    fontSize: sizes.mobNumeral,
    fontWeight: FontWeight.w900,
    height: 1.1,
  );

  /// Silence: filled, so it is the one thing that stands out.
  ButtonStyle get silenceButton => FilledButton.styleFrom(
    backgroundColor: colors.alarmSilenceBackground,
    foregroundColor: colors.alarmSilenceText,
    minimumSize: Size(sizes.buttonMinWidth, sizes.alarmButton),
    side: BorderSide(
      color: colors.alarmSilenceBackground,
      width: sizes.noteBorder,
    ),
    textStyle: text.titleLarge!.copyWith(fontWeight: FontWeight.w900),
  );

  /// Chart: outlined, in the screen's own colours.
  ButtonStyle get chartButton => FilledButton.styleFrom(
    backgroundColor: bg,
    foregroundColor: fg,
    minimumSize: Size(sizes.buttonMinWidth, sizes.alarmButton),
    side: BorderSide(color: fg, width: sizes.noteBorder),
    textStyle: text.titleLarge!.copyWith(fontWeight: FontWeight.w900),
  );

  ButtonStyle button(double height) => FilledButton.styleFrom(
    backgroundColor: colors.alarmButtonBackground,
    foregroundColor: colors.alarmButtonText,
    minimumSize: Size(sizes.buttonMinWidth, height),
    side: BorderSide(color: colors.alarmButtonText, width: sizes.noteBorder),
    textStyle: text.titleLarge!.copyWith(fontWeight: FontWeight.w900),
  );
}

/// The frame all MOB screens share: banner, border, a scrolling body.
///
/// Narrow: [header] (a title, with [corner] at its right) above the body,
/// [pinned] below it. [wide] (a short, wide screen): two columns; the title
/// and body at the left, [corner] at the top of the right column and
/// [pinned] at its foot.
class _Frame extends StatelessWidget {
  const _Frame({
    super.key,
    required this.api,
    required this.children,
    this.header,
    this.corner,
    this.pinned,
    this.wide = false,
  });

  final EngineApi api;
  final List<Widget> children;

  /// Kept at the head of the screen, never scrolled away.
  final Widget? header;

  /// The hold button for a second mark, top right.
  final Widget? corner;

  /// Kept at the foot of the screen, never scrolled out of reach.
  final Widget? pinned;
  final bool wide;

  @override
  Widget build(BuildContext context) {
    final look = _Look(context);
    final edge = look.sizes.gapLarge * 1.5;
    Widget body() => Expanded(
      child: ListView(padding: EdgeInsets.all(edge), children: children),
    );
    final Widget content;
    if (wide) {
      content = Row(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (header case final h?)
                  Padding(
                    padding: EdgeInsets.fromLTRB(
                      edge,
                      look.sizes.gapLarge,
                      0,
                      0,
                    ),
                    child: h,
                  ),
                body(),
              ],
            ),
          ),
          SizedBox(
            width: look.sizes.sideStripWidth,
            child: Padding(
              padding: EdgeInsets.fromLTRB(
                0,
                look.sizes.gapLarge,
                edge,
                look.sizes.gapLarge,
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (corner case final c?)
                    Align(alignment: Alignment.topRight, child: c),
                  // If the window is too short for the block, it scrolls from
                  // the foot: Silence stays at the bottom.
                  if (pinned case final p?)
                    Expanded(
                      child: Align(
                        alignment: Alignment.bottomCenter,
                        child: SingleChildScrollView(reverse: true, child: p),
                      ),
                    ),
                ],
              ),
            ),
          ),
        ],
      );
    } else {
      content = Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (header != null || corner != null)
            Padding(
              padding: EdgeInsets.fromLTRB(edge, look.sizes.gapLarge, edge, 0),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(child: header ?? const SizedBox.shrink()),
                  if (corner case final c?) ...[
                    SizedBox(width: look.sizes.gapLarge),
                    c,
                  ],
                ],
              ),
            ),
          body(),
          if (pinned case final p?)
            Padding(
              padding: EdgeInsets.fromLTRB(edge, 0, edge, edge),
              child: p,
            ),
        ],
      );
    }
    return Material(
      color: look.bg,
      child: ValueListenableBuilder<bool>(
        valueListenable: api.simulating,
        builder: (context, simulating, _) => Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (simulating) const SimulatorBanner(),
            Expanded(
              child: SafeArea(
                top: !simulating,
                child: Container(
                  margin: EdgeInsets.all(look.sizes.gapSmall),
                  decoration: BoxDecoration(
                    border: Border.all(
                      color: look.fg,
                      width: look.sizes.noteBorder * 2,
                    ),
                  ),
                  child: content,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class MobScreen extends StatefulWidget {
  const MobScreen({
    super.key,
    required this.mob,
    this.bearings,
    this.onPlaceByHand,
    required this.onCleared,
  });

  final MobWatch mob;
  final ValueListenable<BearingMode>? bearings;
  final void Function(String id)? onPlaceByHand;

  /// Told the result of a clear that worked.
  final void Function(MobClearReportDto report) onCleared;

  @override
  State<MobScreen> createState() => _MobScreenState();
}

class _MobScreenState extends State<MobScreen> {
  Future<void> _askClear() async {
    final ok = await confirmDelete(
      context,
      title: 'Clear MOB?',
      body: 'The marks are kept as waypoints.',
      confirmLabel: 'Clear',
    );
    if (!ok || !mounted) return;
    final report = await widget.mob.clear();
    if (report != null) widget.onCleared(report);
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([widget.mob, ?widget.bearings]),
    builder: (context, _) => _content(context),
  );

  Widget _content(BuildContext context) {
    final look = _Look(context);
    final mob = widget.mob;
    final cause = mobAlarmCause(mob);
    // A sound that may still be on keeps Silence on the screen.
    final sounding = cause != null || mob.soundMayBeOn;
    final size = MediaQuery.sizeOf(context);
    final wide = size.width > size.height && isShortScreen(context);
    final title = Text('MAN OVERBOARD', style: look.title);
    // The hold button for a second mark: at the top, far from Silence,
    // Chart and Clear, and it never scrolls away.
    final corner = MobButton(onPressed: mob.press);
    return _Frame(
      key: const Key('mobScreen'),
      api: mob.api,
      wide: wide,
      header: title,
      corner: corner,
      pinned: sounding ? _alarmBlock(look, cause) : _chart(look),
      children: sounding
          ? _soundingChildren(look, cause)
          : _guidanceChildren(look),
    );
  }

  /// Chart: the one thing pinned once the alarm is silenced.
  Widget _chart(_Look look) => SizedBox(
    height: look.sizes.alarmButton,
    child: FilledButton(
      key: const Key('mobChartButton'),
      style: look.chartButton,
      onPressed: widget.mob.showChart,
      child: const Text('Chart'),
    ),
  );

  /// The cause, what it means, and Silence under it.
  Widget _alarmBlock(_Look look, MobAlarmCause? cause) {
    final words = mobCauseText(cause, widget.mob.state);
    return Container(
      key: const Key('mobAlarmBlock'),
      padding: EdgeInsets.all(look.sizes.gap),
      decoration: BoxDecoration(
        border: Border.all(color: look.fg, width: look.sizes.noteBorder),
        borderRadius: BorderRadius.circular(look.sizes.noticeRadius),
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            words.title,
            key: const Key('mobAlarmCause'),
            style: look.blockTitle,
          ),
          Text(words.line, style: look.label),
          SizedBox(height: look.sizes.gap),
          SizedBox(
            height: look.sizes.alarmButton,
            child: FilledButton(
              key: const Key('mobSilenceButton'),
              style: look.silenceButton,
              onPressed: widget.mob.silence,
              child: const Text('Silence'),
            ),
          ),
        ],
      ),
    );
  }

  Widget _error(_Look look, String e, {Key? key}) => Padding(
    padding: EdgeInsets.only(bottom: look.sizes.gapSmall),
    child: Text(e, key: key, style: look.notice),
  );

  Widget _arrow(_Look look, MobStateDto s, {required bool sounding}) {
    final arrow = mobArrow(s.guidance);
    if (arrow == null) return const SizedBox.shrink();
    return Column(
      children: [
        Center(
          child: Opacity(
            key: const Key('mobArrowDim'),
            opacity: mobGpsLost(s) ? mobDimOpacity : 1,
            child: MobArrow(angleDeg: arrow.angleDeg, sounding: sounding),
          ),
        ),
        if (arrow.northUp) Center(child: Text('North up', style: look.label)),
        SizedBox(height: look.sizes.gap),
      ],
    );
  }

  /// Bearing and distance (and elapsed, once silenced), one row each.
  Widget _figures(_Look look, MobStateDto s, {required bool elapsed}) {
    final g = s.guidance;
    final mode = widget.bearings?.value ?? BearingMode.trueOnly;
    return Opacity(
      key: const Key('mobFigures'),
      opacity: mobGpsLost(s) ? mobDimOpacity : 1,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _FigureRow(
            look: look,
            label: 'Bearing',
            lines: g == null ? ['—'] : mobBearingLines(g, mode),
          ),
          _FigureRow(
            look: look,
            label: 'Distance',
            lines: [g == null ? '—' : mobDistanceText(g.distanceNm)],
          ),
          if (elapsed)
            _FigureRow(
              look: look,
              label: 'Elapsed',
              lines: [mobElapsedText(s.elapsedS)],
            ),
        ],
      ),
    );
  }

  /// While the alarm sounds: the error line, every notice the block does
  /// not already say, and what guides.
  List<Widget> _soundingChildren(_Look look, MobAlarmCause? cause) {
    final mob = widget.mob;
    final repeated = mobCauseNotice(cause);
    return [
      if (mob.error case final e?)
        _error(look, e, key: const Key('mobScreenError')),
      for (final n in mobNotices(mob))
        if (n != repeated) _error(look, n),
      _arrow(look, mob.state, sounding: true),
      _figures(look, mob.state, elapsed: false),
    ];
  }

  /// Once silenced: the guidance screen.
  List<Widget> _guidanceChildren(_Look look) {
    final mob = widget.mob;
    final s = mob.state;
    final target = mobTarget(s);
    final shown = mobShownPosition(target);
    final gap = SizedBox(height: look.sizes.gapLarge);
    return [
      for (final n in mobNotices(mob))
        Padding(
          padding: EdgeInsets.only(bottom: look.sizes.gapSmall),
          child: Text(n, style: look.notice),
        ),
      if (mob.error case final e?)
        _error(look, e, key: const Key('mobScreenError')),
      _arrow(look, s, sounding: false),
      _figures(look, s, elapsed: true),
      if (shown != null) ...[
        gap,
        Text(mobPositionText(shown), style: look.body),
      ],
      if (target != null &&
          mobNeedsPlacing(s) &&
          widget.onPlaceByHand != null) ...[
        gap,
        OutlinedButton(
          key: const Key('mobPlaceButton'),
          style: look
              .button(look.sizes.smallButton)
              .copyWith(
                // A desktop's compact density must not take 8 px off the floor.
                visualDensity: VisualDensity.standard,
                backgroundColor: WidgetStatePropertyAll(look.bg),
                foregroundColor: WidgetStatePropertyAll(look.fg),
                side: WidgetStatePropertyAll(
                  BorderSide(color: look.fg, width: look.sizes.noteBorder),
                ),
              ),
          onPressed: () => widget.onPlaceByHand!(target.id),
          child: const Text('Place mark by hand'),
        ),
      ],
      if (s.marks.length > 1 && target != null) ...[
        gap,
        Text('Target: MOB ${target.number}', style: look.body),
        SizedBox(height: look.sizes.gapSmall),
        Wrap(
          spacing: look.sizes.gap,
          runSpacing: look.sizes.gap,
          children: [
            for (final m in s.marks)
              OutlinedButton(
                key: Key('mobTarget_${m.id}'),
                style: look
                    .button(look.sizes.smallButton)
                    .copyWith(
                      visualDensity: VisualDensity.standard,
                      backgroundColor: WidgetStatePropertyAll(
                        m.id == target.id ? look.fg : look.bg,
                      ),
                      foregroundColor: WidgetStatePropertyAll(
                        m.id == target.id ? look.bg : look.fg,
                      ),
                      side: WidgetStatePropertyAll(
                        BorderSide(
                          color: look.fg,
                          width: look.sizes.noteBorder,
                        ),
                      ),
                    ),
                onPressed: () => mob.setTarget(m.id),
                child: Text('MOB ${m.number}'),
              ),
          ],
        ),
      ],
      gap,
      Text('Marks where they went in — allow for drift', style: look.body),
      gap,
      Align(
        alignment: Alignment.centerLeft,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            _ClearButton(
              look: look,
              busy: widget.mob.clearing,
              onHold: _askClear,
            ),
            Padding(
              padding: EdgeInsets.only(top: look.sizes.gapSmall),
              child: Text('Hold 1 s, then confirm', style: look.label),
            ),
          ],
        ),
      ),
      // Space after it: scrolled to the end, Clear is still far from
      // Chart, so a stray tap or a long hold cannot reach it.
      SizedBox(height: look.sizes.gapLarge * 4),
    ];
  }
}

/// One figure: the label at the left, the number (or numbers) at the right.
class _FigureRow extends StatelessWidget {
  const _FigureRow({
    required this.look,
    required this.label,
    required this.lines,
  });

  final _Look look;
  final String label;
  final List<String> lines;

  @override
  Widget build(BuildContext context) => Padding(
    padding: EdgeInsets.only(bottom: look.sizes.gapSmall),
    child: Row(
      crossAxisAlignment: CrossAxisAlignment.center,
      children: [
        Text(label, style: look.label),
        SizedBox(width: look.sizes.gap),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [for (final l in lines) Text(l, style: look.figure)],
          ),
        ),
      ],
    ),
  );
}

/// Clear MOB: small, filled by a 1 s hold; a dialog follows.
class _ClearButton extends StatelessWidget {
  const _ClearButton({
    required this.look,
    required this.onHold,
    required this.busy,
  });

  final _Look look;
  final VoidCallback onHold;

  /// A clear is under way: the button is off, so it cannot be used twice.
  final bool busy;

  Widget _box(double fill, String label) => Container(
    key: const Key('mobClearButton'),
    constraints: BoxConstraints(
      minWidth: look.sizes.buttonMinWidth * 2,
      minHeight: look.sizes.smallButton,
    ),
    padding: EdgeInsets.symmetric(horizontal: look.sizes.gapLarge),
    alignment: Alignment.center,
    decoration: BoxDecoration(
      border: Border.all(color: look.fg, width: look.sizes.noteBorder),
      gradient: LinearGradient(
        colors: [look.fg.withValues(alpha: 0.4), look.bg],
        stops: [fill, fill],
      ),
    ),
    child: Text(label, style: look.text.titleMedium!.copyWith(color: look.fg)),
  );

  @override
  Widget build(BuildContext context) {
    if (busy) {
      return Semantics(
        button: true,
        enabled: false,
        label: 'Clearing MOB',
        excludeSemantics: true,
        child: _box(1, 'Clearing…'),
      );
    }
    return Semantics(
      button: true,
      label: 'Clear MOB: hold 1 s',
      onLongPress: onHold,
      excludeSemantics: true,
      child: HoldDetector(
        onHold: onHold,
        builder: (context, ring) => AnimatedBuilder(
          animation: ring,
          builder: (context, _) => _box(ring.value, 'Clear MOB'),
        ),
      ),
    );
  }
}

/// After a clear that worked: say what was not saved, and offer the route
/// back. It stays until answered, so a route is never dropped by accident.
class _ClearedPanel extends StatefulWidget {
  const _ClearedPanel({
    required this.mob,
    required this.report,
    required this.onDone,
  });

  final MobWatch mob;
  final MobClearReportDto report;
  final VoidCallback onDone;

  @override
  State<_ClearedPanel> createState() => _ClearedPanelState();
}

class _ClearedPanelState extends State<_ClearedPanel> {
  String? _error;

  void _answer(void Function() call, String what) {
    try {
      call();
    } catch (e) {
      setState(() => _error = 'Could not $what: ${errorText(e)}');
      return;
    }
    widget.onDone();
  }

  @override
  Widget build(BuildContext context) {
    final look = _Look(context);
    final api = widget.mob.api;
    final route = widget.report.resumeRouteName;
    final skipped = widget.report.skipped;
    Widget button(Key key, String label, VoidCallback onPressed) => Padding(
      padding: EdgeInsets.only(top: look.sizes.gapLarge),
      child: SizedBox(
        height: look.sizes.alarmButton,
        child: FilledButton(
          key: key,
          style: look.button(look.sizes.alarmButton),
          onPressed: onPressed,
          child: Text(label),
        ),
      ),
    );
    return _Frame(
      key: const Key('mobClearedPanel'),
      api: api,
      children: [
        Text('MOB cleared', style: look.title),
        if (skipped.isNotEmpty)
          Padding(
            padding: EdgeInsets.only(top: look.sizes.gapLarge),
            child: Text(
              'MOB ${skipped.join(', ')} had no position and was not saved.',
              style: look.notice,
            ),
          ),
        if (route != null) ...[
          Padding(
            padding: EdgeInsets.only(top: look.sizes.gapLarge),
            child: Text('Resume route $route?', style: look.title),
          ),
          if (_error != null)
            Padding(
              padding: EdgeInsets.only(top: look.sizes.gapLarge),
              child: Text(_error!, style: look.notice),
            ),
          button(
            const Key('resumeRouteButton'),
            'Resume',
            () => _answer(api.resumeSuspendedRoute, 'resume the route'),
          ),
          button(
            const Key('notNowButton'),
            'Not now',
            () => _answer(api.discardSuspendedRoute, 'drop the route'),
          ),
        ] else
          button(const Key('mobClearedOk'), 'OK', widget.onDone),
      ],
    );
  }
}

/// The big arrow to the target.
class MobArrow extends StatelessWidget {
  const MobArrow({super.key, required this.angleDeg, this.sounding = false});

  /// The smaller arrow, while the alarm sounds and the block takes room.
  final bool sounding;

  /// Clockwise from straight up, in degrees.
  final double angleDeg;

  @override
  Widget build(BuildContext context) {
    final look = _Look(context);
    final size = sounding ? look.sizes.mobArrowSounding : look.sizes.mobArrow;
    return Semantics(
      label: 'Arrow to the mark',
      child: SizedBox(
        key: const Key('mobArrow'),
        width: size,
        height: size,
        child: CustomPaint(
          painter: MobArrowPainter(
            color: look.fg,
            outline: look.bg,
            angleDeg: angleDeg,
          ),
        ),
      ),
    );
  }
}

class MobArrowPainter extends CustomPainter {
  const MobArrowPainter({
    required this.color,
    required this.outline,
    required this.angleDeg,
  });

  final Color color;
  final Color outline;
  final double angleDeg;

  @override
  void paint(Canvas canvas, Size size) {
    final r = size.shortestSide / 2;
    canvas.translate(size.width / 2, size.height / 2);
    canvas.rotate(angleDeg * math.pi / 180);
    // Head and a short tail, pointing up.
    final path = Path()
      ..moveTo(0, -r)
      ..lineTo(r * 0.62, -r * 0.1)
      ..lineTo(r * 0.22, -r * 0.1)
      ..lineTo(r * 0.22, r * 0.9)
      ..lineTo(-r * 0.22, r * 0.9)
      ..lineTo(-r * 0.22, -r * 0.1)
      ..lineTo(-r * 0.62, -r * 0.1)
      ..close();
    canvas.drawPath(path, Paint()..color = color);
    canvas.drawPath(
      path,
      Paint()
        ..color = outline
        ..style = PaintingStyle.stroke
        ..strokeWidth = r * 0.04
        ..strokeJoin = StrokeJoin.round,
    );
  }

  @override
  bool shouldRepaint(MobArrowPainter o) =>
      o.color != color || o.outline != outline || o.angleDeg != angleDeg;
}

/// The man-overboard symbol in the screen's colour, for the strip.
class MobMark extends StatelessWidget {
  const MobMark({super.key, required this.color, required this.size});

  final Color color;
  final double size;

  @override
  Widget build(BuildContext context) => SizedBox(
    width: size,
    height: size,
    child: CustomPaint(painter: MobSymbolPainter(color)),
  );
}

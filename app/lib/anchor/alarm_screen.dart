// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:flutter/rendering.dart' show RenderAbstractViewport;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/wide.dart';
import '../mob/mob_button.dart';
import '../theme.dart';
import '../widgets/side_strips.dart';
import '../widgets/simulator_banner.dart';
import 'anchor_sheet.dart' show anchorNotHereText;
import 'anchor_watch.dart';

/// The full-screen anchor alarm, over every page and dialog. It cannot be
/// swiped away: only the large Stop button silences it (and disarms).
/// While it sounds it shows where the boat is, from what the engine says:
/// no chart. After Stop it offers to watch again.
class AlarmOverlay extends StatelessWidget {
  const AlarmOverlay({
    super.key,
    required this.watch,
    required this.api,
    required this.mode,
    this.onMob,
  });

  final AnchorWatch watch;
  final EngineApi api;
  final ColourModeDto mode;

  /// Marks a man overboard. This screen shows its own MOB button for it,
  /// at the bottom right, away from Stop.
  final VoidCallback? onMob;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: watch,
    builder: (context, _) {
      if (!watch.showAlarmScreen) return const SizedBox.shrink();
      return _AlarmScreen(watch: watch, api: api, mode: mode, onMob: onMob);
    },
  );
}

class _AlarmScreen extends StatelessWidget {
  const _AlarmScreen({
    required this.watch,
    required this.api,
    required this.mode,
    this.onMob,
  });

  final AnchorWatch watch;
  final EngineApi api;
  final ColourModeDto mode;
  final VoidCallback? onMob;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    // The watch is off and quiet: an ordinary page, no longer an alarm.
    final off =
        watch.offerRearm &&
        !watch.sounding &&
        !watch.stopping &&
        !watch.stopFailed;
    // Night keeps red on black (bright red allowed here, no white); day
    // and dusk are white on red.
    final night = mode == ColourModeDto.night;
    final red = night ? const Color(0xFF000000) : const Color(0xFFB00000);
    final onRed = night ? const Color(0xFFFF2020) : const Color(0xFFFFFFFF);
    final bg = off ? theme.scaffoldBackgroundColor : red;
    final fg = off ? theme.colorScheme.onSurface : onRed;
    // No frame on that page, but its room stays.
    final border = off ? const Color(0x00000000) : onRed;
    // A large window: the drawing and figures grow and sit in its middle.
    final large = isLargeWindow(context);
    final scale = alarmScale(context);
    final centred = large && watch.sounding;
    final align = centred ? TextAlign.center : null;
    // A wide window after Stop: one narrow column of words and buttons.
    final oneColumn = !watch.sounding && isWide(context);
    final buttonBg = night ? const Color(0xFF000000) : const Color(0xFFFFFFFF);
    final buttonFg = night ? const Color(0xFFFF2020) : const Color(0xFFB00000);
    final big = TextStyle(
      color: fg,
      fontSize: 40 * (watch.sounding ? scale : 1),
      fontWeight: FontWeight.w900,
      height: 1.15,
    );
    final body = TextStyle(color: fg, fontSize: sizes.anchorText, height: 1.3);
    final strong = body.copyWith(fontWeight: FontWeight.w900);

    Widget button(
      Key key,
      String label,
      VoidCallback onPressed, {
      double height = 64,
    }) => Padding(
      padding: const EdgeInsets.only(top: 16),
      child: SizedBox(
        height: height,
        child: FilledButton(
          key: key,
          style: FilledButton.styleFrom(
            backgroundColor: buttonBg,
            foregroundColor: buttonFg,
            side: BorderSide(color: buttonFg, width: 3),
            textStyle: theme.textTheme.titleLarge!.copyWith(
              fontSize: height >= 80 ? 32 : 24,
              fontWeight: FontWeight.w900,
            ),
          ),
          onPressed: onPressed,
          child: Text(label, textAlign: TextAlign.center),
        ),
      ),
    );

    // A choice after Stop; grows with large text.
    Widget choice(Key key, String label, VoidCallback? onPressed) =>
        OutlinedButton(
          key: key,
          style: OutlinedButton.styleFrom(
            foregroundColor: fg,
            disabledForegroundColor: fg.withValues(alpha: _dimmed),
            minimumSize: Size(sizes.buttonMinWidth, sizes.alarmButton),
            side: BorderSide(
              color: onPressed == null ? fg.withValues(alpha: _dimmed) : fg,
              width: sizes.noteBorder,
            ),
            textStyle: theme.textTheme.titleLarge!.copyWith(
              fontSize: sizes.anchorText,
              fontWeight: FontWeight.w900,
            ),
          ),
          onPressed: onPressed,
          child: Text(label, textAlign: TextAlign.center),
        );

    // What a choice does, with its button beside it, or under it where
    // the words would have no room.
    Widget pick(String title, String why, Widget action) {
      final words = Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(title, style: strong),
          Text(why, style: body.copyWith(fontSize: sizes.anchorSmallText)),
        ],
      );
      final least =
          sizes.anchorPickBeside * MediaQuery.textScalerOf(context).scale(1);
      return Padding(
        padding: EdgeInsets.only(top: sizes.gapLarge),
        child: LayoutBuilder(
          builder: (context, c) => !oneColumn && c.maxWidth >= least
              ? Row(
                  children: [
                    Expanded(child: words),
                    SizedBox(width: sizes.gap),
                    action,
                  ],
                )
              : Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    words,
                    SizedBox(height: sizes.gapSmall),
                    action,
                  ],
                ),
        ),
      );
    }

    Widget line(String text, [TextStyle? style]) => Padding(
      padding: EdgeInsets.only(top: sizes.gap),
      child: Text(text, style: style ?? body, textAlign: align),
    );

    final alarm = watch.alarm;
    final outsideNow = alarm == watch.state ? watch.outsideM : null;
    final detail = alarm == null
        ? null
        : alarmDetail(alarm, outsideM: outsideNow);
    final radius = watch.stoppedConfig?.radiusM;
    final limit = radius != null && radius.isFinite ? radius : defaultRadiusM;
    final fromStopped = off ? watch.boatFromStoppedM : null;
    final picks = !watch.sounding && !watch.stopping && watch.offerRearm;

    final children = <Widget>[
      if (watch.sounding) ...[
        Text(
          alarm != null && alarm.isAlarm
              ? alarmTitle(alarm, outsideM: outsideNow)
              // Not monitored: nothing else to say.
              : watch.alarmText,
          style: big,
          textAlign: align,
        ),
        if (detail != null) line(detail),
        // The alarm is latched; say when the engine now reports otherwise.
        if (alarm != null && watch.state.kind != alarm.kind)
          line(
            watch.state.kind == AnchorStateKind.watching && watch.positionOld
                ? 'Now: Waiting for GPS…'
                : 'Now: ${watch.statusText}',
          ),
      ] else if (watch.stopping) ...[
        // Not gone yet: the screen stays until the stop has answered.
        Text('Stopping…', style: big),
      ] else if (watch.stopFailed) ...[
        // Never "off" alone while the tone may still be playing.
        Text('SOUND MAY STILL BE ON', style: big),
        if (watch.offerRearm)
          line(
            'The anchor watch is off. Nothing will wake you until you start '
            'it again.',
          ),
      ] else if (watch.offerRearm) ...[
        Text('Anchor watch is off', style: big),
        line(
          watch.allowedHere
              ? 'Nothing will wake you until you start it again.'
              : anchorNotHereText,
          strong,
        ),
      ],
      // Before the drawing and the choices, and scrolled to when new.
      for (final (i, err) in [watch.soundError, watch.alarmScreenError].indexed)
        if (err != null)
          _ErrorLine(key: ValueKey((i, err)), text: err, style: strong),
      if (watch.sounding)
        _WhereTheBoatIs(
          watch: watch,
          fg: fg,
          bg: bg,
          large: large,
          scale: scale,
        ),
      if (picks && watch.allowedHere) ...[
        if (watch.stoppedConfig != null)
          pick(
            'Anchor has not moved',
            fromStopped != null && fromStopped > limit
                ? 'The boat is ${fromStopped.round()} m from it, over your '
                      '${limit.round()} m limit, so the alarm sounds again.'
                : 'Watch the old place again, ${limit.round()} m limit.',
            choice(
              const Key('rearmSameButton'),
              'Same spot',
              watch.rearmSameSpot,
            ),
          ),
        pick(
          'You have anchored again',
          watch.hasPosition
              ? 'Watch from where the boat is now, ${limit.round()} m limit.'
              : 'Needs a GPS position first.',
          choice(
            const Key('rearmHereButton'),
            'New spot',
            watch.hasPosition ? watch.rearmHere : null,
          ),
        ),
      ],
      // Not while the sound may still be on, unless Stop has failed again
      // and again: then the user must not be trapped here.
      if (!watch.sounding &&
          !watch.stopping &&
          (!watch.stopFailed || watch.mayCloseAnyway)) ...[
        if (watch.stopFailed) line('The sound may still be on.', strong),
        Padding(
          padding: EdgeInsets.only(top: sizes.gapLarge),
          child: choice(
            const Key('closeAlarmButton'),
            !watch.stopFailed && watch.offerRearm && watch.allowedHere
                ? 'Leave off'
                : 'Close',
            watch.closeAlarmScreen,
          ),
        ),
      ],
    ];

    return Material(
      key: const Key('alarmScreen'),
      color: bg,
      // The banner keeps clear of the status bar itself; without it the
      // alarm text must.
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
                  margin: const EdgeInsets.all(8),
                  decoration: BoxDecoration(
                    border: Border.all(color: border, width: 6),
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      // On a short screen the lines may run below the fold
                      // (Close among them): the cue says there is more.
                      Expanded(
                        child: LayoutBuilder(
                          builder: (context, area) {
                            Widget page = Column(
                              mainAxisAlignment: centred
                                  ? MainAxisAlignment.center
                                  : MainAxisAlignment.start,
                              crossAxisAlignment: CrossAxisAlignment.stretch,
                              children: children,
                            );
                            if (oneColumn) {
                              page = Center(
                                child: ConstrainedBox(
                                  constraints: BoxConstraints(
                                    maxWidth: sizes.choiceColumn,
                                  ),
                                  child: page,
                                ),
                              );
                            }
                            page = Padding(
                              padding: EdgeInsets.symmetric(
                                horizontal: sizes.gapLarge,
                                vertical: sizes.gapSmall,
                              ),
                              child: page,
                            );
                            if (large) {
                              page = ConstrainedBox(
                                constraints: BoxConstraints(
                                  minHeight: area.maxHeight,
                                ),
                                child: page,
                              );
                            }
                            return ScrollWithCue(
                              // The page after Stop starts at its top.
                              key: ValueKey(off),
                              // Too short for the bar while it sounds: it
                              // would lie over the figures. The scroll bar
                              // still shows there is more.
                              showCue:
                                  !watch.sounding ||
                                  MediaQuery.sizeOf(context).height >=
                                      sizes.shortScreen,
                              background: fg,
                              foreground: bg,
                              child: page,
                            );
                          },
                        ),
                      ),
                      // Stop is pinned: on a short screen it never scrolls
                      // out of reach. Also after a stop that failed: the
                      // sound may still be on. Not while a stop is in
                      // flight (it is bounded and answers either way).
                      if (watch.sounding ||
                          (watch.stopFailed && !watch.stopping))
                        Padding(
                          padding: const EdgeInsets.fromLTRB(24, 0, 24, 16),
                          child: button(
                            const Key('stopAlarmButton'),
                            'Stop alarm',
                            watch.stopAlarm,
                            height: isShortScreen(context) ? 56 : 96,
                          ),
                        ),
                    ],
                  ),
                ),
              ),
            ),
            // The MOB button sits at the bottom right, away from Stop, so a
            // hold on Stop can never mark a MOB.
            if (onMob != null)
              SafeArea(
                top: false,
                child: Padding(
                  padding: EdgeInsets.all(sizes.gap),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(
                          'Man overboard: hold 1 s',
                          textAlign: TextAlign.end,
                          style: TextStyle(
                            color: fg,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ),
                      SizedBox(width: sizes.gap),
                      // No Overlay above this screen: no hover tooltip.
                      MobButton(onPressed: onMob!, tooltip: false),
                    ],
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// How strongly an old place, or a button that is off, is drawn.
const _dimmed = 0.5;

/// An error, scrolled into view when it first shows: it may come while the
/// screen is scrolled down to the buttons.
class _ErrorLine extends StatefulWidget {
  const _ErrorLine({super.key, required this.text, required this.style});

  final String text;
  final TextStyle style;

  @override
  State<_ErrorLine> createState() => _ErrorLineState();
}

class _ErrorLineState extends State<_ErrorLine> {
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) => _show());
  }

  /// Scroll just far enough that the line stands clear of the "More below"
  /// bar at the foot, and never past its own top.
  void _show() {
    if (!mounted) return;
    final box = context.findRenderObject();
    final position = Scrollable.maybeOf(context)?.position;
    if (box == null || position == null) return;
    final viewport = RenderAbstractViewport.maybeOf(box);
    if (viewport == null) return;
    final top = viewport.getOffsetToReveal(box, 0).offset;
    final foot =
        viewport.getOffsetToReveal(box, 1).offset +
        DhruvaSizes.of(context).tapFloor;
    final to = math.min(math.max(position.pixels, foot), top);
    position.jumpTo(
      to.clamp(position.minScrollExtent, position.maxScrollExtent),
    );
  }

  @override
  Widget build(BuildContext context) => Padding(
    padding: EdgeInsets.only(top: DhruvaSizes.of(context).gap),
    child: Text(widget.text, style: widget.style),
  );
}

/// The drawing of the boat by the anchor, the words for it and the
/// figures. Only what the engine says: a value it does not give is left
/// out, and one that is not current is dimmed and named as the last.
class _WhereTheBoatIs extends StatelessWidget {
  const _WhereTheBoatIs({
    required this.watch,
    required this.fg,
    required this.bg,
    required this.large,
    required this.scale,
  });

  final AnchorWatch watch;
  final Color fg;
  final Color bg;

  /// A large window: centred, and grown by [scale].
  final bool large;
  final double scale;

  static double? _finite(double? v) => v != null && v.isFinite ? v : null;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final state = watch.state;
    // Fixes back outside while the engine holds its alarm: the newer
    // distance, which has no bearing of its own.
    final outside = _finite(watch.outsideM);
    final distance = outside ?? _finite(state.distanceM);
    final bearing = outside == null ? _finite(state.bearingDeg) : null;
    final limit = switch (_finite(watch.config?.radiusM)) {
      final r? when r > 0 => r,
      _ => null,
    };
    final live =
        !watch.monitorLost &&
        !watch.positionOld &&
        (outside != null ||
            state.kind == AnchorStateKind.dragging ||
            state.kind == AnchorStateKind.watching);

    final screen = MediaQuery.sizeOf(context);
    // A phone held sideways: the figures go first.
    final short = screen.height < sizes.shortScreen;
    // A wide window: the drawing and the figures side by side.
    final wide = !short && screen.width >= sizes.anchorColumnsMin;

    Widget figure(String label, double m, {bool old = false}) {
      final column = Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            label,
            style: TextStyle(
              color: fg,
              fontSize: sizes.instrumentLabel * scale,
              fontWeight: FontWeight.w700,
            ),
          ),
          Text(
            '${m.round()} m',
            style: TextStyle(
              color: fg,
              fontSize: (wide ? sizes.mobNumeral : sizes.mobFigure) * scale,
              fontWeight: FontWeight.w900,
              height: 1.1,
              fontFeatures: const [FontFeature.tabularFigures()],
            ),
          ),
        ],
      );
      return old ? Opacity(opacity: _dimmed, child: column) : column;
    }

    final figures = Wrap(
      alignment: wide ? WrapAlignment.start : WrapAlignment.spaceBetween,
      // Clear space between the two in a wide window.
      spacing: isWide(context)
          ? sizes.sectionGap * 2 * scale
          : sizes.sectionGap,
      runSpacing: sizes.gapSmall,
      children: [
        if (distance != null)
          figure(live ? 'From anchor' : 'Last distance', distance, old: !live),
        if (limit != null) figure('Your limit', limit),
      ],
    );

    Widget? picture;
    if (distance != null || bearing != null) {
      var side = math.min(
        sizes.anchorDrawing,
        math.max(sizes.anchorDrawingMin, screen.height * (wide ? 0.35 : 0.2)),
      );
      if (large) {
        side = math.max(
          side,
          math.min(
            sizes.anchorDrawing * scale,
            screen.height * alarmDrawingShare,
          ),
        );
      }
      final words = TextStyle(
        color: fg,
        fontSize: sizes.anchorText * scale,
        fontWeight: FontWeight.w900,
      );
      picture = Column(
        children: [
          Text(
            'North',
            style: words.copyWith(fontSize: sizes.anchorSmallText * scale),
          ),
          Semantics(
            label: 'The boat and the anchor',
            child: SizedBox.square(
              dimension: side,
              child: CustomPaint(
                key: const Key('anchorDrawing'),
                painter: AnchorPicturePainter(
                  distanceM: distance,
                  bearingDeg: bearing,
                  limitM: limit,
                  dimmed: !live,
                  fg: fg,
                  bg: bg,
                  line: sizes.noteBorder * scale,
                  dashOn: sizes.dashOn * scale,
                  dashOff: sizes.dashOff * scale,
                ),
              ),
            ),
          ),
          if (distance != null && bearing != null)
            Text(
              live
                  ? 'Boat is ${anchorDirection(bearing)} of the anchor'
                  : 'Last seen ${anchorDirection(bearing)} of the anchor',
              textAlign: TextAlign.center,
              style: words,
            ),
        ],
      );
    }

    return Padding(
      padding: EdgeInsets.only(top: sizes.gapSmall),
      child: picture == null
          ? (large ? Center(child: figures) : figures)
          : large
          ? Row(
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                Flexible(child: picture),
                SizedBox(width: sizes.sectionGap * 3 * scale),
                Flexible(child: figures),
              ],
            )
          : wide
          ? Row(
              children: [
                Expanded(child: picture),
                SizedBox(width: sizes.sectionGap),
                Expanded(child: figures),
              ],
            )
          : Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                // A short screen has room for one of them: the figures.
                if (short) figures else picture,
                SizedBox(height: sizes.gapSmall),
                if (short) picture else figures,
              ],
            ),
    );
  }
}

/// North up: the anchor in the middle, the limit as a dashed ring, and the
/// boat with a line to it. With no distance or no bearing there is no
/// boat: never one at a guessed place. A boat far outside is drawn at the
/// edge.
class AnchorPicturePainter extends CustomPainter {
  const AnchorPicturePainter({
    required this.distanceM,
    required this.bearingDeg,
    required this.limitM,
    required this.dimmed,
    required this.fg,
    required this.bg,
    required this.line,
    required this.dashOn,
    required this.dashOff,
  });

  final double? distanceM;

  /// From the anchor to the boat, degrees true.
  final double? bearingDeg;
  final double? limitM;

  /// The boat's place is not current.
  final bool dimmed;
  final Color fg;
  final Color bg;
  final double line;
  final double dashOn;
  final double dashOff;

  bool get showsBoat => distanceM != null && bearingDeg != null;

  /// A drawing that fails must never take the alarm screen down.
  @override
  void paint(Canvas canvas, Size size) {
    try {
      _draw(canvas, size);
    } catch (e) {
      debugPrint('Anchor drawing failed: $e');
    }
  }

  void _draw(Canvas canvas, Size size) {
    final c = size.center(Offset.zero);
    final r = size.shortestSide / 2;
    final ring = r * 0.64;
    final stroke = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = line
      ..strokeCap = StrokeCap.round
      ..color = fg;

    final limit = limitM;
    if (limit != null) {
      final dashes = math.max(8, 2 * math.pi * ring ~/ (dashOn + dashOff));
      final step = 2 * math.pi / dashes;
      final rect = Rect.fromCircle(center: c, radius: ring);
      for (var i = 0; i < dashes; i++) {
        canvas.drawArc(
          rect,
          i * step,
          step * dashOn / (dashOn + dashOff),
          false,
          stroke,
        );
      }
    }

    final boat = r * 0.16;
    final distance = distanceM;
    final bearing = bearingDeg;
    if (distance != null && bearing != null) {
      final colour = dimmed ? fg.withValues(alpha: _dimmed) : fg;
      final out = limit == null
          ? ring
          : math.min(distance / limit * ring, r - boat);
      final rad = bearing * math.pi / 180;
      final at = c + Offset(math.sin(rad), -math.cos(rad)) * out;
      canvas.drawLine(c, at, stroke..color = colour);
      // A hull with its bow to the anchor, as a boat lies to it.
      canvas.save();
      canvas.translate(at.dx, at.dy);
      canvas.rotate(rad + math.pi);
      final hull = Path()
        ..moveTo(0, -boat)
        ..quadraticBezierTo(boat * 0.8, -boat * 0.2, boat * 0.5, boat * 0.8)
        ..lineTo(-boat * 0.5, boat * 0.8)
        ..quadraticBezierTo(-boat * 0.8, -boat * 0.2, 0, -boat)
        ..close();
      canvas.drawPath(hull, Paint()..color = colour);
      canvas.restore();
    }

    // The anchor, over the line's end.
    final a = r * 0.14;
    stroke.color = fg;
    canvas.drawCircle(c, a, Paint()..color = bg);
    canvas.drawCircle(c + Offset(0, -a * 0.7), a * 0.25, stroke);
    canvas.drawLine(c + Offset(0, -a * 0.45), c + Offset(0, a), stroke);
    canvas.drawLine(
      c + Offset(-a * 0.5, -a * 0.1),
      c + Offset(a * 0.5, -a * 0.1),
      stroke,
    );
    canvas.drawArc(
      Rect.fromCircle(center: c + Offset(0, a * 0.2), radius: a * 0.8),
      0.15 * math.pi,
      0.7 * math.pi,
      false,
      stroke,
    );

    // North.
    final tip = c + Offset(0, -r);
    canvas.drawPath(
      Path()
        ..moveTo(tip.dx, tip.dy)
        ..lineTo(tip.dx + a * 0.6, tip.dy + a)
        ..lineTo(tip.dx - a * 0.6, tip.dy + a)
        ..close(),
      Paint()..color = fg,
    );
  }

  @override
  bool shouldRepaint(AnchorPicturePainter o) =>
      o.distanceM != distanceM ||
      o.bearingDeg != bearingDeg ||
      o.limitM != limitM ||
      o.dimmed != dimmed ||
      o.fg != fg ||
      o.bg != bg ||
      o.line != line ||
      o.dashOn != dashOn ||
      o.dashOff != dashOff;
}

// SPDX-License-Identifier: GPL-3.0-or-later

/// The full-screen man-overboard screen, over every page, as the anchor
/// alarm screen is. It is red on black at night (no white) and light on red
/// by day. Silence is full size; Clear MOB comes only after it, and needs a
/// hold and a confirm. On a phone it is pinned at the foot beside Chart.
library;

import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

import '../gps/gps_off.dart';
import '../engine/engine_api.dart';
import '../layout/wide.dart';
import '../settings/ui_prefs.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart' show confirmDelete, failedText;
import '../widgets/side_strips.dart' show ScrollWithCue;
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
    this.onChart,
    this.navigatorKey,
    this.gpsOff,
  });

  final MobWatch mob;
  final ValueListenable<BearingMode>? bearings;

  /// Why the device GPS is off, if it is (DeviceGps.off).
  final ValueListenable<GpsOff?>? gpsOff;

  /// Start placing mark [id] by hand: shrink the screen and pick on the chart.
  final void Function(String id)? onPlaceByHand;

  /// The Chart button: bring the chart into view; [MobWatch.showChart] when
  /// null.
  final VoidCallback? onChart;

  /// For the screen's own Navigator, so system Back can reach it.
  final GlobalKey<NavigatorState>? navigatorKey;

  @override
  State<MobOverlay> createState() => _MobOverlayState();
}

class _MobOverlayState extends State<MobOverlay> {
  /// What the last clear said, until the crew has answered it. A man
  /// overboard drops it for good: the engine keeps the paused route and
  /// offers it again at the next clear.
  MobClearReportDto? _report;

  @override
  void initState() {
    super.initState();
    widget.mob.addListener(_dropReport);
  }

  @override
  void didUpdateWidget(MobOverlay old) {
    super.didUpdateWidget(old);
    if (old.mob == widget.mob) return;
    old.mob.removeListener(_dropReport);
    widget.mob.addListener(_dropReport);
  }

  @override
  void dispose() {
    widget.mob.removeListener(_dropReport);
    super.dispose();
  }

  void _dropReport() {
    if (widget.mob.active) _report = null;
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.mob,
    builder: (context, _) {
      if (widget.mob.active && widget.mob.showFullScreen) {
        // Its own Navigator: the confirm dialog needs one, and the app's
        // Navigator is below this overlay.
        return HeroControllerScope.none(
          child: Navigator(
            key: widget.navigatorKey,
            onGenerateRoute: (_) => PageRouteBuilder<void>(
              transitionDuration: Duration.zero,
              reverseTransitionDuration: Duration.zero,
              pageBuilder: (_, _, _) => MobScreen(
                mob: widget.mob,
                bearings: widget.bearings,
                onPlaceByHand: widget.onPlaceByHand,
                onChart: widget.onChart,
                gpsOff: widget.gpsOff,
                // The MOB screen may be gone by now: this State is not.
                onCleared: (r) {
                  // A press while the clear was pending: too late to say it.
                  if (!widget.mob.active) setState(() => _report = r);
                },
              ),
            ),
          ),
        );
      }
      final report = _report;
      if (report != null &&
          (report.resumeRouteName != null ||
              report.skipped.isNotEmpty ||
              report.track != MobClearTrackDto.none)) {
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
  _Look(BuildContext context, {this.scale = 1, this.calm = false})
    : theme = Theme.of(context),
      colors = Theme.of(context).extension<DhruvaColors>()!,
      sizes = DhruvaSizes.of(context),
      text = Theme.of(context).textTheme;

  /// Not an alarm: the theme's own ground and text.
  final bool calm;
  final ThemeData theme;
  final DhruvaColors colors;
  final DhruvaSizes sizes;
  final TextTheme text;

  /// How much the title and figures grow in a large window. The buttons and
  /// the alarm block do not.
  final double scale;

  TextStyle _grown(TextStyle s) =>
      scale == 1 ? s : s.copyWith(fontSize: s.fontSize! * scale);

  Color get bg => calm ? theme.scaffoldBackgroundColor : colors.alarmBackground;
  Color get fg => calm ? theme.colorScheme.onSurface : colors.alarmText;

  TextStyle get title => _grown(
    text.headlineMedium!.copyWith(color: fg, fontWeight: FontWeight.w900),
  );
  TextStyle get body => _grown(text.titleLarge!.copyWith(color: fg));
  TextStyle get notice =>
      text.titleLarge!.copyWith(color: fg, fontWeight: FontWeight.w900);
  TextStyle get label => _grown(text.titleMedium!.copyWith(color: fg));
  TextStyle get blockTitle =>
      text.headlineSmall!.copyWith(color: fg, fontWeight: FontWeight.w900);
  TextStyle get figure => TextStyle(
    color: fg,
    fontSize: sizes.mobFigure * scale,
    fontWeight: FontWeight.w900,
    height: 1.1,
  );
  TextStyle get number => figure.copyWith(fontSize: sizes.mobNumeral * scale);
  TextStyle get word => _grown(blockTitle);

  /// Silence and Resume: filled, so it is the one thing that stands out.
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

  /// Chart and Not now: outlined, in the screen's own colours.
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

/// A short, wide screen, where [_Frame] has two columns.
bool _isWideFrame(BuildContext context) {
  final size = MediaQuery.sizeOf(context);
  return size.width > size.height && isShortScreen(context);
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
    this.large = false,
    this.calm = false,
    this.cue = false,
    this.snug = false,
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

  /// A large window: the title and the body sit in the middle.
  final bool large;

  /// Not an alarm: ordinary colours and no frame round the screen.
  final bool calm;

  /// Say so when there is more of the body below.
  final bool cue;

  /// [wide]: less room under [pinned], which has more in it.
  final bool snug;

  @override
  Widget build(BuildContext context) {
    final look = _Look(context, calm: calm);
    final edge = look.sizes.gapLarge;
    // A Column, not a lazy list: a keyed child keeps its state (a hold
    // under way) when a notice comes or goes above it.
    Widget body() => Expanded(
      child: LayoutBuilder(
        builder: (context, area) {
          final padding = EdgeInsets.symmetric(
            horizontal: edge,
            vertical: look.sizes.gapSmall,
          );
          final height = math.max(0.0, area.maxHeight - padding.vertical);
          final column = ConstrainedBox(
            constraints: BoxConstraints(minHeight: large ? height : 0),
            child: _BodyHeight(
              height: height,
              child: Column(
                mainAxisAlignment: large
                    ? MainAxisAlignment.center
                    : MainAxisAlignment.start,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: children,
              ),
            ),
          );
          return cue
              ? KeyedSubtree(
                  key: const Key('mobBody'),
                  child: ScrollWithCue(
                    background: look.fg,
                    foreground: look.bg,
                    child: Padding(padding: padding, child: column),
                  ),
                )
              : SingleChildScrollView(
                  key: const Key('mobBody'),
                  padding: padding,
                  child: column,
                );
        },
      ),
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
                snug ? look.sizes.gapSmall : look.sizes.gapLarge,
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
      content = LayoutBuilder(
        builder: (context, box) => Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (header != null || corner != null)
              Padding(
                padding: EdgeInsets.fromLTRB(
                  edge,
                  look.sizes.gapLarge,
                  edge,
                  0,
                ),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    // As wide as the MOB button, so the title is centred.
                    if (large && corner != null)
                      SizedBox(
                        width: look.sizes.mobButton + look.sizes.gapLarge,
                      ),
                    Expanded(
                      child: large
                          ? Center(child: header)
                          : header ?? const SizedBox.shrink(),
                    ),
                    if (corner case final c?) ...[
                      SizedBox(width: look.sizes.gapLarge),
                      c,
                    ],
                  ],
                ),
              ),
            body(),
            if (pinned case final p?)
              // At huge text it scrolls from the foot, so Silence or Chart
              // stays at the bottom and nothing overflows.
              ConstrainedBox(
                constraints: BoxConstraints(maxHeight: box.maxHeight * 0.6),
                child: SingleChildScrollView(
                  reverse: true,
                  padding: EdgeInsets.fromLTRB(edge, 0, edge, edge),
                  child: p,
                ),
              ),
          ],
        ),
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
                  decoration: calm
                      ? null
                      : BoxDecoration(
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
    this.onChart,
    this.gpsOff,
    required this.onCleared,
  });

  final MobWatch mob;
  final ValueListenable<BearingMode>? bearings;
  final ValueListenable<GpsOff?>? gpsOff;
  final void Function(String id)? onPlaceByHand;
  final VoidCallback? onChart;

  /// Told the result of a clear that worked.
  final void Function(MobClearReportDto report) onCleared;

  @override
  State<MobScreen> createState() => _MobScreenState();
}

class _MobScreenState extends State<MobScreen> {
  Future<void> _askClear() async {
    // Clearing clears every mark. If the marks changed while the question
    // was up (a second press), ask again about what is there now.
    while (true) {
      final marks = widget.mob.state.marks;
      final question = mobClearQuestion(marks);
      final ok = await confirmDelete(
        context,
        title: question.title,
        body: question.body,
        confirmLabel: 'Clear',
        cancelLabel: 'Go back',
      );
      if (!ok || !mounted) return;
      final asked = marks.map((m) => m.id).join(',');
      if (widget.mob.state.marks.map((m) => m.id).join(',') == asked) break;
    }
    final report = await widget.mob.clear();
    if (report != null) widget.onCleared(report);
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([
      widget.mob,
      ?widget.bearings,
      ?widget.gpsOff,
      widget.mob.api.simulating,
    ]),
    builder: (context, _) => _content(context),
  );

  Widget _content(BuildContext context) {
    final look = _Look(context);
    final mob = widget.mob;
    final cause = mobAlarmCause(mob);
    // A sound that may still be on keeps Silence on the screen.
    final sounding = cause != null || mob.soundMayBeOn;
    final wide = _isWideFrame(context);
    final large = isLargeWindow(context);
    final grown = _Look(context, scale: alarmScale(context));
    Widget title = Text(
      'MAN OVERBOARD',
      style: grown.title,
      textAlign: large ? TextAlign.center : null,
    );
    // The hold button for a second mark: at the top, far from Silence,
    // Chart and Clear, and it never scrolls away.
    final corner = MobButton(onPressed: mob.press);
    // On a phone, silenced: Clear is pinned with Chart, and the drawing
    // shrinks before a figure is scrolled out of view.
    final phone = !sounding && !isLargeWindow(context);
    // On its side huge text would break inside OVERBOARD and take the
    // figures' height: one line, scaled to fit.
    if (phone && wide) {
      title = FittedBox(
        fit: BoxFit.scaleDown,
        alignment: Alignment.centerLeft,
        child: title,
      );
    }
    return _Frame(
      key: const Key('mobScreen'),
      api: mob.api,
      wide: wide,
      large: large,
      header: title,
      corner: corner,
      cue: phone,
      snug: phone,
      pinned: sounding ? _alarmBlock(look, cause) : _foot(look, phone: phone),
      children: _children(
        look,
        grown,
        sounding: sounding,
        cause: cause,
        phone: phone,
        beside: wide,
      ),
    );
  }

  /// The target, when it has no position and can be placed by hand.
  MobMarkDto? get _toPlace =>
      mobNeedsPlacing(widget.mob.state) ? mobTarget(widget.mob.state) : null;

  /// Pinned once the alarm is silenced: Chart, and above it, with no
  /// position, Place mark. On a [phone] Clear MOB is here too, beside Chart.
  Widget _foot(_Look look, {required bool phone}) {
    final target = _toPlace;
    final place = widget.onPlaceByHand;
    Widget button(
      Key key,
      String label,
      ButtonStyle style,
      VoidCallback onPressed,
    ) => SizedBox(
      height: look.sizes.alarmButton,
      child: FilledButton(
        key: key,
        // Half the column on a phone: the label needs the room.
        style: phone
            ? style.copyWith(
                padding: WidgetStatePropertyAll(
                  EdgeInsets.symmetric(horizontal: look.sizes.gapSmall),
                ),
              )
            : style,
        onPressed: onPressed,
        child: FittedBox(fit: BoxFit.scaleDown, child: Text(label)),
      ),
    );
    final side = phone && _isWideFrame(context);
    final chart = button(
      const Key('mobChartButton'),
      'Chart',
      look.chartButton,
      widget.onChart ?? widget.mob.showChart,
    );
    final placing = [
      if (target != null && place != null) ...[
        button(
          const Key('mobPlaceButton'),
          'Place mark',
          look.silenceButton,
          () => place(target.id),
        ),
        // On its side the hint's line keeps them apart: no height to spare.
        if (!side) SizedBox(height: look.sizes.gap),
      ],
    ];
    Widget column(List<Widget> children) => Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [...placing, ...children],
    );
    if (!phone) return column([chart]);
    // On its side there is little height: huge text grows this line less.
    final hold = MediaQuery.withClampedTextScaling(
      maxScaleFactor: side ? mobSideHintMaxScale : double.infinity,
      child: Text(
        'Hold 1 s',
        textAlign: TextAlign.center,
        style: look.label.copyWith(height: side ? 1 : 1.1),
      ),
    );
    final clear = _ClearButton(
      look: look,
      busy: widget.mob.clearing,
      onHold: _askClear,
      fill: true,
    );
    Widget pair(Widget left, Widget right) => Row(
      crossAxisAlignment: CrossAxisAlignment.end,
      children: [
        Expanded(child: left),
        SizedBox(width: look.sizes.gapLarge),
        Expanded(child: right),
      ],
    );
    return column([
      pair(hold, const SizedBox.shrink()),
      // Keyed, so a hold on Clear outlives Place mark coming and going.
      KeyedSubtree(key: const ValueKey('mobClear'), child: pair(clear, chart)),
    ]);
  }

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

  /// Notices, then why there is no position, what guides, and once
  /// silenced the target chooser. In a large window Clear MOB ends it.
  List<Widget> _children(
    _Look look,
    _Look grown, {
    required bool sounding,
    required MobAlarmCause? cause,
    required bool phone,
    required bool beside,
  }) {
    final mob = widget.mob;
    final s = mob.state;
    final target = mobTarget(s);
    final size = MediaQuery.sizeOf(context);
    final large =
        size.width >= mobLargeMinWidth && size.height >= mobLargeMinHeight;
    final centred = isLargeWindow(context);
    // With the simulator on, the device's GPS being off is not why.
    final gpsOff = mob.api.simulating.value && !s.simulatorNote
        ? null
        : widget.gpsOff?.value;
    final repeated = mobCauseNotice(cause, s);
    Widget note(String text, {Key? key}) => Padding(
      padding: EdgeInsets.only(bottom: look.sizes.gapSmall),
      child: Text(text, key: key, style: look.notice),
    );
    final error = [
      if (mob.error case final e?) note(e, key: const Key('mobScreenError')),
    ];
    final notices = [
      for (final n in mobScreenNotices(mob))
        if (n != repeated)
          note(n == mobWaitingForGpsText ? mobNoGpsText(gpsOff) : n),
    ];
    final toPlace = _toPlace;
    final fit = phone && !large;
    final aim = fit ? null : _aim(grown, sounding: sounding, large: large);
    final parts = fit ? _aimParts(grown) : null;
    final figures = _figures(grown, sounding: sounding, large: large);
    final head = [
      // While it sounds the failed call is what matters first.
      ...sounding ? error : notices,
      ...sounding ? notices : error,
      // Who the arrow points to, before the arrow.
      if (!sounding && s.marks.length > 1 && target != null) ...[
        Text('Target: MOB ${target.number}', style: look.body),
        SizedBox(height: look.sizes.gapSmall),
        Wrap(
          spacing: look.sizes.gap,
          runSpacing: look.sizes.gap,
          children: [
            for (final m in s.marks)
              _targetButton(look, m, chosen: m.id == target.id),
          ],
        ),
        SizedBox(height: look.sizes.gap),
      ],
      if (toPlace != null) ...[
        // With GPS lost and no old position, the notice (or the block) has
        // said it. Why the GPS is off is still told.
        if (gpsOff != null || !mobGpsLostWithNoPosition(s))
          note(mobNoPositionReason(gpsOff, mobMarkAgeS(s, toPlace))),
        Padding(
          padding: EdgeInsets.only(bottom: look.sizes.gapSmall),
          child: Text(
            'Place the mark on the chart so Dhruva can point to it.',
            style: look.label,
          ),
        ),
      ],
    ];
    // On a phone with something to draw, one layout: it must know how much
    // the notices take.
    if (parts != null) {
      return [
        _FitDrawing(
          key: const ValueKey('mobGuide'),
          beside: beside,
          head: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: head,
          ),
          picture: parts.picture,
          words: parts.words,
          figures: figures,
        ),
      ];
    }
    return [
      ...head,
      if (large && aim != null)
        Row(
          key: const ValueKey('mobGuide'),
          children: [
            Expanded(child: aim),
            SizedBox(width: look.sizes.gapLarge * 2),
            Expanded(child: figures),
          ],
        )
      else ...[
        ?aim,
        if (target != null) centred ? Center(child: figures) : figures,
      ],
      if (!sounding && !phone) ...[
        // Keyed, so a hold on it outlives notices coming and going above.
        KeyedSubtree(
          key: const ValueKey('mobClear'),
          child: Padding(
            padding: EdgeInsets.only(
              top: look.sizes.gapLarge,
              // Space after it: scrolled to the end, Clear is still far
              // from Chart, so a stray tap or a long hold cannot reach it.
              bottom: look.sizes.gapLarge * 4,
            ),
            child: Wrap(
              spacing: look.sizes.gap,
              runSpacing: look.sizes.gapSmall,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                _ClearButton(
                  look: look,
                  busy: widget.mob.clearing,
                  onHold: _askClear,
                ),
                Text('Hold 1 s', style: look.label),
              ],
            ),
          ),
        ),
      ],
    ];
  }

  Widget _targetButton(
    _Look look,
    MobMarkDto m, {
    required bool chosen,
  }) => OutlinedButton(
    key: Key('mobTarget_${m.id}'),
    style: look
        .button(look.sizes.smallButton)
        .copyWith(
          // A desktop's compact density must not take 8 px off the floor.
          visualDensity: VisualDensity.standard,
          backgroundColor: WidgetStatePropertyAll(chosen ? look.fg : look.bg),
          foregroundColor: WidgetStatePropertyAll(chosen ? look.bg : look.fg),
          side: WidgetStatePropertyAll(
            BorderSide(color: look.fg, width: look.sizes.noteBorder),
          ),
        ),
    onPressed: () => widget.mob.setTarget(m.id),
    child: Text('MOB ${m.number}'),
  );

  /// The boat is at the mark, by numbers that are current.
  bool get _atMark => mobAtMark(
    widget.mob.state,
    stale:
        widget.mob.monitorLost ||
        (widget.gpsOff?.value != null && !widget.mob.api.simulating.value),
  );

  /// The arrow in its ring and where it points in words, or at the mark the
  /// rings. Null without guidance: never a stale arrow.
  Widget? _aim(_Look look, {required bool sounding, required bool large}) {
    final s = widget.mob.state;
    final arrow = mobArrow(s.guidance);
    if (arrow == null || _toPlace != null) return null;
    var size = large
        ? look.sizes.mobArrowLarge
        : (sounding ? look.sizes.mobArrowSounding : look.sizes.mobArrow) +
              look.sizes.gapLarge;
    if (large && isLargeWindow(context)) {
      size = math.max(
        size,
        math.min(
          size * look.scale,
          MediaQuery.sizeOf(context).height * alarmDrawingShare,
        ),
      );
    }
    return Padding(
      key: const ValueKey('mobAim'),
      padding: EdgeInsets.only(bottom: look.sizes.shortGap),
      child: Opacity(
        key: const Key('mobArrowDim'),
        opacity: mobGpsLost(s) ? mobDimOpacity : 1,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            _picture(look, arrow, size),
            SizedBox(height: look.sizes.shortGap),
            _words(look, arrow),
          ],
        ),
      ),
    );
  }

  /// [_aim] for a phone, in two parts, so the picture can take the height
  /// the words and figures leave, and go when that is too little.
  ({Widget picture, Widget words})? _aimParts(_Look look) {
    final s = widget.mob.state;
    final arrow = mobArrow(s.guidance);
    if (arrow == null || _toPlace != null) return null;
    final dim = mobGpsLost(s) ? mobDimOpacity : 1.0;
    final want = look.sizes.mobArrow + look.sizes.gapLarge;
    // Its label grows with the text and would cover a small ring.
    final floor = MediaQuery.textScalerOf(context)
        .scale(look.sizes.mobDrawingFloor);
    return (
      picture: LayoutBuilder(
        builder: (context, box) {
          // Under the ring, room for its label and the gap to the words.
          final size = math.min(
            want,
            math.min(
              box.maxWidth,
              box.maxHeight - look.sizes.gapSmall - look.sizes.shortGap,
            ),
          );
          if (size < math.min(floor, want)) return const SizedBox.shrink();
          return Padding(
            padding: EdgeInsets.only(bottom: look.sizes.shortGap),
            child: Opacity(
              key: const Key('mobArrowDim'),
              opacity: dim,
              child: Center(
                heightFactor: 1,
                child: _picture(look, arrow, size),
              ),
            ),
          );
        },
      ),
      words: Opacity(opacity: dim, child: _words(look, arrow)),
    );
  }

  Widget _picture(
    _Look look,
    ({double angleDeg, bool northUp}) arrow,
    double size,
  ) => _atMark
      ? MobAtMarkRings(size: size)
      : MobArrow(
          angleDeg: arrow.angleDeg,
          northUp: arrow.northUp,
          size: size,
          scale: look.scale,
        );

  Widget _words(_Look look, ({double angleDeg, bool northUp}) arrow) => Text(
    _atMark
        ? 'You are at the mark'
        : mobDirectionWords(arrow.angleDeg, northUp: arrow.northUp),
    key: const Key('mobDirection'),
    textAlign: TextAlign.center,
    style: look.word,
  );

  /// Label above number, in two columns: Bearing and Distance (none
  /// without guidance), then the time and the position.
  Widget _figures(_Look look, {required bool sounding, required bool large}) {
    final s = widget.mob.state;
    final target = mobTarget(s);
    // A mark with no position has no bearing and no distance.
    final g = target?.pos == null ? null : s.guidance;
    final mode = widget.bearings?.value ?? BearingMode.trueOnly;
    final number = large ? look.number : look.figure;
    final dim = mobGpsLost(s) ? mobDimOpacity : 1.0;
    final shown = mobShownPosition(target);
    return Column(
      key: const ValueKey('mobGrid'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (g != null)
          Opacity(
            key: const Key('mobFigures'),
            opacity: dim,
            child: _FigurePair(
              look: look,
              left: _Figure(
                look: look,
                label: 'Bearing',
                lines: _atMark ? const ['—'] : mobBearingLines(g, mode),
                style: number,
              ),
              right: _Figure(
                look: look,
                label: 'Distance',
                lines: [mobDistanceText(g.distanceNm)],
                style: number,
              ),
            ),
          ),
        if (target != null) ...[
          SizedBox(height: look.sizes.gapSmall),
          _FigurePair(
            look: look,
            left: _Figure(
              look: look,
              label: 'Time',
              lines: [mobElapsedText(s.elapsedS)],
              style: number,
            ),
            right: shown == null
                ? null
                : Opacity(
                    opacity: dim,
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          target.pos == null
                              ? mobLastKnownText(s, target)
                              : target.placedByHand
                              ? mobPlacedByHandText
                              : target.movedByHand
                              ? mobMovedByHandText
                              : 'Where they went in',
                          style: look.label,
                        ),
                        Text(mobPositionLines(shown), style: look.label),
                        if (target.pos != null && !sounding)
                          Text('Allow for drift', style: look.label),
                      ],
                    ),
                  ),
          ),
        ],
      ],
    );
  }
}

/// The height the body of [_Frame] shows without scrolling.
class _BodyHeight extends InheritedWidget {
  const _BodyHeight({required this.height, required super.child});

  final double height;

  @override
  bool updateShouldNotify(_BodyHeight old) => height != old.height;
}

/// The drawing's picture and words with the figures, under them or [beside]
/// them where there is width for both, below [head]. The picture is laid out
/// last and gets what is left of the body's height, so it shrinks before a
/// figure is pushed out of view.
class _FitDrawing extends StatelessWidget {
  const _FitDrawing({
    super.key,
    required this.beside,
    required this.head,
    required this.picture,
    required this.words,
    required this.figures,
  });

  final bool beside;
  final Widget head;
  final Widget picture;
  final Widget words;
  final Widget figures;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return _Fit(
      height: context.dependOnInheritedWidgetOfExactType<_BodyHeight>()!.height,
      beside: beside,
      figuresWidth: MediaQuery.textScalerOf(context)
          .scale(sizes.mobFiguresWidth),
      leastDrawingWidth: sizes.mobDrawingFloor * 2,
      gap: sizes.gapLarge,
      cue: sizes.tapFloor,
      children: [head, picture, words, figures],
    );
  }
}

class _Fit extends MultiChildRenderObjectWidget {
  const _Fit({
    required this.height,
    required this.beside,
    required this.figuresWidth,
    required this.leastDrawingWidth,
    required this.gap,
    required this.cue,
    required super.children,
  });

  final double height;
  final bool beside;
  final double figuresWidth;
  final double leastDrawingWidth;
  final double gap;

  /// The height of the "More below" bar.
  final double cue;

  @override
  _RenderFit createRenderObject(BuildContext context) => _RenderFit()
    ..height = height
    ..beside = beside
    ..figuresWidth = figuresWidth
    ..leastDrawingWidth = leastDrawingWidth
    ..gap = gap
    ..cue = cue;

  @override
  void updateRenderObject(BuildContext context, _RenderFit object) => object
    ..height = height
    ..beside = beside
    ..figuresWidth = figuresWidth
    ..leastDrawingWidth = leastDrawingWidth
    ..gap = gap
    ..cue = cue
    ..markNeedsLayout();
}

class _FitData extends ContainerBoxParentData<RenderBox> {}

class _RenderFit extends RenderBox
    with
        ContainerRenderObjectMixin<RenderBox, _FitData>,
        RenderBoxContainerDefaultsMixin<RenderBox, _FitData> {
  double height = 0;
  bool beside = false;
  double figuresWidth = 0;
  double leastDrawingWidth = 0;
  double gap = 0;
  double cue = 0;

  @override
  void setupParentData(RenderBox child) {
    if (child.parentData is! _FitData) child.parentData = _FitData();
  }

  @override
  void performLayout() {
    final head = firstChild!;
    final picture = childAfter(head)!;
    final words = childAfter(picture)!;
    final figures = childAfter(words)!;
    final width = constraints.maxWidth;
    void place(RenderBox child, double x, double y) =>
        (child.parentData! as _FitData).offset = Offset(x, y);
    double lay(RenderBox child, double w) {
      child.layout(BoxConstraints.tightFor(width: w), parentUsesSize: true);
      return child.size.height;
    }

    final top = lay(head, width);
    place(head, 0, 0);
    final side = beside && width - gap - figuresWidth >= leastDrawingWidth;
    final left = side ? width - gap - figuresWidth : width;
    final wordsHeight = lay(words, left);
    final figuresHeight = lay(figures, side ? figuresWidth : width);
    // Beside figures that scroll, the words end above the "More below" bar.
    final bar = side && top + figuresHeight > height ? cue : 0;
    final free = height - top - wordsHeight - (side ? bar : figuresHeight);
    picture.layout(
      BoxConstraints(
        minWidth: left,
        maxWidth: left,
        maxHeight: math.max(0, free),
      ),
      parentUsesSize: true,
    );
    place(picture, 0, top);
    place(words, 0, top + picture.size.height);
    final drawing = picture.size.height + wordsHeight;
    place(figures, side ? left + gap : 0, top + (side ? 0 : drawing));
    size = constraints.constrain(
      Size(
        width,
        top +
            (side ? math.max(drawing, figuresHeight) : drawing + figuresHeight),
      ),
    );
  }

  @override
  void paint(PaintingContext context, Offset offset) =>
      defaultPaint(context, offset);

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) =>
      defaultHitTestChildren(result, position: position);
}

/// Two figures side by side, the second starting at the middle. One too
/// wide for its half takes the room it needs, or its own line: never cut.
class _FigurePair extends StatelessWidget {
  const _FigurePair({required this.look, required this.left, this.right});

  final _Look look;
  final Widget left;
  final Widget? right;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, box) => Wrap(
      spacing: look.sizes.gap,
      runSpacing: look.sizes.gapSmall,
      alignment: WrapAlignment.spaceBetween,
      children: [
        left,
        if (right case final r?)
          ConstrainedBox(
            constraints: BoxConstraints(
              minWidth: (box.maxWidth - look.sizes.gap) / 2,
            ),
            child: r,
          ),
      ],
    ),
  );
}

/// One figure: the label above the number (or numbers).
class _Figure extends StatelessWidget {
  const _Figure({
    required this.look,
    required this.label,
    required this.lines,
    required this.style,
  });

  final _Look look;
  final String label;
  final List<String> lines;
  final TextStyle style;

  @override
  Widget build(BuildContext context) => Column(
    mainAxisSize: MainAxisSize.min,
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Text(label, style: look.label),
      for (final l in lines)
        mobNumberText(l, style: style, unitStyle: look.body),
    ],
  );
}

/// Clear MOB: small, filled by a 1 s hold; a dialog follows.
class _ClearButton extends StatelessWidget {
  const _ClearButton({
    required this.look,
    required this.onHold,
    required this.busy,
    this.fill = false,
  });

  final _Look look;
  final VoidCallback onHold;

  /// Pinned at the foot: the height of Chart and the width it is given.
  /// Otherwise small, only as wide as its words.
  final bool fill;

  /// A clear is under way: the button is off, so it cannot be used twice.
  final bool busy;

  Widget _box(double done, String label) {
    final style = look.text.titleMedium!.copyWith(color: look.fg);
    return Container(
      key: const Key('mobClearButton'),
      height: fill ? look.sizes.alarmButton : null,
      constraints: BoxConstraints(
        minWidth: look.sizes.buttonMinWidth * 2,
        minHeight: look.sizes.smallButton,
      ),
      padding: EdgeInsets.symmetric(
        horizontal: fill ? look.sizes.gapSmall : look.sizes.gapLarge,
      ),
      decoration: ShapeDecoration(
        shape: StadiumBorder(
          side: BorderSide(color: look.fg, width: look.sizes.noteBorder),
        ),
        gradient: LinearGradient(
          colors: [look.fg.withValues(alpha: 0.4), look.bg],
          stops: [done, done],
        ),
      ),
      // Not filling: only as wide as its words (and its floor), away from a
      // panicked hand.
      child: fill
          ? _FitLabel(label, style: style)
          : Center(
              widthFactor: 1,
              heightFactor: 1,
              child: Text(label, maxLines: 1, softWrap: false, style: style),
            ),
    );
  }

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

/// [label] as large as its box allows, up to its own size: on one line, or
/// with a word under the other when that draws it larger. Never cut.
class _FitLabel extends StatelessWidget {
  const _FitLabel(this.label, {required this.style});

  final String label;
  final TextStyle style;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, box) {
      final own = DefaultTextStyle.of(context).style
          .merge(style)
          .copyWith(height: 1.05);
      final scaler = MediaQuery.textScalerOf(context);
      Size measure(String text) {
        final painter = TextPainter(
          text: TextSpan(text: text, style: own),
          textDirection: TextDirection.ltr,
          textScaler: scaler,
        )..layout();
        final size = painter.size;
        painter.dispose();
        return size;
      }

      double fit(Size s) => math.min(
        1,
        math.min(box.maxWidth / s.width, box.maxHeight / s.height),
      );
      final one = measure(label);
      final words = measure(label.replaceAll(' ', '\n'));
      final two = label.contains(' ') && fit(words) > fit(one);
      return Center(
        child: FittedBox(
          fit: BoxFit.scaleDown,
          child: SizedBox(
            // As wide as the longest word, the text wraps between the words.
            width: (two ? words : one).width.ceilToDouble(),
            child: Text(
              label,
              textAlign: TextAlign.center,
              maxLines: two ? 2 : 1,
              softWrap: two,
              style: own,
            ),
          ),
        ),
      );
    },
  );
}

/// After a clear that worked: say what became of the MOB track and what
/// was not saved, and offer the route back. It stays until answered, so a
/// route is never dropped by accident, or until the next man overboard.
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
      setState(() => _error = failedText('Could not $what', e));
      return;
    }
    widget.onDone();
  }

  @override
  Widget build(BuildContext context) {
    final mob = widget.mob;
    final api = mob.api;
    final route = widget.report.resumeRouteName;
    final skipped = widget.report.skipped;
    // Cleared and silent, with nothing failed, it is an ordinary page. While
    // anything still sounds or did not work it stays red.
    final calm =
        !mob.sounding &&
        !mob.soundMayBeOn &&
        mob.soundError == null &&
        _error == null &&
        skipped.isEmpty &&
        widget.report.track != MobClearTrackDto.notYet;
    final look = _Look(context, calm: calm);
    final track = switch (widget.report.track) {
      MobClearTrackDto.none => null,
      MobClearTrackDto.saved => 'Track saved',
      MobClearTrackDto.notYet => 'Track not saved yet',
    };
    Widget button(
      Key key,
      String label,
      VoidCallback onPressed, {
      ButtonStyle? style,
      bool main = true,
    }) {
      final size = Size(look.sizes.buttonMinWidth, look.sizes.alarmButton);
      final Widget child;
      if (!calm) {
        child = FilledButton(
          key: key,
          style: style ?? look.button(look.sizes.alarmButton),
          onPressed: onPressed,
          child: Text(label),
        );
      } else if (main) {
        // Filled at night too, to stand apart from Not now.
        child = FilledButton(
          key: key,
          style: FilledButton.styleFrom(minimumSize: size),
          onPressed: onPressed,
          child: Text(label),
        );
      } else {
        child = OutlinedButton(
          key: key,
          style: OutlinedButton.styleFrom(minimumSize: size),
          onPressed: onPressed,
          child: Text(label),
        );
      }
      return Padding(
        padding: EdgeInsets.only(top: look.sizes.gapLarge),
        // Calm: no wider than a panel, however wide the window.
        child: Align(
          alignment: Alignment.centerLeft,
          heightFactor: 1,
          child: SizedBox(
            width: calm && !isLargeWindow(context)
                ? look.sizes.panelWidth
                : double.infinity,
            height: look.sizes.alarmButton,
            child: child,
          ),
        ),
      );
    }

    // As after an anchor alarm: one column in the middle of a large window.
    final middle = calm && isLargeWindow(context);
    final header = Text('MOB cleared', style: look.title);
    final children = [
      if (track != null)
        Padding(
          padding: EdgeInsets.only(top: look.sizes.gapLarge),
          child: Text(track, style: look.notice),
        ),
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
          child: Text('Resume $route?', style: look.title),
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
          // Filled at night too, to stand apart from Not now.
          style: look.silenceButton,
        ),
        button(
          const Key('notNowButton'),
          'Not now',
          () => _answer(api.discardSuspendedRoute, 'drop the route'),
          style: look.chartButton,
          main: false,
        ),
      ] else
        button(const Key('mobClearedOk'), 'OK', widget.onDone),
    ];
    return _Frame(
      key: const Key('mobClearedPanel'),
      api: api,
      calm: calm,
      large: middle,
      wide: _isWideFrame(context),
      header: middle ? null : header,
      // The next man overboard needs no answer first. Where the MOB screen
      // has it. No tooltip: there is no Overlay above this panel.
      corner: MobButton(onPressed: widget.mob.press, tooltip: false),
      children: middle
          ? [
              Center(
                child: SizedBox(
                  width: look.sizes.choiceColumn,
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [header, ...children],
                  ),
                ),
              ),
            ]
          : children,
    );
  }
}

/// A number with its unit small beside it: the number never under its own
/// size, and the pair still reads as one text.
Text mobNumberText(
  String value, {
  required TextStyle style,
  required TextStyle unitStyle,
  TextScaler? textScaler,
}) {
  // "0.42 nm", "85 m", "247°T"; "02:05" and "—" have no unit.
  final space = value.lastIndexOf(' ');
  final degrees = value.lastIndexOf('°');
  final cut = space >= 0 ? space : (degrees >= 0 ? degrees + 1 : value.length);
  return Text.rich(
    TextSpan(
      text: value.substring(0, cut),
      children: [
        if (cut < value.length)
          TextSpan(
            text: value.substring(cut),
            style: unitStyle.copyWith(
              color: style.color,
              fontWeight: FontWeight.w700,
              letterSpacing: 0,
            ),
          ),
      ],
    ),
    style: style,
    textScaler: textScaler,
  );
}

/// The big arrow to the target, in its ring, with what "up" means written
/// at the ring's top.
class MobArrow extends StatelessWidget {
  const MobArrow({
    super.key,
    required this.angleDeg,
    required this.northUp,
    required this.size,
    this.scale = 1,
  });

  /// Clockwise from straight up, in degrees.
  final double angleDeg;

  /// Up is north (the boat is stopped), not the boat's course.
  final bool northUp;

  /// The ring's diameter.
  final double size;

  /// How much the word at the ring's top grows.
  final double scale;

  @override
  Widget build(BuildContext context) {
    final look = _Look(context, scale: scale);
    final half = look.sizes.gapSmall;
    return Semantics(
      label: 'Arrow to the mark',
      child: Stack(
        key: const Key('mobArrow'),
        alignment: Alignment.topCenter,
        children: [
          Padding(
            padding: EdgeInsets.only(top: half),
            child: SizedBox.square(
              dimension: size,
              child: CustomPaint(
                painter: MobArrowPainter(
                  color: look.fg,
                  outline: look.bg,
                  angleDeg: angleDeg,
                ),
              ),
            ),
          ),
          ColoredBox(
            color: look.bg,
            child: Padding(
              padding: EdgeInsets.symmetric(horizontal: half),
              child: Text(
                northUp ? 'North' : 'Your course',
                style: look.label.copyWith(
                  fontWeight: FontWeight.w900,
                  height: 1,
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// At the mark there is no direction: three rings.
class MobAtMarkRings extends StatelessWidget {
  const MobAtMarkRings({super.key, required this.size});

  final double size;

  @override
  Widget build(BuildContext context) => SizedBox.square(
    key: const Key('mobAtMark'),
    dimension: size,
    child: CustomPaint(
      painter: MobRingsPainter(
        color: _Look(context).fg,
        width: DhruvaSizes.of(context).outlineWidth,
      ),
    ),
  );
}

class MobRingsPainter extends CustomPainter {
  const MobRingsPainter({required this.color, required this.width});

  final Color color;
  final double width;

  @override
  void paint(Canvas canvas, Size size) {
    final r = size.shortestSide / 2 - width;
    final centre = size.center(Offset.zero);
    final line = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = width;
    for (final part in const [1.0, 0.62, 0.24]) {
      canvas.drawCircle(centre, r * part, line);
    }
  }

  @override
  bool shouldRepaint(MobRingsPainter o) => o.color != color || o.width != width;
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
    final ring = size.shortestSide / 2;
    canvas.translate(size.width / 2, size.height / 2);
    canvas.drawCircle(
      Offset.zero,
      ring - 2,
      Paint()
        ..color = color.withValues(alpha: 0.6)
        ..style = PaintingStyle.stroke
        ..strokeWidth = ring * 0.04,
    );
    canvas.rotate(angleDeg * math.pi / 180);
    final r = ring * 0.72;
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

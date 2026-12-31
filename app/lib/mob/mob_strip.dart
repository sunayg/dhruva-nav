// SPDX-License-Identifier: GPL-3.0-or-later

/// The MOB strip: bearing, distance and time, or "No position" and Place
/// mark, every note about the MOB and, while the alarm sounds or may, its
/// cause and Silence, across the top of the chart and above the anchor alarm screen.
/// It joins the safety strips that never fold or hide. A tap brings the MOB
/// screen back (Clear MOB is only there).
library;

import 'package:flutter/foundation.dart';

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../gps/gps_off.dart';
import '../layout/wide.dart';
import '../anchor/alarm_service.dart' show alarmLimitationShort;
import '../settings/ui_prefs.dart';
import '../theme.dart';
import 'mob_screen.dart' show mobNumberText;
import 'mob_text.dart';
import 'mob_watch.dart';
import '../widgets/side_strips.dart';

class MobStrip extends StatelessWidget {
  const MobStrip({
    super.key,
    required this.mob,
    this.bearings,
    this.onPlaceByHand,
    this.error,
    this.beside = false,
    this.linesMax,
    this.gpsOff,
  });

  /// Why the device GPS is off, if it is: then nothing is "at the mark".
  final GpsOff? gpsOff;

  /// In the column beside the pages on a short, wide screen (see
  /// `stripsBeside`). There the numbers and the place button come first
  /// and always stay in view; the error and the other lines follow, and
  /// scroll with a "More below" cue if the column is too short for them.
  final bool beside;

  /// With [beside], in a column that scrolls itself: the most height the
  /// lines under the numbers take; past it they scroll.
  final double? linesMax;

  final MobWatch mob;

  /// A failed press, silence or clear: told inside the strip, right under
  /// the numbers, so one capped area holds every MOB line.
  final String? error;

  /// Start placing mark [id] by hand (a pending target). Takes the crew to
  /// the chart.
  final void Function(String id)? onPlaceByHand;
  final ValueListenable<BearingMode>? bearings;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([mob, mob.api.simulating, ?bearings]),
    builder: (context, _) {
      if (!mob.stripShown) return const SizedBox.shrink();
      return _build(context);
    },
  );

  Widget _lines(Widget lines) => linesMax == null
      ? Flexible(child: lines)
      : ConstrainedBox(
          constraints: BoxConstraints(maxHeight: linesMax!),
          child: lines,
        );

  Widget _build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = theme.extension<DhruvaColors>()!;
    final sizes = DhruvaSizes.of(context);
    final fg = colors.alarmText;
    final s = mob.state;
    final target = mobTarget(s);
    final mode = bearings?.value ?? BearingMode.trueOnly;
    final cause = mobAlarmCause(mob);
    // The alarm sounds, or may: its cause and Silence are here, so a crew
    // placing the mark is not taken off the chart for it (#314).
    final words = cause != null || mob.soundMayBeOn
        ? mobCauseText(cause, s)
        : null;
    // A short screen: the numbers sit at their 40 px floor so they share a
    // row with the label.
    final squeezed = isShortScreen(context);
    final number = TextStyle(
      color: fg,
      fontSize: squeezed ? math.min(sizes.numeral, 40) : sizes.numeral,
      fontWeight: FontWeight.w900,
      height: 1.1,
    );
    // A short screen (a small phone, a split window): the safety lines use
    // a smaller type and tighter gaps, so they all fit above the numbers.
    final notice =
        (squeezed ? theme.textTheme.bodySmall! : theme.textTheme.titleSmall!)
            .copyWith(color: fg, fontWeight: FontWeight.w900);
    final repeated = mobCauseNotice(cause, s);
    final urgent = [
      for (final l in mobUrgentNotices(mob))
        if (l != repeated) l,
    ];
    final lines = [
      ?alarmLimitationShort,
      // While simulating, the SIMULATOR banner right under the strip says
      // so: the mark's own word would only make the strip taller.
      for (final l in mobOtherNotices(mob))
        if (!(l == mobSimulatedText && mob.api.simulating.value)) l,
    ];
    // Beside the pages the numbers are pinned in a short column, so they
    // keep their size (40-64 px, already large) whatever the text scale;
    // everything else follows the text scale. So too on a short screen while
    // Silence is here, so the strips below keep a button's room.
    final numbersScaler = beside || (squeezed && words != null)
        ? TextScaler.noScaling
        : null;
    final label =
        (squeezed ? theme.textTheme.bodySmall! : theme.textTheme.titleSmall!)
            .copyWith(color: fg, fontWeight: FontWeight.w700, height: 1.1);
    final unit = theme.textTheme.titleSmall!;
    final numberStyle = number.copyWith(
      // Tight, so the three numbers share a row on a phone.
      letterSpacing: -number.fontSize! * 0.04,
    );
    // A label above its number.
    Widget cell(String name, String value) => Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(name, style: label, textScaler: numbersScaler),
        mobNumberText(
          value,
          style: numberStyle,
          unitStyle: unit,
          textScaler: numbersScaler,
        ),
      ],
    );
    final name = target == null ? 'MOB' : 'MOB ${target.number}';
    final positioned = target?.pos != null;
    // A mark with no position has no bearing and no distance.
    final g = positioned ? s.guidance : null;
    // "Place mark" is a safety action (no position, so no arrow): it is in
    // the numbers' own row, fixed, whole, and never under the tap floor.
    // Not shown while the mark is being placed, but its room is kept: a
    // strip that shrank would move the chart's MOB button.
    final placeButton =
        target != null && mobNeedsPlacing(s) && onPlaceByHand != null
        ? OutlinedButton(
            key: const Key('mobStripPlaceButton'),
            style: OutlinedButton.styleFrom(
              foregroundColor: fg,
              side: BorderSide(color: fg, width: sizes.noteBorder),
              padding: EdgeInsets.symmetric(horizontal: sizes.textButtonPadH),
              minimumSize: Size(
                sizes.rowButton.width,
                math.max(sizes.rowButton.height, sizes.tapFloor),
              ),
              tapTargetSize: MaterialTapTargetSize.shrinkWrap,
              // Linux's compact density must not take 8 px off the floor.
              visualDensity: VisualDensity.standard,
            ),
            onPressed: () => onPlaceByHand!(target.id),
            child: const Text('Place mark'),
          )
        : null;
    // The alarm block takes the kept room: while it shows, the strip must
    // not push the MOB button further than it has to.
    final place =
        placeButton == null || (words != null && mob.placingId != null)
        ? null
        : Visibility(
            visible: mob.placingId == null,
            maintainState: true,
            maintainAnimation: true,
            maintainSize: true,
            child: placeButton,
          );
    // Dimmed while GPS is lost: the last fix, not now. The time is current.
    final dim = mobGpsLost(s) ? mobDimOpacity : 1.0;
    final bearing = g == null
        ? null
        : mobAtMark(
            s,
            stale:
                mob.monitorLost ||
                (gpsOff != null && !mob.api.simulating.value),
          )
        ? '—'
        : switch (mode) {
            BearingMode.both => mobBearingLines(g, mode).join(' / '),
            _ => mobBearingLines(g, mode).first,
          };
    final time = mobElapsedText(s.elapsedS);
    final figures = Row(
      crossAxisAlignment: CrossAxisAlignment.center,
      children: [
        Expanded(
          child: Wrap(
            spacing: sizes.gapSmall,
            runSpacing: sizes.gapSmall,
            crossAxisAlignment: WrapCrossAlignment.end,
            children: g != null
                ? [
                    Opacity(
                      key: const Key('mobStripFigures'),
                      opacity: dim,
                      child: Wrap(
                        spacing: sizes.gapSmall,
                        runSpacing: sizes.gapSmall,
                        children: [
                          cell(name, bearing!),
                          cell('Distance', mobDistanceText(g.distanceNm)),
                        ],
                      ),
                    ),
                    cell('Time', time),
                  ]
                : [
                    KeyedSubtree(
                      key: const Key('mobStripFigures'),
                      child: cell('$name, time', time),
                    ),
                    Text(
                      positioned ? 'No GPS' : 'No position',
                      style: unit.copyWith(
                        color: fg,
                        fontWeight: FontWeight.w900,
                      ),
                      textScaler: numbersScaler,
                    ),
                    ?place,
                  ],
          ),
        ),
        // A tap on the strip opens the screen.
        Icon(Icons.chevron_right, color: fg, size: sizes.icon),
      ],
    );
    Widget? alarm;
    if (words != null) {
      final text = Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            words.title,
            style:
                (squeezed
                        ? theme.textTheme.titleSmall!
                        : theme.textTheme.titleLarge!)
                    .copyWith(color: fg, fontWeight: FontWeight.w900),
          ),
          Text(words.line, style: label),
        ],
      );
      final silence = FilledButton(
        key: const Key('mobStripSilenceButton'),
        style: FilledButton.styleFrom(
          backgroundColor: colors.alarmSilenceBackground,
          foregroundColor: colors.alarmSilenceText,
          // Only as wide as its word: the cause keeps the room.
          minimumSize: Size(sizes.alarmButton, sizes.alarmButton),
          padding: EdgeInsets.symmetric(horizontal: sizes.textButtonPadH),
          tapTargetSize: MaterialTapTargetSize.shrinkWrap,
          // Linux's compact density must not shrink it.
          visualDensity: VisualDensity.standard,
          textStyle:
              (squeezed
                      ? theme.textTheme.titleMedium!
                      : theme.textTheme.titleLarge!)
                  .copyWith(fontWeight: FontWeight.w900),
        ),
        onPressed: mob.silence,
        child: const Text('Silence'),
      );
      // The column beside the pages is too narrow for a row: the button
      // goes under the words there, which is lower.
      alarm = beside
          ? Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                Align(alignment: Alignment.centerLeft, child: text),
                silence,
              ],
            )
          : Padding(
              padding: EdgeInsets.only(
                bottom: isWide(context)
                    ? 0
                    : (squeezed ? sizes.shortGap : sizes.gapSmall),
              ),
              child: Row(
                children: [
                  Expanded(child: text),
                  SizedBox(width: sizes.gapSmall),
                  silence,
                ],
              ),
            );
    }
    final urgentLines = <Widget>[
      if (error != null) MobErrorStrip(why: error!, compact: squeezed),
      for (final l in urgent)
        Padding(
          padding: EdgeInsets.only(
            bottom: squeezed ? sizes.shortGap : sizes.gapSmall,
          ),
          child: Text(l, style: notice),
        ),
    ];
    final otherNotes = lines.isEmpty
        ? null
        : Padding(
            padding: EdgeInsets.only(
              top: squeezed ? sizes.shortGap : sizes.gapSmall,
            ),
            child: Wrap(
              spacing: sizes.instrumentSpacing,
              children: [for (final l in lines) Text(l, style: notice)],
            ),
          );
    // A wide window has room for the alarm beside the numbers: the strip
    // does not grow, so the MOB button under it stays where it is.
    final inRow = alarm != null && !beside && isWide(context);
    final numbers = inRow
        ? Row(
            children: [
              Expanded(child: figures),
              SizedBox(width: sizes.gapLarge),
              Expanded(child: alarm),
            ],
          )
        : figures;
    return Material(
      key: const Key('mobStrip'),
      color: colors.alarmBackground,
      child: InkWell(
        onTap: mob.showScreen,
        child: Container(
          constraints: BoxConstraints(minHeight: sizes.stripMin),
          padding: EdgeInsets.fromLTRB(
            squeezed ? sizes.shortPad : sizes.gap,
            squeezed ? sizes.shortGap : sizes.gapSmall,
            squeezed ? sizes.shortPad : sizes.gap,
            // Beside the pages the room under the place button is the
            // lines' scroll area: its bottom gap is inside it (see below),
            // so none of the column's short height is lost to padding.
            beside ? 0 : (squeezed ? sizes.shortGap : sizes.gapSmall),
          ),
          decoration: BoxDecoration(
            border: Border(
              bottom: BorderSide(color: fg, width: sizes.noteBorder),
            ),
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: beside
                ? [
                    figures,
                    // Pinned with the numbers: Silence never scrolls.
                    if (alarm != null) ...[
                      SizedBox(
                        height: squeezed ? sizes.shortGap : sizes.gapSmall,
                      ),
                      alarm,
                    ],
                    // Only beside the pages may urgent lines scroll: on a
                    // 640 x 360 phone with every urgent line, keeping them
                    // all in view would leave the chart too narrow for the
                    // MOB button. The numbers and the place button above
                    // never scroll; the cue says when there is more below.
                    _lines(
                      ScrollWithCue(
                        background: fg,
                        foreground: colors.alarmBackground,
                        shrinkWrap: linesMax != null,
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            SizedBox(
                              height: squeezed
                                  ? sizes.shortGap
                                  : sizes.gapSmall,
                            ),
                            ...urgentLines,
                            ?otherNotes,
                            SizedBox(
                              height: squeezed
                                  ? sizes.shortGap
                                  : sizes.gapSmall,
                            ),
                          ],
                        ),
                      ),
                    ),
                  ]
                : [
                    // The safety lines are never scrolled or folded: the
                    // error, then every urgent notice, then the numbers. If
                    // they do not fit under the cap, the strip grows (the
                    // floor wins). Beside the pages it is otherwise: see
                    // [beside].
                    if (!inRow) ?alarm,
                    ...urgentLines,
                    numbers,
                    // Only the other notes scroll. On a short screen that part is
                    // small, so the safety lines above keep their room.
                    ConstrainedBox(
                      constraints: BoxConstraints(
                        maxHeight: squeezed
                            ? sizes.shortNotesMax
                            : math.min(
                                    sizes.mobStripMaxHeight,
                                    MediaQuery.sizeOf(context).height * 0.5,
                                  ) /
                                  2,
                      ),
                      child: SingleChildScrollView(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [?otherNotes],
                        ),
                      ),
                    ),
                  ],
          ),
        ),
      ),
    );
  }
}

/// A MOB press (or silence, clear) that failed, told across the top of the
/// chart until the next one works. Never folds and never hides.
class MobErrorStrip extends StatelessWidget {
  const MobErrorStrip({super.key, required this.why, this.compact = false});

  final String why;

  /// A short screen: no minimum height, tighter padding, smaller type.
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return Material(
      key: const Key('mobError'),
      color: scheme.primary,
      child: Container(
        constraints: BoxConstraints(
          minHeight: compact ? 0 : DhruvaSizes.of(context).bannerMin,
        ),
        padding: EdgeInsets.all(
          compact
              ? DhruvaSizes.of(context).shortErrorPad
              : DhruvaSizes.of(context).gap,
        ),
        alignment: Alignment.centerLeft,
        child: Text(
          why,
          style:
              (compact
                      ? theme.textTheme.titleSmall
                      : theme.textTheme.titleMedium)
                  ?.copyWith(
                    color: scheme.onPrimary,
                    fontWeight: FontWeight.w900,
                  ),
        ),
      ),
    );
  }
}

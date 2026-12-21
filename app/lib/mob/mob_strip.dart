// SPDX-License-Identifier: GPL-3.0-or-later

/// The MOB strip: bearing, distance and elapsed time, and every note about
/// the MOB, across the top of the chart and above the anchor alarm screen.
/// It joins the safety strips that never fold or hide. A tap brings the MOB
/// screen back (Clear MOB is only there).
library;

import 'package:flutter/foundation.dart';

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../anchor/alarm_service.dart' show alarmLimitation;
import '../settings/ui_prefs.dart';
import '../theme.dart';
import 'mob_screen.dart' show MobMark;
import 'mob_text.dart';
import 'mob_watch.dart';

class MobStrip extends StatelessWidget {
  const MobStrip({
    super.key,
    required this.mob,
    this.bearings,
    this.onPlaceByHand,
    this.error,
  });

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
    listenable: Listenable.merge([mob, ?bearings]),
    builder: (context, _) {
      if (!mob.stripShown) return const SizedBox.shrink();
      return _build(context);
    },
  );

  Widget _build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = theme.extension<DhruvaColors>()!;
    final sizes = DhruvaSizes.of(context);
    final fg = colors.alarmText;
    final s = mob.state;
    final target = mobTarget(s);
    final g = s.guidance;
    final mode = bearings?.value ?? BearingMode.trueOnly;
    final number = TextStyle(
      color: fg,
      fontSize: sizes.numeral,
      fontWeight: FontWeight.w900,
      height: 1.1,
    );
    final notice = theme.textTheme.titleSmall!.copyWith(
      color: fg,
      fontWeight: FontWeight.w900,
    );
    final bearing = g == null
        ? '—'
        : switch (mode) {
            BearingMode.both => mobBearingLines(g, mode).join(' / '),
            _ => mobBearingLines(g, mode).first,
          };
    final urgent = mobUrgentNotices(mob);
    final lines = [?alarmLimitation, ...mobOtherNotices(mob)];
    return Material(
      key: const Key('mobStrip'),
      color: colors.alarmBackground,
      child: ConstrainedBox(
        constraints: BoxConstraints(
          maxHeight: math.min(
            sizes.mobStripMaxHeight,
            MediaQuery.sizeOf(context).height * 0.5,
          ),
        ),
        child: InkWell(
          onTap: mob.showScreen,
          child: Container(
            constraints: BoxConstraints(minHeight: sizes.stripMin),
            padding: EdgeInsets.symmetric(
              horizontal: sizes.gap,
              vertical: sizes.gapSmall,
            ),
            decoration: BoxDecoration(
              border: Border(
                bottom: BorderSide(color: fg, width: sizes.noteBorder),
              ),
            ),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                // The numbers never scroll away: they stay at the top,
                // outside the scrolling part.
                Wrap(
                  spacing: sizes.instrumentSpacing,
                  runSpacing: sizes.gapSmall,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        MobMark(color: fg, size: sizes.icon * 1.5),
                        SizedBox(width: sizes.gapSmall),
                        Text(
                          target == null ? 'MOB' : 'MOB ${target.number}',
                          style: theme.textTheme.titleMedium!.copyWith(
                            color: fg,
                            fontWeight: FontWeight.w900,
                          ),
                        ),
                      ],
                    ),
                    // Dimmed while GPS is lost: the last fix, not now.
                    Opacity(
                      key: const Key('mobStripFigures'),
                      opacity: mobGpsLost(s) ? mobDimOpacity : 1,
                      child: Wrap(
                        spacing: sizes.instrumentSpacing,
                        runSpacing: sizes.gapSmall,
                        children: [
                          Text(bearing, style: number),
                          Text(
                            g == null ? '—' : mobDistanceText(g.distanceNm),
                            style: number,
                          ),
                          Text(mobElapsedText(s.elapsedS), style: number),
                        ],
                      ),
                    ),
                  ],
                ),
                // Only the notice lines scroll, when there are many.
                Flexible(
                  child: SingleChildScrollView(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        if (error != null)
                          Padding(
                            padding: EdgeInsets.only(top: sizes.gapSmall),
                            child: MobErrorStrip(why: error!),
                          ),
                        for (final l in urgent)
                          Padding(
                            padding: EdgeInsets.only(top: sizes.gapSmall),
                            child: Text(l, style: notice),
                          ),
                        if (target != null &&
                            mobNeedsPlacing(s) &&
                            onPlaceByHand != null)
                          Padding(
                            padding: EdgeInsets.only(top: sizes.gapSmall),
                            child: OutlinedButton(
                              key: const Key('mobStripPlaceButton'),
                              style: OutlinedButton.styleFrom(
                                foregroundColor: fg,
                                side: BorderSide(
                                  color: fg,
                                  width: sizes.noteBorder,
                                ),
                                minimumSize: sizes.rowButton,
                              ),
                              onPressed: () => onPlaceByHand!(target.id),
                              child: const Text('Place mark by hand'),
                            ),
                          ),
                        if (lines.isNotEmpty)
                          Padding(
                            padding: EdgeInsets.only(top: sizes.gapSmall),
                            child: Wrap(
                              spacing: sizes.instrumentSpacing,
                              children: [
                                for (final l in lines) Text(l, style: notice),
                              ],
                            ),
                          ),
                      ],
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// A MOB press (or silence, clear) that failed, told across the top of the
/// chart until the next one works. Never folds and never hides.
class MobErrorStrip extends StatelessWidget {
  const MobErrorStrip({super.key, required this.why});

  final String why;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return Material(
      key: const Key('mobError'),
      color: scheme.primary,
      child: Container(
        constraints: BoxConstraints(
          minHeight: DhruvaSizes.of(context).bannerMin,
        ),
        padding: EdgeInsets.all(DhruvaSizes.of(context).gap),
        alignment: Alignment.centerLeft,
        child: Text(
          why,
          style: theme.textTheme.titleMedium?.copyWith(
            color: scheme.onPrimary,
            fontWeight: FontWeight.w900,
          ),
        ),
      ),
    );
  }
}

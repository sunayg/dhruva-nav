// SPDX-License-Identifier: GPL-3.0-or-later

/// The MOB strip: bearing, distance and elapsed time, and every note about
/// the MOB, across the top of the chart and above the anchor alarm screen.
/// It joins the safety strips that never fold or hide. A tap brings the MOB
/// screen back (Clear MOB is only there).
library;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../anchor/alarm_service.dart' show alarmLimitation;
import '../settings/ui_prefs.dart';
import '../theme.dart';
import 'mob_screen.dart' show MobMark;
import 'mob_text.dart';
import 'mob_watch.dart';

class MobStrip extends StatelessWidget {
  const MobStrip({super.key, required this.mob, this.bearings});

  final MobWatch mob;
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
    final lines = [?alarmLimitation, ...mobNotices(mob)];
    return Material(
      key: const Key('mobStrip'),
      color: colors.alarmBackground,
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
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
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
                  Text(bearing, style: number),
                  Text(
                    g == null ? '—' : mobDistanceText(g.distanceNm),
                    style: number,
                  ),
                  Text(mobElapsedText(s.elapsedS), style: number),
                ],
              ),
              if (lines.isNotEmpty)
                Padding(
                  padding: EdgeInsets.only(top: sizes.gapSmall),
                  child: Wrap(
                    spacing: sizes.instrumentSpacing,
                    children: [for (final l in lines) Text(l, style: notice)],
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

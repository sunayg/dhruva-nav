// SPDX-License-Identifier: GPL-3.0-or-later

/// What the chart page remembers of the first start (no charts yet): the
/// GPS question, the wait for a first position, and whether the person has
/// put the chart somewhere. It only chooses what to show and when: the
/// GPS warnings are the chart page's, unchanged.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

class FirstStart {
  FirstStart({required this.onLookedLong});

  /// The card about charts waits this long for a first position.
  static const lookFor = Duration(seconds: 20);

  /// [lookedLong] has become true.
  final VoidCallback onLookedLong;

  /// The person answered the GPS strip, with either button.
  bool gpsAnswered = false;

  /// There has been a position since the start (the simulator's too).
  bool hadFix = false;

  /// The person picked a place.
  bool placePicked = false;

  /// The chart was moved by hand.
  bool movedByHand = false;

  /// [movedByHand], but only since "Download" on the card.
  bool movedSinceDownload = false;

  /// The first position has been dealt with: the chart never jumps to the
  /// boat after that.
  bool boatSeen = false;

  /// The chart list was asked for.
  bool listAsked = false;

  /// The card was on screen at the last look.
  bool cardUp = false;

  /// The GPS is on and there has never been a position.
  bool get looking => _looking;
  bool _looking = false;

  bool get lookedLong => _lookedLong;
  bool _lookedLong = false;
  Timer? _timer;

  set looking(bool now) {
    if (now == _looking) return;
    _looking = now;
    _timer?.cancel();
    _timer = now && !_lookedLong
        ? Timer(lookFor, () {
            _lookedLong = true;
            onLookedLong();
          })
        : null;
  }

  void dispose() => _timer?.cancel();
}

/// "Looking for GPS", in the GPS strip's place until the first position. It
/// is not a warning: a lost position has its own strips.
class LookingForGpsStrip extends StatelessWidget {
  const LookingForGpsStrip({super.key});

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final sizes = DhruvaSizes.of(context);
    final short = isShortScreen(context);
    return Material(
      key: const Key('lookingForGps'),
      color: scheme.surface,
      child: Container(
        constraints: BoxConstraints(minHeight: short ? 0 : sizes.bannerMin),
        padding: EdgeInsets.symmetric(horizontal: 16, vertical: short ? 4 : 8),
        decoration: BoxDecoration(
          border: Border(bottom: BorderSide(color: scheme.primary, width: 3)),
        ),
        child: Row(
          children: [
            Icon(Icons.gps_not_fixed, color: scheme.primary),
            const SizedBox(width: 12),
            Expanded(
              child: Text(
                'Looking for GPS. The first position can take a minute.',
                style: theme.textTheme.titleMedium?.copyWith(
                  color: scheme.primary,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

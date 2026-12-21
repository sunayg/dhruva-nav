// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../mob/mob_button.dart';
import '../mob/mob_strip.dart';
import '../mob/mob_watch.dart';
import '../settings/ui_prefs.dart';
import '../theme.dart';
import '../widgets/simulator_banner.dart';
import 'anchor_watch.dart';

/// The full-screen anchor alarm, over every page and dialog. It cannot be
/// swiped away: only the large Stop button silences it (and disarms).
/// After Stop it offers to re-arm.
class AlarmOverlay extends StatelessWidget {
  const AlarmOverlay({
    super.key,
    required this.watch,
    required this.api,
    required this.mode,
    this.mob,
    this.bearings,
  });

  final AnchorWatch watch;
  final EngineApi api;
  final ColourModeDto mode;

  /// When given, the alarm screen carries a MOB hold button and the MOB
  /// strip, so a MOB can be marked and seen with this screen up.
  final MobWatch? mob;
  final ValueListenable<BearingMode>? bearings;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: watch,
    builder: (context, _) {
      if (!watch.showAlarmScreen) return const SizedBox.shrink();
      return _AlarmScreen(
        watch: watch,
        api: api,
        mode: mode,
        mob: mob,
        bearings: bearings,
      );
    },
  );
}

class _AlarmScreen extends StatelessWidget {
  const _AlarmScreen({
    required this.watch,
    required this.api,
    required this.mode,
    this.mob,
    this.bearings,
  });

  final AnchorWatch watch;
  final EngineApi api;
  final ColourModeDto mode;
  final MobWatch? mob;
  final ValueListenable<BearingMode>? bearings;

  @override
  Widget build(BuildContext context) {
    // Night keeps red on black (bright red allowed here, no white); day
    // and dusk are white on red.
    final night = mode == ColourModeDto.night;
    final bg = night ? const Color(0xFF000000) : const Color(0xFFB00000);
    final fg = night ? const Color(0xFFFF2020) : const Color(0xFFFFFFFF);
    final buttonBg = night ? const Color(0xFF000000) : const Color(0xFFFFFFFF);
    final buttonFg = night ? const Color(0xFFFF2020) : const Color(0xFFB00000);
    final big = TextStyle(
      color: fg,
      fontSize: 40,
      fontWeight: FontWeight.w900,
      height: 1.15,
    );
    final body = TextStyle(color: fg, fontSize: 24, height: 1.3);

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
            textStyle: TextStyle(
              fontSize: height >= 80 ? 32 : 24,
              fontWeight: FontWeight.w900,
            ),
          ),
          onPressed: onPressed,
          child: Text(label, textAlign: TextAlign.center),
        ),
      ),
    );

    final alarm = watch.alarm;
    final children = <Widget>[
      if (watch.sounding) ...[
        Text(watch.alarmText, style: big),
        // The alarm is latched; say when the engine now reports otherwise.
        if (alarm != null && watch.state.kind != alarm.kind)
          Padding(
            padding: const EdgeInsets.only(top: 16),
            child: Text('Now: ${watch.statusText}', style: body),
          ),
      ] else if (watch.stopping) ...[
        // Not gone yet: the screen stays until the stop has answered.
        Text('Stopping…', style: big),
      ] else if (watch.stopFailed) ...[
        // Never "Alarm stopped" while the tone may still be playing.
        Text('SOUND MAY STILL BE ON', style: big),
        if (watch.offerRearm)
          Padding(
            padding: const EdgeInsets.only(top: 16),
            child: Text(
              'The anchor watch is OFF. Nothing will wake you until you '
              're-arm it.',
              style: body,
            ),
          ),
      ] else if (watch.offerRearm) ...[
        Text('Alarm stopped', style: big),
        Padding(
          padding: const EdgeInsets.only(top: 16),
          child: Text(
            'The anchor watch is OFF. Nothing will wake you until you '
            're-arm it.',
            style: body,
          ),
        ),
      ],
      for (final err in [watch.soundError, watch.alarmScreenError])
        if (err != null)
          Padding(
            padding: const EdgeInsets.only(top: 16),
            child: Text(err, style: body.copyWith(fontWeight: FontWeight.w900)),
          ),
      const SizedBox(height: 16),
      // Also after a stop that failed: the sound may still be on. Not
      // while a stop is in flight (it is bounded and answers either way).
      if (watch.sounding || (watch.stopFailed && !watch.stopping))
        button(
          const Key('stopAlarmButton'),
          'Stop alarm',
          watch.stopAlarm,
          height: 96,
        ),
      if (!watch.sounding && !watch.stopping) ...[
        if (watch.offerRearm && watch.stoppedConfig != null)
          button(
            const Key('rearmSameButton'),
            'Re-arm at the same anchor spot',
            watch.rearmSameSpot,
          ),
        if (watch.offerRearm)
          button(const Key('rearmHereButton'), 'Re-arm here', watch.rearmHere),
        // Not while the sound may still be on, unless Stop has failed
        // again and again: then the user must not be trapped here.
        if (!watch.stopFailed || watch.mayCloseAnyway)
          button(
            const Key('closeAlarmButton'),
            watch.stopFailed
                ? 'Close — the sound may still be on'
                : watch.offerRearm
                ? 'Leave the watch off'
                : 'Close',
            watch.closeAlarmScreen,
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
            // A MOB shrunk to its strip stays in view over this screen.
            if (mob case final m?)
              SafeArea(
                top: !simulating,
                bottom: false,
                child: MobStrip(mob: m, bearings: bearings),
              ),
            Expanded(
              child: SafeArea(
                top: !simulating,
                child: Container(
                  margin: const EdgeInsets.all(8),
                  decoration: BoxDecoration(
                    border: Border.all(color: fg, width: 6),
                  ),
                  child: ListView(
                    padding: const EdgeInsets.all(24),
                    children: children,
                  ),
                ),
              ),
            ),
            // Away from Stop, so a hold on Stop can never mark a MOB. The
            // MOB screen then comes up above this one.
            if (mob case final m?)
              SafeArea(
                top: false,
                child: Padding(
                  padding: EdgeInsets.all(DhruvaSizes.of(context).gap),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(
                          'Man overboard? Hold the button for 1 s.',
                          style: TextStyle(
                            color: fg,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ),
                      DecoratedBox(
                        decoration: BoxDecoration(
                          shape: BoxShape.circle,
                          border: Border.all(
                            color: fg,
                            width: DhruvaSizes.of(context).noteBorder,
                          ),
                        ),
                        child: MobButton(onPressed: m.press, tooltip: false),
                      ),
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

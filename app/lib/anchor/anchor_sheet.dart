// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../widgets/dhruva_page.dart';
import 'alarm_service.dart' show alarmLimitation;
import 'anchor_watch.dart';
import '../theme.dart';

const boatGpsQuestion =
    'Is this device fixed on the boat? The anchor alarm only uses a device '
    'that stays aboard.';

/// Where the anchor watch would be, on a phone or tablet (#86).
const anchorNotHereText =
    'The anchor watch runs only on an always-on device with a fixed GPS on '
    "the boat, not on a phone's or tablet's own GPS.";

const carriedDeviceText =
    "The anchor alarm can't be set from a carried device: it would sound "
    'when the device moves, not the boat. Use a device that stays aboard.';

/// The anchor page: drop anchor with a radius, then watch the distance.
/// A full page (not a bottom sheet) so the SIMULATOR banner and the big
/// buttons always fit.
class AnchorSheet extends StatefulWidget {
  const AnchorSheet({
    super.key,
    required this.api,
    required this.watch,
    this.limitation,
  });

  final EngineApi api;
  final AnchorWatch watch;

  /// What this platform cannot do in the background; see [alarmLimitation].
  final String? limitation;

  @override
  State<AnchorSheet> createState() => _AnchorSheetState();
}

class _AnchorSheetState extends State<AnchorSheet> {
  double _radius = defaultRadiusM;
  String? _error;

  AnchorWatch get _watch => widget.watch;

  Future<void> _drop() async {
    setState(() => _error = null);
    bool? boat;
    try {
      boat = widget.api.boatGps();
    } on BridgeError {
      boat = null;
    }
    if (boat != true) {
      final yes = await _askBoatGps();
      if (!mounted) return;
      if (!yes) {
        setState(() => _error = carriedDeviceText);
        return;
      }
      try {
        widget.api.setBoatGps(true);
      } on BridgeError catch (e) {
        setState(
          () => _error =
              'Could not mark this device as the boat GPS: '
              '${e.message.isEmpty ? e.kind.name : e.message}',
        );
        return;
      }
    }
    final err = _watch.arm(radiusM: _radius);
    setState(() => _error = err);
  }

  Future<bool> _askBoatGps() async {
    final yes = await showDialog<bool>(
      context: context,
      barrierDismissible: false,
      builder: (dialog) => AlertDialog(
        title: const Text('Boat GPS'),
        content: const Text(boatGpsQuestion),
        actions: [
          TextButton(
            key: const Key('boatGpsNo'),
            style: TextButton.styleFrom(
              minimumSize: DhruvaSizes.of(dialog).dialogButton,
            ),
            onPressed: () => Navigator.of(dialog).pop(false),
            child: const Text('No, it is carried'),
          ),
          TextButton(
            key: const Key('boatGpsYes'),
            style: TextButton.styleFrom(
              minimumSize: DhruvaSizes.of(dialog).dialogButton,
            ),
            onPressed: () => Navigator.of(dialog).pop(true),
            child: const Text('Yes, fixed aboard'),
          ),
        ],
      ),
    );
    return yes ?? false;
  }

  Future<void> _lift() async {
    final ok = await confirmDelete(
      context,
      title: 'Turn the anchor watch off?',
      body: 'Nothing will wake you if the anchor drags.',
      confirmLabel: 'Turn off',
    );
    if (!ok || !mounted) return;
    setState(() => _error = _watch.disarm());
  }

  @override
  Widget build(BuildContext context) => DhruvaPage(
    api: widget.api,
    title: 'Anchor',
    child: ListenableBuilder(
      listenable: _watch,
      builder: (context, _) => _body(context),
    ),
  );

  Widget _body(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final armed = _watch.armed;
    final radius = armed ? _watch.config?.radiusM : _radius;

    Widget notice(String text, {Key? key}) => Container(
      key: key,
      margin: const EdgeInsets.only(bottom: 16),
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        border: Border.all(color: scheme.primary, width: 3),
        borderRadius: BorderRadius.circular(8),
      ),
      child: Text(text, style: theme.textTheme.titleLarge),
    );

    return ListView(
      padding: const EdgeInsets.all(24),
      children: [
        // After "Close anyway" the alarm screen usually closes onto this
        // page: its Stop must be here too.
        if (_watch.soundMayBeOn)
          Padding(
            padding: const EdgeInsets.only(bottom: 16),
            child: SoundMayBeOnStrip(watch: _watch),
          ),
        if (_watch.restoreError != null)
          RestoreErrorBanner(watch: _watch, margin: EdgeInsets.zero),
        if (_watch.monitorLost) notice(monitorLostText),
        if (_watch.serviceError != null) notice(_watch.serviceError!),
        if (_watch.notificationWarning != null)
          notice(_watch.notificationWarning!),
        if (_watch.fullScreenWarning != null)
          FullScreenNotice(
            text: _watch.fullScreenWarning!,
            onTurnOn: _watch.openFullScreenSettings,
          ),
        if (_watch.soundPlayerWarning != null)
          notice(
            _watch.soundPlayerWarning!,
            key: const Key('soundPlayerNotice'),
          ),
        if (!_watch.allowedHere) ...[
          if (armed) ...[_status(context), const SizedBox(height: 24)],
          notice(anchorNotHereText, key: const Key('anchorNotHere')),
          if (_error != null) notice(_error!, key: const Key('anchorError')),
          if (armed) _liftButton(context),
        ] else ...[
          if (widget.limitation != null) notice(widget.limitation!),
          _status(context),
          const SizedBox(height: 24),
          Text(
            radius == null ? 'Radius' : 'Radius ${radius.round()} m',
            style: theme.textTheme.headlineSmall,
          ),
          if (!armed)
            SizedBox(
              height: DhruvaSizes.of(context).button,
              child: Slider(
                key: const Key('radiusSlider'),
                min: minRadiusM,
                max: maxRadiusM,
                divisions: ((maxRadiusM - minRadiusM) / 5).round(),
                value: _radius,
                label: '${_radius.round()} m',
                onChanged: (v) => setState(() => _radius = v),
              ),
            ),
          const SizedBox(height: 16),
          if (_error != null) notice(_error!, key: const Key('anchorError')),
          if (!armed)
            SizedBox(
              height: 72,
              child: FilledButton.icon(
                key: const Key('dropAnchorButton'),
                style: FilledButton.styleFrom(
                  textStyle: const TextStyle(
                    fontSize: 26,
                    fontWeight: FontWeight.w800,
                  ),
                ),
                onPressed: _drop,
                icon: const Icon(Icons.anchor),
                label: const Text('Drop anchor here'),
              ),
            )
          else
            _liftButton(context),
        ],
      ],
    );
  }

  Widget _status(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return Container(
      key: const Key('anchorStatus'),
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        color: _watch.state.isAlarm ? scheme.primary : null,
        border: Border.all(color: scheme.primary, width: 3),
        borderRadius: BorderRadius.circular(8),
      ),
      child: Text(
        _watch.statusText,
        style: theme.textTheme.headlineMedium?.copyWith(
          color: _watch.state.isAlarm ? scheme.onPrimary : null,
          fontWeight: FontWeight.w800,
        ),
      ),
    );
  }

  Widget _liftButton(BuildContext context) => SizedBox(
    height: DhruvaSizes.of(context).button,
    child: OutlinedButton(
      key: const Key('liftAnchorButton'),
      style: OutlinedButton.styleFrom(
        side: BorderSide(
          color: Theme.of(context).colorScheme.primary,
          width: 2,
        ),
        textStyle: const TextStyle(fontSize: 22),
      ),
      onPressed: _lift,
      child: const Text('Turn the anchor watch off'),
    ),
  );
}

/// "Anchor alarm could not be restored — re-arm it": stays on the chart
/// and the anchor page until the user arms or dismisses it.
class RestoreErrorBanner extends StatelessWidget {
  const RestoreErrorBanner({
    super.key,
    required this.watch,
    this.onOpen,
    this.margin = const EdgeInsets.all(8),
  });

  final AnchorWatch watch;

  /// Opens the anchor page; null when already on it.
  final VoidCallback? onOpen;
  final EdgeInsets margin;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final err = watch.restoreError;
    if (err == null) return const SizedBox.shrink();
    return Container(
      key: const Key('restoreErrorBanner'),
      margin: margin,
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        color: scheme.surface,
        border: Border.all(color: scheme.primary, width: 4),
        borderRadius: BorderRadius.circular(8),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            'Anchor alarm could not be restored — re-arm it',
            style: theme.textTheme.headlineSmall?.copyWith(
              fontWeight: FontWeight.w900,
            ),
          ),
          const SizedBox(height: 8),
          Text(err, style: theme.textTheme.titleMedium),
          const SizedBox(height: 8),
          Wrap(
            spacing: 16,
            runSpacing: 8,
            children: [
              if (onOpen != null)
                SizedBox(
                  height: DhruvaSizes.of(context).button,
                  child: FilledButton(
                    key: const Key('openAnchorFromBanner'),
                    onPressed: onOpen,
                    child: const Text('Re-arm'),
                  ),
                ),
              SizedBox(
                height: DhruvaSizes.of(context).button,
                child: OutlinedButton(
                  key: const Key('dismissRestoreError'),
                  onPressed: watch.dismissRestoreError,
                  child: const Text('Dismiss'),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

/// After the alarm screen was closed with the sound maybe still on: a
/// Stop that only silences the player, until a stop works.
class SoundMayBeOnStrip extends StatelessWidget {
  const SoundMayBeOnStrip({super.key, required this.watch});

  final AnchorWatch watch;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return Material(
      key: const Key('soundMayBeOnStrip'),
      color: scheme.surface,
      child: Container(
        constraints: const BoxConstraints(minHeight: 72),
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
        decoration: BoxDecoration(
          border: Border(bottom: BorderSide(color: scheme.primary, width: 4)),
        ),
        // A Wrap, not a Row: in a narrow column, or at a large text scale,
        // the Stop button goes under the text instead of off the edge.
        child: Wrap(
          alignment: WrapAlignment.spaceBetween,
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: 12,
          runSpacing: 8,
          children: [
            Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(Icons.volume_up, color: scheme.primary),
                const SizedBox(width: 12),
                Flexible(
                  child: Text(
                    soundMayBeOnStripText,
                    style: theme.textTheme.titleLarge?.copyWith(
                      color: scheme.primary,
                      fontWeight: FontWeight.w900,
                    ),
                  ),
                ),
              ],
            ),
            // Full size in every Size setting: it stops an alarm sound.
            SizedBox(
              height: 56,
              child: FilledButton(
                key: const Key('soundMayBeOnStopButton'),
                // Always enabled; a tap during a stop in flight is ignored.
                onPressed: watch.silenceSound,
                style: FilledButton.styleFrom(
                  backgroundColor: scheme.primary,
                  foregroundColor: scheme.onPrimary,
                  textStyle: const TextStyle(
                    fontSize: 24,
                    fontWeight: FontWeight.w900,
                  ),
                ),
                child: Text(watch.silencing ? 'Stopping…' : 'Stop'),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// "Full-screen alarm is off", with a button to the system page that turns
/// it on. The alarm does not need it: it sounds and shows a notification
/// either way.
class FullScreenNotice extends StatelessWidget {
  const FullScreenNotice({
    super.key,
    required this.text,
    required this.onTurnOn,
  });

  final String text;
  final Future<void> Function() onTurnOn;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return Container(
      key: const Key('fullScreenNotice'),
      margin: const EdgeInsets.only(bottom: 16),
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        border: Border.all(color: scheme.primary, width: 3),
        borderRadius: BorderRadius.circular(8),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(text, style: theme.textTheme.titleLarge),
          const SizedBox(height: 8),
          OutlinedButton(
            key: const Key('fullScreenTurnOn'),
            style: OutlinedButton.styleFrom(
              minimumSize: DhruvaSizes.of(context).dialogButton,
              side: BorderSide(color: scheme.primary, width: 2),
            ),
            onPressed: onTurnOn,
            child: const Text('Turn on full-screen alarm'),
          ),
        ],
      ),
    );
  }
}

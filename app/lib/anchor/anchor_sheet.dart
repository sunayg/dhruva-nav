// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/clear_dialog.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/page_strips.dart';
import 'alarm_service.dart' show alarmLimitation;
import 'anchor_watch.dart';

const boatGpsQuestion = 'Is this device fixed on the boat?';

/// Under the question.
const boatGpsNeeds = 'The anchor alarm needs a device that stays aboard.';

/// Where the anchor watch would be, on a phone or tablet (#86).
const anchorNotHereText =
    'The anchor watch runs only on an always-on device with a fixed GPS on '
    "the boat, not on a phone's or tablet's own GPS.";

const carriedDeviceText =
    'No anchor alarm on a carried device: it moves without the boat. Use one '
    'that stays aboard.';

/// The anchor page: drop anchor with a radius, then watch the distance.
/// A full page (not a bottom sheet) so the SIMULATOR banner and the big
/// buttons always fit.
class AnchorSheet extends StatefulWidget {
  const AnchorSheet({
    super.key,
    required this.api,
    required this.watch,
    this.limitation,
    this.onPreviewRadius,
  });

  final EngineApi api;
  final AnchorWatch watch;

  /// What this platform cannot do in the background; see [alarmLimitation].
  final String? limitation;

  /// The slider's radius in metres while the sheet is open and the watch
  /// is not armed; null when it closes or arms. Display only: the chart
  /// draws a dashed circle from it. Never arms or saves anything.
  final ValueChanged<double?>? onPreviewRadius;

  @override
  State<AnchorSheet> createState() => _AnchorSheetState();
}

class _AnchorSheetState extends State<AnchorSheet> {
  /// Sheets alive now. When the window crosses the width cut-off the place
  /// is built anew: the old one's "gone" must not undo the new one's radius.
  static int _live = 0;

  double _radius = defaultRadiusM;
  String? _error;

  /// The person has not tried to arm since the slider last moved: a refused
  /// arm takes the preview away until the slider moves again.
  bool _previewOn = true;
  double? _sent;
  ValueChanged<double?>? _report;

  AnchorWatch get _watch => widget.watch;

  /// This page's route, told to the app so the strips above the page leave
  /// out the notices this page shows itself (#124).
  Route<dynamic>? _route;
  ChartStripsLink? _strips;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final route = ModalRoute.of(context);
    final strips = ChartStripsLink.maybeOf(context);
    if (route == _route && strips == _strips) return;
    if (_route case final r?) _strips?.anchorPageOut(r);
    _route = route;
    _strips = strips;
    if (route != null) strips?.anchorPageIn(route);
  }

  @override
  void initState() {
    super.initState();
    _live++;
    _report = widget.onPreviewRadius;
    _watch.addListener(_syncPreview);
  }

  @override
  void didUpdateWidget(AnchorSheet old) {
    super.didUpdateWidget(old);
    if (old.watch != widget.watch) {
      old.watch.removeListener(_syncPreview);
      widget.watch.addListener(_syncPreview);
    }
    if (old.onPreviewRadius != widget.onPreviewRadius) {
      _report = widget.onPreviewRadius;
      _sent = null;
    }
  }

  @override
  void dispose() {
    if (_route case final r?) _strips?.anchorPageOut(r);
    _watch.removeListener(_syncPreview);
    _live--;
    final report = _report;
    if (report != null && _sent != null) {
      // After this frame, and only if no newer sheet took over.
      SchedulerBinding.instance.addPostFrameCallback((_) {
        if (_live == 0) report(null);
      });
    }
    super.dispose();
  }

  /// Tells the chart what to draw. Straight away from an event; after the
  /// frame when called while building.
  void _syncPreview() {
    final want = !_watch.armed && _watch.allowedHere && _previewOn
        ? _radius
        : null;
    if (want == _sent) return;
    _sent = want;
    void send() {
      if (mounted && _sent == want) _report?.call(want);
    }

    if (SchedulerBinding.instance.schedulerPhase ==
        SchedulerPhase.persistentCallbacks) {
      SchedulerBinding.instance.addPostFrameCallback((_) => send());
    } else {
      send();
    }
  }

  Future<void> _drop() async {
    setState(() {
      _error = null;
      _previewOn = false;
    });
    _syncPreview();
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
    final yes = await showClearDialog<bool>(
      context: context,
      barrierDismissible: false,
      builder: (dialog) => AlertDialog(
        scrollable: true,
        title: const Text(boatGpsQuestion),
        content: const Text(boatGpsNeeds),
        actions: [
          TextButton(
            key: const Key('boatGpsNo'),
            style: TextButton.styleFrom(
              minimumSize: DhruvaSizes.of(dialog).dialogButton,
            ),
            onPressed: () => Navigator.of(dialog).pop(false),
            child: const Text('Carried'),
          ),
          TextButton(
            key: const Key('boatGpsYes'),
            style: TextButton.styleFrom(
              minimumSize: DhruvaSizes.of(dialog).dialogButton,
            ),
            onPressed: () => Navigator.of(dialog).pop(true),
            child: const Text('Fixed'),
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
    _syncPreview();
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final armed = _watch.armed;
    final radius = armed ? _watch.config?.radiusM : _radius;
    final sizes = DhruvaSizes.of(context);

    Widget notice(String text, {Key? key}) => Container(
      key: key,
      margin: EdgeInsets.only(bottom: sizes.gap),
      padding: EdgeInsets.all(sizes.noticePad),
      decoration: BoxDecoration(
        border: Border.all(color: scheme.primary, width: sizes.noticeBorder),
        borderRadius: BorderRadius.circular(sizes.noticeRadius),
      ),
      child: Text(text, style: sizes.rowDetail(theme.textTheme)),
    );
    // Words that are no fault stand plain.
    Widget note(String text, {Key? key}) => Padding(
      key: key,
      padding: EdgeInsets.only(bottom: sizes.gap),
      child: Text(text, style: sizes.rowDetail(theme.textTheme)),
    );
    // In the app the strip on top says the state while the watch is on: the
    // page gives its figures instead of the same sentence.
    final figures =
        armed &&
        !_watch.state.isAlarm &&
        ChartStripsLink.maybeOf(context) != null;

    return ListView(
      padding: EdgeInsets.all(sizes.pagePad),
      children: [
        // After "Close anyway" the alarm screen usually closes onto this
        // page: its Stop must be here too.
        if (_watch.soundMayBeOn)
          Padding(
            padding: EdgeInsets.only(bottom: sizes.gap),
            child: SoundMayBeOnStrip(watch: _watch),
          ),
        if (_watch.restoreError != null)
          RestoreErrorBanner(watch: _watch, margin: EdgeInsets.zero),
        if (_watch.monitorLost) notice(monitorLostText),
        if (_watch.serviceError != null) notice(_watch.serviceError!),
        if (_watch.notificationWarning != null)
          notice(_watch.notificationWarning!),
        if (_watch.soundPlayerWarning != null)
          notice(
            _watch.soundPlayerWarning!,
            key: const Key('soundPlayerNotice'),
          ),
        if (!_watch.allowedHere) ...[
          if (armed) ...[_status(context), SizedBox(height: sizes.gap)],
          note(anchorNotHereText, key: const Key('anchorNotHere')),
          if (_error != null) notice(_error!, key: const Key('anchorError')),
          if (armed) _liftButton(context),
        ] else ...[
          if (widget.limitation != null) note(widget.limitation!),
          if (figures) _figures(context, radius) else _status(context),
          SizedBox(height: sizes.gap),
          if (!figures)
            Text(
              radius == null ? 'Radius' : 'Radius ${radius.round()} m',
              style: sizes.rowTitle(theme.textTheme),
            ),
          if (!armed)
            SizedBox(
              height: DhruvaSizes.of(context).button,
              child: Slider(
                key: const Key('radiusSlider'),
                padding: EdgeInsets.symmetric(
                  horizontal: sizes.sliderThumbRadius,
                ),
                min: minRadiusM,
                max: maxRadiusM,
                divisions: ((maxRadiusM - minRadiusM) / 5).round(),
                value: _radius,
                label: '${_radius.round()} m',
                onChanged: (v) => setState(() {
                  _radius = v;
                  _previewOn = true;
                  _syncPreview();
                }),
              ),
            ),
          SizedBox(height: sizes.gap),
          if (_error != null) notice(_error!, key: const Key('anchorError')),
          if (!armed)
            FilledButton.icon(
              key: const Key('dropAnchorButton'),
              style: FilledButton.styleFrom(
                // A least height, so large text is never cut.
                minimumSize: Size(sizes.buttonMinWidth, sizes.button),
                textStyle: _buttonText(theme),
              ),
              onPressed: _drop,
              icon: const Icon(Icons.anchor),
              label: const Text('Drop anchor'),
            )
          else
            _liftButton(context),
        ],
      ],
    );
  }

  TextStyle? _buttonText(ThemeData theme) =>
      theme.textTheme.titleLarge?.copyWith(fontWeight: FontWeight.w800);

  /// The state in one large line; in a filled box when it is a fault.
  Widget _status(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final sizes = DhruvaSizes.of(context);
    final fault = _watch.state.isAlarm;
    final line = Text(
      _watch.statusText,
      style: sizes
          .figure(theme.textTheme)
          ?.copyWith(color: fault ? scheme.onPrimary : null),
    );
    const key = Key('anchorStatus');
    if (!fault) return KeyedSubtree(key: key, child: line);
    return Container(
      key: key,
      padding: EdgeInsets.all(sizes.noticePad),
      decoration: BoxDecoration(
        color: scheme.primary,
        borderRadius: BorderRadius.circular(sizes.noticeRadius),
      ),
      child: line,
    );
  }

  /// The distance to the anchor and the radius, while watching.
  Widget _figures(BuildContext context, double? radius) {
    final text = Theme.of(context).textTheme;
    final sizes = DhruvaSizes.of(context);
    Widget figure(String name, String value) => Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(name, style: sizes.rowDetail(text)),
        Text(value, style: sizes.figure(text)),
      ],
    );
    return Wrap(
      key: const Key('anchorStatus'),
      spacing: sizes.sectionGap,
      runSpacing: sizes.gapSmall,
      children: [
        figure('Distance', _watch.distanceText),
        figure('Radius', radius == null ? '—' : '${radius.round()} m'),
      ],
    );
  }

  /// It stands under the status line, which says the watch is on, so its
  /// two words are enough; a screen reader hears what it turns off.
  Widget _liftButton(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return OutlinedButton(
      key: const Key('liftAnchorButton'),
      style: OutlinedButton.styleFrom(
        minimumSize: Size(sizes.buttonMinWidth, sizes.button),
        side: BorderSide(
          color: theme.colorScheme.primary,
          width: sizes.noteBorder,
        ),
        textStyle: _buttonText(theme),
      ),
      onPressed: _lift,
      child: const Text(
        'Turn off',
        semanticsLabel: 'Turn the anchor watch off',
      ),
    );
  }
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
    final sizes = DhruvaSizes.of(context);
    final err = watch.restoreError;
    if (err == null) return const SizedBox.shrink();
    return Container(
      key: const Key('restoreErrorBanner'),
      margin: margin,
      padding: EdgeInsets.all(sizes.noticePad),
      decoration: BoxDecoration(
        color: scheme.surface,
        border: Border.all(color: scheme.primary, width: sizes.outlineWidth),
        borderRadius: BorderRadius.circular(sizes.noticeRadius),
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
          SizedBox(height: sizes.gapSmall),
          Text(err, style: theme.textTheme.titleMedium),
          SizedBox(height: sizes.gapSmall),
          Wrap(
            spacing: sizes.gapLarge,
            runSpacing: sizes.gapSmall,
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
    final sizes = DhruvaSizes.of(context);
    return Material(
      key: const Key('soundMayBeOnStrip'),
      color: scheme.surface,
      child: Container(
        constraints: BoxConstraints(minHeight: sizes.soundStripMin),
        padding: EdgeInsets.symmetric(
          horizontal: sizes.gapLarge,
          vertical: sizes.gapSmall,
        ),
        decoration: BoxDecoration(
          border: Border(
            bottom: BorderSide(
              color: scheme.primary,
              width: sizes.outlineWidth,
            ),
          ),
        ),
        // A Wrap, not a Row: in a narrow column, or at a large text scale,
        // the Stop button goes under the text instead of off the edge.
        child: Wrap(
          alignment: WrapAlignment.spaceBetween,
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: sizes.gap,
          runSpacing: sizes.gapSmall,
          children: [
            Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(Icons.volume_up, color: scheme.primary),
                SizedBox(width: sizes.gap),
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
              height: sizes.alarmButton,
              child: FilledButton(
                key: const Key('soundMayBeOnStopButton'),
                // Always enabled; a tap during a stop in flight is ignored.
                onPressed: watch.silenceSound,
                style: FilledButton.styleFrom(
                  backgroundColor: scheme.primary,
                  foregroundColor: scheme.onPrimary,
                  textStyle: theme.textTheme.headlineSmall?.copyWith(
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

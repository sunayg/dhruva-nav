// SPDX-License-Identifier: GPL-3.0-or-later

/// The "On this device" heading with "Check updates" and its answer. Nothing
/// is asked of the server until the tap; updates download on Wi-Fi only. The
/// answer lasts as long as the page.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../downloads/download_widgets.dart' show serverErrorText;
import '../downloads/downloads_controller.dart';
import '../downloads/network_state.dart';
import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart' show errorText;
import '../widgets/quiet_row.dart' show MainButton;
import 'chart_import_controller.dart' show formatBytes;
import 'settings_widgets.dart';

const updatesWaitLine = 'Updates wait for Wi-Fi.';

const unknownNetworkLine =
    "Updates are for Wi-Fi, and Dhruva can't tell the network type. Update "
    'only if you are not on mobile data.';

class UpdatesSection extends StatefulWidget {
  const UpdatesSection({
    super.key,
    required this.api,
    required this.downloads,
    required this.network,
  });

  final EngineApi api;

  /// Null without downloads: then only the heading shows.
  final DownloadsController? downloads;
  final NetworkState network;

  @override
  State<UpdatesSection> createState() => _UpdatesSectionState();
}

class _UpdatesSectionState extends State<UpdatesSection> {
  EngineApi get _api => widget.api;

  bool _packs = false;
  bool _checking = false;
  bool _updating = false;
  List<PackUpdateDto>? _found;
  String? _error;

  /// Null until the network has answered: no Update until then.
  bool? _metered;
  bool? _unknown;

  /// Downloads that had finished when the answer came: only a later one
  /// takes its pack off the answer.
  final _done = <String>{};
  StreamSubscription<bool>? _netSub;
  StreamSubscription<EngineEventDto>? _sub;

  @override
  void initState() {
    super.initState();
    final downloads = widget.downloads;
    if (downloads == null) return;
    downloads.addListener(_jobsChanged);
    _sub = _api.events().listen((e) {
      if (e.kind == EngineEventKind.chartsChanged) unawaited(_loadPacks());
    });
    _netSub = widget.network.meteredChanges.listen((m) {
      if (mounted) setState(() => _metered = m);
    });
    unawaited(_loadPacks());
    unawaited(
      widget.network.metered().then((m) {
        if (mounted) setState(() => _metered = m);
      }),
    );
    unawaited(
      widget.network.unknown().then((u) {
        if (mounted) setState(() => _unknown = u);
      }),
    );
  }

  @override
  void dispose() {
    widget.downloads?.removeListener(_jobsChanged);
    _sub?.cancel();
    _netSub?.cancel();
    super.dispose();
  }

  /// Also drops a pack removed since the check: Update would bring it back.
  Future<void> _loadPacks() async {
    try {
      final packs = await _api.installedPacks();
      if (!mounted) return;
      final here = {for (final p in packs) '${p.sourceId}/${p.packId}'};
      final found = _found;
      final kept = found == null
          ? null
          : [
              for (final u in found)
                if (here.contains(_key(u))) u,
            ];
      setState(() {
        _packs = packs.isNotEmpty;
        _found = kept;
      });
      if (kept != null) widget.downloads!.noteUpdates(kept);
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = errorText(e));
    }
  }

  void _jobsChanged() {
    if (!mounted) return;
    final found = _found;
    setState(() {
      if (found == null) return;
      final finished = <String>{};
      for (final j in widget.downloads!.jobs) {
        if (j.phase != JobPhaseDto.done) {
          _done.remove(j.id);
        } else if (_done.add(j.id)) {
          finished.add('${j.sourceId}/${j.packId}');
        }
      }
      if (finished.isEmpty) return;
      _found = [
        for (final u in found)
          if (!finished.contains(_key(u))) u,
      ];
      widget.downloads!.noteUpdates(_found!);
    });
  }

  static String _key(PackUpdateDto u) => '${u.pack.sourceId}/${u.pack.packId}';

  /// Newer on the server and not already being downloaded.
  List<PackUpdateDto> get _pending => [
    for (final u in _found ?? const <PackUpdateDto>[])
      if (u.newer &&
          u.error == null &&
          !widget.downloads!.jobs.any(
            (j) =>
                j.phase != JobPhaseDto.done &&
                '${j.sourceId}/${j.packId}' == _key(u),
          ))
        u,
  ];

  /// One HEAD request per pack. The page may be gone before the answer.
  Future<void> _check() async {
    setState(() {
      _checking = true;
      _error = null;
    });
    try {
      final found = await _api.checkUpdates();
      if (!mounted) return;
      widget.downloads!.noteUpdates(found);
      _done
        ..clear()
        ..addAll([
          for (final j in widget.downloads!.jobs)
            if (j.phase == JobPhaseDto.done) j.id,
        ]);
      setState(() => _found = found);
      // A pack may have been removed while the server was asked.
      await _loadPacks();
    } on BridgeError catch (e) {
      final said = serverErrorText(
        e,
        'the chart list',
        answered: "Can't check for updates. Try again later.",
      );
      if (mounted) setState(() => _error = said);
    } finally {
      if (mounted) setState(() => _checking = false);
    }
  }

  /// Queues every newer pack, one after another: the engine takes one call
  /// to the server at a time.
  Future<void> _update() async {
    var anyway = false;
    if (_unknown == true) {
      // The yes is for this update only.
      anyway = await settingsConfirm(
        context,
        title: 'Update now?',
        body: unknownNetworkLine,
        okLabel: 'Update',
        okKey: const Key('updateAnywayOk'),
      );
      if (!anyway || !mounted) return;
    }
    final downloads = widget.downloads!;
    final network = widget.network;
    final api = _api;
    setState(() {
      _updating = true;
      _error = null;
    });
    String? error;
    for (final u in _pending) {
      try {
        // Asked as metered when the network is (or may be): the engine then
        // refuses an update, which is its rule, not this page's.
        final metered =
            await network.metered() || (await network.unknown() && !anyway);
        await downloads.start(u.pack.sourceId, u.pack.packId, metered: metered);
      } on BridgeError catch (e) {
        final said = serverErrorText(e, 'the chart server');
        error ??= '${api.chartFolderName(u.pack.folder)}: $said';
      }
    }
    if (mounted) {
      setState(() {
        _updating = false;
        _error = error;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final text = theme.textTheme;
    final warning = theme.extension<DhruvaColors>()?.warning;
    final found = _found;
    final pending = found == null ? const <PackUpdateDto>[] : _pending;
    final total = pending.fold(0, (n, u) => n + u.length.toInt());
    return Padding(
      padding: EdgeInsets.symmetric(horizontal: sizes.pagePad + 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          SizedBox(height: sizes.sectionGap),
          Wrap(
            alignment: WrapAlignment.spaceBetween,
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: sizes.gap,
            children: [
              Text(
                'On this device',
                style: text.titleMedium?.copyWith(fontWeight: FontWeight.w800),
              ),
              if (_packs && pending.isEmpty)
                TextButton(
                  key: const Key('checkUpdatesButton'),
                  style: TextButton.styleFrom(
                    minimumSize: Size(sizes.button, sizes.button),
                  ),
                  onPressed: _checking || _updating ? null : _check,
                  child: Text(_checking ? 'Checking…' : 'Check updates'),
                ),
            ],
          ),
          if (pending.isNotEmpty) ...[
            Wrap(
              alignment: WrapAlignment.spaceBetween,
              crossAxisAlignment: WrapCrossAlignment.center,
              spacing: sizes.gap,
              runSpacing: sizes.gapSmall,
              children: [
                Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      pending.length == 1
                          ? '1 update'
                          : '${pending.length} updates',
                      style: sizes.rowTitle(text),
                    ),
                    Text(
                      '${formatBytes(total)} to download',
                      style: sizes.rowDetail(text),
                    ),
                  ],
                ),
                MainButton(
                  key: const Key('updateAllButton'),
                  minimumSize: Size(sizes.buttonMinWidth, sizes.button),
                  onPressed: _metered == false && _unknown != null && !_updating
                      ? _update
                      : null,
                  label: const Text('Update'),
                ),
              ],
            ),
            if (_metered == true)
              Text(
                updatesWaitLine,
                key: const Key('wifiOnlyNotice'),
                style: text.bodyLarge?.copyWith(color: warning),
              ),
          ],
          if (found != null && found.every((u) => !u.newer && u.error == null))
            Text('Everything is up to date.', style: text.bodyLarge),
          for (final u in found ?? const <PackUpdateDto>[])
            if (u.error != null)
              Text(
                'Could not check ${_api.chartFolderName(u.pack.folder)}. '
                '${u.error}',
                key: Key('updateFailed_${u.pack.packId}'),
                style: text.bodyLarge?.copyWith(color: warning),
              ),
          if (_error != null)
            settingsNotice(theme, _error!, key: const Key('updatesError')),
        ],
      ),
    );
  }
}

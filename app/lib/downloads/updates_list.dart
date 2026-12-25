// SPDX-License-Identifier: GPL-3.0-or-later

/// Updates of downloaded packs (mock F). Nothing is asked of the server
/// until "Check for updates" is tapped; updates download on Wi-Fi only.
/// The engine compares the files; this shows what it found.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/chart_import_controller.dart' show formatBytes;
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'download_widgets.dart';
import 'downloads_controller.dart';
import 'network_state.dart';

const wifiOnlyLine =
    'You are on mobile data. Updates download on Wi-Fi only. Your current '
    'charts keep working.';

const unknownLine =
    "Updates are for Wi-Fi, and Dhruva can't tell the network type. Tap "
    'Update anyway only if you are not on mobile data. Your current charts '
    'keep working.';

/// Open the updates of downloaded packs over the current page.
Future<void> openUpdates(
  BuildContext context, {
  required EngineApi api,
  required DownloadsController downloads,
  required NetworkState network,
}) => Navigator.of(context).push(
  MaterialPageRoute<void>(
    builder: (_) =>
        UpdatesScreen(api: api, controller: downloads, network: network),
  ),
);

class UpdatesScreen extends StatefulWidget {
  const UpdatesScreen({
    super.key,
    required this.api,
    required this.controller,
    required this.network,
  });

  final EngineApi api;
  final DownloadsController controller;
  final NetworkState network;

  @override
  State<UpdatesScreen> createState() => _UpdatesScreenState();
}

class _UpdatesScreenState extends State<UpdatesScreen> {
  List<SourceDto> _sources = const [];
  List<InstalledPackDto> _installed = const [];
  List<PackUpdateDto>? _found;

  /// The progress shows (Cancel hides it).
  bool _checking = false;

  /// A server call of this screen is running, cancelled or not: the
  /// engine takes one at a time, so Check and Update wait until it ends.
  bool _inFlight = false;
  bool _updating = false;

  /// Raised by each check and by Cancel: an answer of an older check is
  /// dropped.
  int _generation = 0;
  String? _error;

  /// Null until the network has answered: no Update until then.
  bool? _metered;

  /// The network cannot say whether it is metered (Linux without
  /// NetworkManager): updates wait, as on mobile data.
  bool? _unknown;
  StreamSubscription<bool>? _netSub;

  /// Packs whose update was queued here.
  final _started = <String>{};

  @override
  void initState() {
    super.initState();
    unawaited(_loadLocal());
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
    _netSub = widget.network.meteredChanges.listen((m) {
      if (mounted) setState(() => _metered = m);
    });
  }

  @override
  void dispose() {
    unawaited(_netSub?.cancel());
    super.dispose();
  }

  /// The source list and the installed packs: local reads only.
  Future<void> _loadLocal() async {
    try {
      final sources = await widget.api.chartSources();
      final installed = await widget.api.installedPacks();
      if (!mounted) return;
      setState(() {
        _sources = sources;
        _installed = installed;
      });
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = errorText(e));
    }
  }

  /// "Check for updates": one HEAD per pack, on the engine's threads. It
  /// cannot be stopped there; Cancel only drops its answer.
  Future<void> _check() async {
    final gen = ++_generation;
    setState(() {
      _checking = true;
      _inFlight = true;
      _error = null;
    });
    try {
      final found = await widget.api.checkUpdates().whenComplete(() {
        if (mounted) setState(() => _inFlight = false);
      });
      if (!mounted || gen != _generation) return;
      widget.controller.noteUpdates(found);
      setState(() {
        _found = found;
        _checking = false;
      });
    } on BridgeError catch (e) {
      if (!mounted || gen != _generation) return;
      setState(() {
        _error = errorText(e);
        _checking = false;
      });
    }
  }

  /// Drops the answer and hides the progress. The engine's call runs on
  /// to its end; Check comes back then.
  void _cancelCheck() => setState(() {
    _generation++;
    _checking = false;
  });

  /// [anyway]: the network type is unknown and the user tapped "Update
  /// anyway", saying it is not mobile data. That yes is for this update
  /// only; the engine still refuses an update asked for as metered.
  Future<void> _update(InstalledPackDto p, {bool anyway = false}) async {
    setState(() {
      _error = null;
      _updating = true;
    });
    try {
      // Asked as metered when the network is (or may be): the engine then
      // refuses an update, which is its rule, not this screen's.
      await widget.controller.start(
        p.sourceId,
        p.packId,
        metered: _metered != false || (_unknown != false && !anyway),
      );
      if (mounted) setState(() => _started.add('${p.sourceId}/${p.packId}'));
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = errorText(e));
    } finally {
      if (mounted) setState(() => _updating = false);
    }
  }

  bool get _netIdle => !_inFlight && !_updating;

  String _nameOf(InstalledPackDto p) {
    final found = findPack(_sources, p.sourceId, p.packId);
    if (found != null) return found.pack.name;
    final parts = p.folder.split(RegExp(r'[/\\]'));
    return parts.lastWhere((s) => s.isNotEmpty, orElse: () => p.folder);
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final found = _found;
    final rows = <Widget>[
      Padding(
        padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
        child: Wrap(
          spacing: sizes.gapSmall,
          runSpacing: sizes.gapSmall,
          children: [
            downloadButton(
              context,
              key: const Key('checkUpdatesButton'),
              label: 'Check for updates',
              onPressed: !_netIdle || _installed.isEmpty ? null : _check,
            ),
            if (_checking)
              downloadButton(
                context,
                key: const Key('cancelCheckButton'),
                label: 'Cancel',
                filled: false,
                onPressed: _cancelCheck,
              ),
          ],
        ),
      ),
      if (_checking)
        Padding(
          key: const Key('checkingUpdates'),
          padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              LinearProgressIndicator(minHeight: sizes.gapSmall),
              SizedBox(height: sizes.gapSmall),
              Text(
                'Checking ${_installed.length} downloaded packs…',
                style: theme.textTheme.bodyMedium,
              ),
            ],
          ),
        ),
      if (_error != null)
        Notice(key: const Key('updatesError'), child: Text(_error!)),
      if (_installed.isEmpty)
        Text(
          'No downloaded packs.',
          key: const Key('noInstalledPacks'),
          style: theme.textTheme.bodyLarge,
        )
      else if (found != null)
        Text(
          'Checked just now · ${found.length} downloaded '
          '${found.length == 1 ? 'pack' : 'packs'}',
          style: theme.textTheme.bodyMedium,
        ),
      if (found == null)
        for (final p in _installed)
          _row(context, p, p.edition == null ? null : 'Yours: ${p.edition}')
      else
        for (final u in found) _updateRow(context, u),
      if (_metered == true && (found?.any((u) => u.newer) ?? false))
        const Notice(key: Key('wifiOnlyNotice'), child: Text(wifiOnlyLine))
      else if (_unknown == true && (found?.any((u) => u.newer) ?? false))
        const Notice(key: Key('wifiUnknownNotice'), child: Text(unknownLine)),
      Padding(
        padding: EdgeInsets.only(top: sizes.gapSmall),
        child: Text(
          'Dhruva checks only when you tap "Check for updates". The old '
          'edition stays in use until the new one is fully unpacked.',
          style: theme.textTheme.bodyMedium,
        ),
      ),
    ];
    return DhruvaPage(
      api: widget.api,
      title: 'Updates',
      child: ListView(
        padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
        children: rows,
      ),
    );
  }

  Widget _updateRow(BuildContext context, PackUpdateDto u) {
    final p = u.pack;
    final error = u.error;
    if (error != null) return _row(context, p, error);
    if (!u.newer) {
      return _row(
        context,
        p,
        p.edition == null ? 'Up to date' : 'Up to date · ${p.edition}',
      );
    }
    final server = findPack(_sources, p.sourceId, p.packId)?.pack.edition;
    final size = formatBytes(u.length.toInt());
    // The list may still name the edition you have while the file on the
    // server changed: then it is only "newer on server".
    final line = [
      if (p.edition != null) 'Yours: ${p.edition}',
      server == null || server == p.edition
          ? 'newer on server'
          : 'server: $server',
      size,
    ].join(' · ');
    final key = '${p.sourceId}/${p.packId}';
    final Widget action;
    if (_started.contains(key)) {
      action = Text(
        'In Downloads',
        style: Theme.of(context).textTheme.bodyMedium,
      );
    } else {
      // Known mobile data: updates wait for Wi-Fi. Unknown network (Linux
      // without NetworkManager): the user may say it is not mobile data.
      final unknown = _metered == false && _unknown == true;
      action = downloadButton(
        context,
        key: Key('update_${p.packId}'),
        label: unknown
            ? 'Update anyway · $size'
            : _metered == true || _unknown == true
            ? 'Update on Wi-Fi'
            : 'Update · $size',
        onPressed: _metered == false && _unknown != null && _netIdle
            ? () => _update(p, anyway: unknown)
            : null,
      );
    }
    return _row(context, p, line, action: action);
  }

  Widget _row(
    BuildContext context,
    InstalledPackDto p,
    String? line, {
    Widget? action,
  }) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return ConstrainedBox(
      key: Key('installed_${p.packId}'),
      constraints: BoxConstraints(minHeight: sizes.tile),
      child: Padding(
        padding: EdgeInsets.symmetric(vertical: sizes.rowPadV),
        child: Wrap(
          alignment: WrapAlignment.spaceBetween,
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: sizes.gap,
          runSpacing: sizes.gapSmall,
          children: [
            Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(_nameOf(p), style: theme.textTheme.titleMedium),
                if (line != null) Text(line, style: theme.textTheme.bodyMedium),
              ],
            ),
            ?action,
          ],
        ),
      ),
    );
  }
}

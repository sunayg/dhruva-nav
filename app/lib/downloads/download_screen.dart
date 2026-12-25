// SPDX-License-Identifier: GPL-3.0-or-later

/// The Download screen of one region: the form to get (KAP or MBTiles),
/// the sizes the server and the disk say, and the Download button.
/// Opening it makes one size check per form (a network call, because the
/// person opened it); nothing downloads until Download is tapped.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/chart_import_controller.dart' show formatBytes;
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'download_widgets.dart';
import '../widgets/segments.dart';
import 'downloads_controller.dart';
import 'network_state.dart';

const uninstallDownloadsLine = 'Uninstalling Dhruva deletes downloaded charts.';

/// The size check of one form: waiting, answered or failed.
class _Check {
  _Check.loading() : dto = null, error = null;
  _Check.ok(PackCheckDto this.dto) : error = null;
  _Check.failed(Object this.error) : dto = null;

  final PackCheckDto? dto;
  final Object? error;

  bool get loading => dto == null && error == null;
  bool get offline =>
      error is BridgeError &&
      (error! as BridgeError).kind == BridgeErrorKind.noInternet;
}

class DownloadScreen extends StatefulWidget {
  const DownloadScreen({
    super.key,
    required this.api,
    required this.controller,
    required this.network,
    required this.region,
  });

  final EngineApi api;
  final DownloadsController controller;
  final NetworkState network;
  final ChartRegion region;

  @override
  State<DownloadScreen> createState() => _DownloadScreenState();
}

class _DownloadScreenState extends State<DownloadScreen> {
  int _form = 0;
  final _checks = <int, _Check>{};
  bool _metered = false;
  bool _starting = false;
  String? _error;
  StreamSubscription<bool>? _netSub;

  /// The engine runs one server call a person started at a time and says
  /// Busy to a second: this screen's calls (size checks, Download) wait
  /// for each other, and the buttons that start one are off meanwhile.
  Future<void> _netTail = Future<void>.value();
  int _netCalls = 0;

  ChartForm get _chosen => widget.region.forms[_form];

  /// Run [call] after this screen's earlier server calls have ended.
  Future<T> _serial<T>(Future<T> Function() call) async {
    final before = _netTail;
    final done = Completer<void>();
    _netTail = done.future;
    setState(() => _netCalls++);
    try {
      await before;
      return await call();
    } finally {
      done.complete();
      if (mounted) setState(() => _netCalls--);
    }
  }

  @override
  void initState() {
    super.initState();
    unawaited(_check(0));
    unawaited(
      widget.network.metered().then((m) {
        if (mounted) setState(() => _metered = m);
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

  /// One size check per form and visit; a form already asked is not asked
  /// again (unless [again]).
  Future<void> _check(int i, {bool again = false}) async {
    if (_checks.containsKey(i) && !again) return;
    final f = widget.region.forms[i];
    setState(() => _checks[i] = _Check.loading());
    try {
      final dto = await _serial(
        () => widget.api.checkPack(f.source.id, f.pack.id),
      );
      if (mounted) setState(() => _checks[i] = _Check.ok(dto));
    } catch (e) {
      // Whatever went wrong, say so: "Checking" must not hang.
      if (mounted) setState(() => _checks[i] = _Check.failed(e));
    }
  }

  Future<void> _start({required bool metered, bool wait = false}) async {
    final c = _checks[_form]?.dto;
    if (c == null || !c.fits || _starting) return;
    // The size check may be old: the engine asks again (replaceNeeded)
    // when the folder appeared since, and nothing is replaced unasked.
    var replace = false;
    final replaces = c.replaces;
    if (replaces != null) {
      if (!await confirmReplace(context, replaces) || !mounted) return;
      replace = true;
    }
    setState(() {
      _starting = true;
      _error = null;
    });
    try {
      // "Wait for Wi-Fi": queue it, and let the engine hold it until the
      // network is not metered. It is told now, so a late first reading
      // cannot let the job run on mobile data.
      if (wait) await widget.controller.api.setMetered(true);
      final chosen = _chosen;
      Future<String> start() => _serial(
        () => widget.controller.start(
          chosen.source.id,
          chosen.pack.id,
          metered: metered,
          service: !wait,
          replace: replace,
        ),
      );
      String id;
      try {
        id = await start();
      } on BridgeError catch (e) {
        if (!needsReplace(e) || replace || !mounted) rethrow;
        if (!await confirmReplace(context, e.message) || !mounted) {
          if (mounted) setState(() => _starting = false);
          return;
        }
        replace = true;
        id = await start();
      }
      if (mounted) Navigator.of(context).pop(id);
    } on BridgeError catch (e) {
      if (mounted) {
        setState(() {
          _starting = false;
          _error = errorText(e);
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final region = widget.region;
    final src = _chosen.source;
    final pack = _chosen.pack;
    final check = _checks[_form];
    final dto = check?.dto;
    final download = dto?.length ?? pack.bytes;
    final unpacked = dto?.unpackedBytes ?? pack.unpackedBytes;
    final edition = pack.edition;
    final missing = dto == null || dto.fits
        ? BigInt.zero
        : dto.needBytes - dto.freeBytes;
    final noRoom = dto != null && !dto.fits;
    final idle = _netCalls == 0;
    final canStart = dto != null && dto.fits && !_starting && idle;
    Widget pad(Widget w) => Padding(
      padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
      child: w,
    );
    return DhruvaPage(
      api: widget.api,
      title: region.title,
      child: ListView(
        padding: EdgeInsets.symmetric(vertical: sizes.gap),
        children: [
          pad(
            Wrap(
              spacing: sizes.gapSmall,
              runSpacing: sizes.gapSmall,
              children: [
                ChartChip(src.publisher),
                if (src.official)
                  const ChartChip('Official')
                else
                  const ChartChip('Not official', caution: true),
                if (src.planningOnly)
                  const ChartChip('Planning only', caution: true),
              ],
            ),
          ),
          if (src.warning != null)
            pad(
              Notice(
                key: const Key('sourceWarning'),
                child: Text('"${src.warning}"'),
              ),
            ),
          if (region.forms.length > 1)
            Padding(
              padding: EdgeInsets.symmetric(
                horizontal: sizes.pagePad,
                vertical: sizes.gapSmall,
              ),
              child: Segments<int>(
                value: _form,
                onChanged: (i) {
                  setState(() => _form = i);
                  unawaited(_check(i));
                },
                choices: [
                  for (var i = 0; i < region.forms.length; i++)
                    (i, 'form$i', region.forms[i].label),
                ],
              ),
            ),
          pad(
            KvRow(
              'Download',
              formatBytes(download.toInt()),
              valueKey: const Key('downloadSize'),
            ),
          ),
          pad(
            KvRow(
              _chosen.unpacks
                  ? 'On this device after unpacking'
                  : 'On this device',
              formatBytes(unpacked.toInt()),
              valueKey: const Key('unpackedSize'),
            ),
          ),
          if (dto != null)
            pad(
              KvRow(
                'Free space',
                formatBytes(dto.freeBytes.toInt()),
                valueKey: const Key('freeSpace'),
              ),
            ),
          if (edition != null)
            pad(
              KvRow(
                'Edition',
                formatEdition(edition),
                valueKey: const Key('edition'),
              ),
            ),
          pad(KvRow('Licence', src.licence, valueKey: const Key('licence'))),
          pad(
            KvRow(
              'Saved to',
              'Charts / ${dto?.destName ?? '${src.publisher} ${pack.name}'}',
              valueKey: const Key('savedTo'),
            ),
          ),
          if (check != null && check.loading)
            pad(
              Padding(
                padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
                child: Text(
                  'Checking the size with the server…',
                  key: const Key('checking'),
                  style: theme.textTheme.bodyMedium,
                ),
              ),
            ),
          if (check != null && check.offline)
            pad(
              Notice(
                key: const Key('noInternet'),
                child: const Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text('No internet.'),
                    Text('Sizes are from the saved list.'),
                  ],
                ),
              ),
            )
          else if (check?.error != null)
            pad(
              Notice(
                key: const Key('checkError'),
                child: Text(errorText(check!.error!)),
              ),
            ),
          if (noRoom)
            pad(
              Notice(
                key: const Key('noRoom'),
                child: Text.rich(
                  TextSpan(
                    children: [
                      TextSpan(
                        text:
                            'Needs ${formatBytes(missing.toInt())} more '
                            'space.',
                        style: const TextStyle(fontWeight: FontWeight.w700),
                      ),
                      const TextSpan(
                        text:
                            ' Unpacking needs the download and the charts at '
                            'once, plus a safety margin. Free some space or '
                            'pick a smaller pack.',
                      ),
                    ],
                  ),
                ),
              ),
            ),
          if (dto?.replaces != null)
            pad(
              Text(
                'Replaces the charts in ${dto!.replaces}.',
                key: const Key('replaces'),
                style: theme.textTheme.bodyMedium,
              ),
            ),
          if (_metered && dto != null)
            pad(
              Notice(
                key: const Key('meteredWarning'),
                child: Text(
                  'You are on mobile data. This uses '
                  '${formatBytes(download.toInt())} of data.',
                ),
              ),
            ),
          if (_error != null)
            pad(Notice(key: const Key('startError'), child: Text(_error!))),
          pad(
            Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.gap),
              child: Wrap(
                spacing: sizes.gapSmall,
                runSpacing: sizes.gapSmall,
                children: [
                  if (_metered && dto != null) ...[
                    downloadButton(
                      context,
                      key: const Key('useMobileDataButton'),
                      label: 'Use mobile data',
                      onPressed: canStart ? () => _start(metered: true) : null,
                    ),
                    downloadButton(
                      context,
                      key: const Key('waitForWifiButton'),
                      label: 'Wait for Wi-Fi',
                      filled: false,
                      onPressed: canStart
                          ? () => _start(metered: false, wait: true)
                          : null,
                    ),
                  ] else ...[
                    downloadButton(
                      context,
                      key: const Key('downloadButton'),
                      label: 'Download',
                      onPressed: canStart ? () => _start(metered: false) : null,
                    ),
                    downloadButton(
                      context,
                      key: const Key('cancelButton'),
                      label: 'Cancel',
                      filled: false,
                      onPressed: () => Navigator.of(context).maybePop(),
                    ),
                  ],
                  if (check != null && !check.loading && check.dto == null)
                    downloadButton(
                      context,
                      key: const Key('tryAgainButton'),
                      label: 'Try again',
                      filled: false,
                      onPressed: idle ? () => _check(_form, again: true) : null,
                    ),
                ],
              ),
            ),
          ),
          pad(
            Text(
              uninstallDownloadsLine,
              key: const Key('uninstallLine'),
              style: theme.textTheme.bodyMedium,
            ),
          ),
          if (dto != null)
            pad(
              Text(
                'Size checked with the server just now.',
                key: const Key('checkedLine'),
                style: theme.textTheme.bodyMedium,
              ),
            ),
        ],
      ),
    );
  }
}

// SPDX-License-Identifier: GPL-3.0-or-later

/// The Downloads tab of Get charts (mocks D and D2): each job with its
/// progress, why it is paused or failed, and what it added. The engine
/// does the work; this shows the jobs and asks before deleting anything.
library;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/chart_import_controller.dart'
    show formatBytes, formatTimeLeft;
import '../theme.dart';
import '../widgets/dhruva_page.dart' show errorText;
import 'download_result.dart';
import 'download_widgets.dart';
import 'downloads_controller.dart';

/// Under a job that waits for Wi-Fi.
const waitingForWifiLine = 'Tap Resume when you are on Wi-Fi.';

/// Why a job is paused, in the words the list shows.
String pauseLine(PauseWhyDto? why) => switch (why) {
  PauseWhyDto.user || null => 'Paused',
  PauseWhyDto.noInternet => 'Connection lost',
  PauseWhyDto.noAnswer => 'The server stopped responding. Tap Resume.',
  PauseWhyDto.metered => 'Waiting for Wi-Fi',
  PauseWhyDto.changed => 'This pack changed on the server. Starting again.',
  PauseWhyDto.restarted => 'Paused after restart',
  PauseWhyDto.timedOut => 'Paused by Android after 6 hours. Tap Resume.',
  PauseWhyDto.noRoom => 'Not enough space',
  PauseWhyDto.serviceRefused =>
    'Android stopped the download in the background. Tap Resume.',
};

/// A job paused for room: how much more space it needs (the need less
/// the free space at the pause, at least 1 MB), as mock D2 says it.
String noRoomLine(NoRoomDto? room) {
  if (room == null || room.needBytes <= room.freeBytes) {
    return 'The download is kept.';
  }
  final short = (room.needBytes - room.freeBytes).toInt();
  return 'Needs ${formatBytes(short < 1000000 ? 1000000 : short)} more. '
      'The download is kept.';
}

class DownloadsList extends StatefulWidget {
  const DownloadsList({
    super.key,
    required this.api,
    required this.controller,
    required this.sources,
    required this.metered,
    required this.onError,
    this.onShowOnChart,
  });

  final EngineApi api;
  final DownloadsController controller;

  /// The source list, for each job's pack (its area and credit).
  final List<SourceDto> sources;

  /// The network is metered now: Resume asks first.
  final bool metered;

  /// A failed engine call, in words; null clears it.
  final ValueChanged<String?> onError;

  /// Move the chart to a pack's area; no "Show on chart" without it.
  final void Function(PackBoxDto area)? onShowOnChart;

  @override
  State<DownloadsList> createState() => _DownloadsListState();
}

class _DownloadsListState extends State<DownloadsList> {
  DownloadsController get _c => widget.controller;

  Future<void> _run(Future<void> Function() call) async {
    widget.onError(null);
    try {
      await call();
    } on BridgeError catch (e) {
      if (mounted) widget.onError(errorText(e));
    }
  }

  /// Resume. On mobile data, ask first: nothing uses it unasked.
  Future<void> _resume(DownloadJobDto j) async {
    var useMobile = false;
    // An update never uses mobile data: nothing to offer.
    // Only the unpack left (the engine says so): no network, no question.
    if (widget.metered && !j.onlyUnpackLeft && !j.isUpdate) {
      // All bytes here but a new check needed: it may download it all.
      final left = j.doneBytes >= j.totalBytes
          ? j.totalBytes
          : j.totalBytes - j.doneBytes;
      final ok = await showDialog<bool>(
        context: context,
        builder: (dialog) => AlertDialog(
          title: const Text('You are on mobile data.'),
          content: Text('This uses ${formatBytes(left.toInt())} of data.'),
          actions: [
            _dialogButton(dialog, 'waitForWifiButton', 'Wait for Wi-Fi', false),
            _dialogButton(
              dialog,
              'useMobileDataButton',
              'Use mobile data',
              true,
            ),
          ],
        ),
      );
      if (ok != true) return;
      useMobile = true;
    }
    await _run(() async {
      try {
        await _c.resume(j.id, metered: useMobile);
      } on BridgeError catch (e) {
        // The folder now holds the other form of the region: ask first.
        if (!needsReplace(e) || !mounted) rethrow;
        if (!await confirmReplace(context, e.message)) return;
        await _c.resume(j.id, metered: useMobile, replace: true);
      }
    });
  }

  /// Cancel or Discard of a job with data on disk: ask first. A job with
  /// nothing on disk goes at once.
  Future<void> _discard(DownloadJobDto j) async {
    if (j.doneBytes > BigInt.zero) {
      final ok = await showDialog<bool>(
        context: context,
        builder: (dialog) => AlertDialog(
          title: const Text('Discard the download?'),
          content: Text(
            '${formatBytes(j.doneBytes.toInt())} downloaded so far is '
            'deleted.',
          ),
          actions: [
            _dialogButton(dialog, 'keepButton', 'Keep', false),
            _dialogButton(dialog, 'discardConfirmButton', 'Discard', true),
          ],
        ),
      );
      if (ok != true || !mounted) return;
    }
    await _run(() => _c.cancel(j.id));
  }

  static Widget _dialogButton(
    BuildContext dialog,
    String key,
    String label,
    bool answer,
  ) => TextButton(
    key: Key(key),
    style: TextButton.styleFrom(
      minimumSize: DhruvaSizes.of(dialog).dialogButton,
    ),
    onPressed: () => Navigator.of(dialog).pop(answer),
    child: Text(label),
  );

  ({SourceDto source, PackDto pack})? _packOf(DownloadJobDto j) =>
      findPack(widget.sources, j.sourceId, j.packId);

  Future<void> _openResult(DownloadJobDto j) async {
    final found = _packOf(j);
    // The installed pack's own record: its credit, and its folder for a
    // pack the list gives no area (NOAA). Local reads only.
    InstalledPackDto? installed;
    try {
      installed = (await widget.api.installedPacks())
          .where((p) => p.sourceId == j.sourceId && p.packId == j.packId)
          .firstOrNull;
    } on BridgeError {
      installed = null;
    }
    if (!mounted) return;
    final area =
        found?.pack.bbox ??
        (installed == null
            ? null
            : chartsBox(widget.api.charts(), installed.folder));
    final show = widget.onShowOnChart;
    await Navigator.of(context).push<void>(
      MaterialPageRoute<void>(
        builder: (page) => DownloadResultScreen(
          api: widget.api,
          job: j,
          attribution: installed?.attribution ?? found?.source.attribution,
          onShowOnChart: show == null || area == null
              ? null
              : () {
                  Navigator.of(page).pop();
                  show(area);
                },
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final jobs = _c.jobs;
    if (jobs.isEmpty) {
      return Padding(
        padding: EdgeInsets.all(sizes.pagePad),
        child: Text(
          'No downloads.',
          key: const Key('noDownloads'),
          style: theme.textTheme.bodyLarge,
        ),
      );
    }
    final running = jobs
        .where(
          (j) => switch (j.phase) {
            JobPhaseDto.downloading ||
            JobPhaseDto.unpacking ||
            JobPhaseDto.committing => true,
            _ => false,
          },
        )
        .firstOrNull;
    return ListView(
      children: [
        for (final j in jobs) _row(context, j, running),
        Padding(
          padding: EdgeInsets.all(sizes.pagePad),
          child: Text(
            'You can leave this screen or the app. Paused downloads stay '
            'until you resume or discard them.',
            style: theme.textTheme.bodyMedium,
          ),
        ),
      ],
    );
  }

  Widget _row(BuildContext context, DownloadJobDto j, DownloadJobDto? running) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final warning =
        theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.error;
    final total = j.totalBytes.toInt();
    final done = j.doneBytes.toInt();
    // The archive is whole on disk and checked: Resume only unpacks it.
    // The engine decides (it may need a new size check first).
    final whole = j.onlyUnpackLeft;
    final noRoom =
        j.phase == JobPhaseDto.paused && j.pauseWhy == PauseWhyDto.noRoom;
    final failed = j.phase == JobPhaseDto.failed;
    // An update on mobile data waits for Wi-Fi (unless only the unpack is
    // left): Resume is off and nothing offers mobile data.
    final waitsForWifi = j.isUpdate && widget.metered && !whole;
    final resume = waitsForWifi ? null : () => _resume(j);

    final word = switch (j.phase) {
      JobPhaseDto.queued => null,
      JobPhaseDto.downloading => 'downloading',
      JobPhaseDto.unpacking => 'unpacking',
      JobPhaseDto.committing => 'checking',
      JobPhaseDto.paused => noRoom ? 'not enough space' : 'paused',
      JobPhaseDto.done => 'done',
      JobPhaseDto.failed => 'failed',
    };
    final title = word == null ? j.name : '${j.name} · $word';

    // The bar: bytes while downloading or paused, moving while unpacking.
    Widget? bar;
    if (j.phase == JobPhaseDto.unpacking || j.phase == JobPhaseDto.committing) {
      bar = LinearProgressIndicator(minHeight: sizes.gapSmall);
    } else if ((j.phase == JobPhaseDto.downloading ||
            (j.phase == JobPhaseDto.paused && !noRoom)) &&
        total > 0) {
      bar = LinearProgressIndicator(
        value: (done / total).clamp(0.0, 1.0),
        minHeight: sizes.gapSmall,
      );
    }

    String? left;
    String? right;
    switch (j.phase) {
      case JobPhaseDto.queued:
        // A job from an earlier run waits for the first chart scan.
        left = j.waitingForScan
            ? 'Waiting for the chart scan'
            : running == null
            ? 'Waiting'
            : 'Waiting · starts after ${running.name}';
      case JobPhaseDto.downloading:
        final speed = _c.speedOf(j.id);
        left = speed == null
            ? bytesOf(done, total)
            : '${bytesOf(done, total)} · ${formatSpeed(speed)}';
        final t = _c.timeLeftOf(j.id);
        if (t != null) right = formatTimeLeft(t);
      case JobPhaseDto.paused:
        left = noRoom
            ? noRoomLine(j.noRoom)
            : '${bytesOf(done, total)} · '
                  '${waitsForWifi ? pauseLine(PauseWhyDto.metered) : pauseLine(j.pauseWhy)}';
      case JobPhaseDto.failed:
        left = j.failedWhy ?? 'The download failed.';
      case JobPhaseDto.done:
        final n = j.counts?.added.toInt();
        left = n == null
            ? 'Charts added'
            : '$n ${n == 1 ? 'chart' : 'charts'} added';
      case JobPhaseDto.unpacking:
      case JobPhaseDto.committing:
        break;
    }

    Widget button(String key, String label, VoidCallback? fn, bool filled) =>
        downloadButton(
          context,
          key: Key('$key${j.id}'),
          label: label,
          onPressed: fn,
          filled: filled,
        );
    final again = whole ? 'Unpack again' : 'Download again';
    final buttons = switch (j.phase) {
      JobPhaseDto.queued => [
        button('cancel', 'Remove', () => _discard(j), false),
      ],
      JobPhaseDto.downloading => [
        button('pause', 'Pause', () => _run(() => _c.pause(j.id)), false),
        button('cancel', 'Cancel', () => _discard(j), false),
      ],
      // The archive is deleted: Cancel asks as Discard does.
      JobPhaseDto.unpacking => [
        button('cancel', 'Cancel', () => _discard(j), false),
      ],
      // Moving into place: too late to cancel.
      JobPhaseDto.committing => <Widget>[],
      JobPhaseDto.paused => [
        button(
          'resume',
          noRoom && whole ? 'Unpack again' : 'Resume',
          resume,
          true,
        ),
        button('cancel', 'Discard', () => _discard(j), false),
      ],
      JobPhaseDto.failed => [
        button('resume', again, resume, true),
        button(
          'cancel',
          done > 0 ? 'Discard' : 'Dismiss',
          () => _discard(j),
          false,
        ),
      ],
      JobPhaseDto.done => [
        button('details', 'Details', () => _openResult(j), false),
      ],
    };

    final small = theme.textTheme.bodyMedium;
    return Container(
      key: Key('job_${j.id}'),
      padding: EdgeInsets.symmetric(
        horizontal: sizes.pagePad,
        vertical: sizes.gap,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            title,
            style: theme.textTheme.titleMedium?.copyWith(
              color: failed || noRoom ? warning : null,
            ),
          ),
          if (bar != null)
            Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
              child: bar,
            ),
          if (left != null || right != null)
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(child: Text(left ?? '', style: small)),
                if (right != null) ...[
                  SizedBox(width: sizes.gap),
                  Text(right, style: small),
                ],
              ],
            ),
          // Nothing resumes by itself (that would use the network with no
          // tap): say what to do.
          if (j.phase == JobPhaseDto.paused &&
              (waitsForWifi || j.pauseWhy == PauseWhyDto.metered))
            Padding(
              padding: EdgeInsets.only(top: sizes.gapSmall),
              child: Text(
                waitingForWifiLine,
                key: Key('wifiWaitLine${j.id}'),
                style: small,
              ),
            ),
          if (buttons.isNotEmpty)
            Padding(
              padding: EdgeInsets.only(top: sizes.gapSmall),
              child: Wrap(
                spacing: sizes.gapSmall,
                runSpacing: sizes.gapSmall,
                children: buttons,
              ),
            ),
        ],
      ),
    );
  }
}

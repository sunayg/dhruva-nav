// SPDX-License-Identifier: GPL-3.0-or-later

/// What lists say about a download job: the words for its state, and the
/// small card that opens its Download page. The engine does the work; this
/// only shows the job.
library;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/chart_import_controller.dart'
    show formatBytes, formatTimeLeft;
import '../theme.dart';
import 'downloads_controller.dart';

/// Under a job that waits for Wi-Fi.
const waitingForWifiLine = 'Tap Resume when you are on Wi-Fi.';

/// Why a job is paused.
String pauseLine(PauseWhyDto? why) => switch (why) {
  PauseWhyDto.user || null => 'Paused',
  PauseWhyDto.noInternet => 'Connection lost',
  PauseWhyDto.noAnswer => 'The server stopped responding. Tap Resume.',
  PauseWhyDto.metered => 'Waiting for Wi-Fi',
  PauseWhyDto.changed => 'Newer charts found. Starting again.',
  PauseWhyDto.restarted => 'Paused after restart',
  PauseWhyDto.timedOut => 'Paused by Android after 6 hours. Tap Resume.',
  PauseWhyDto.noRoom => 'Not enough space',
  PauseWhyDto.serviceRefused =>
    'Android stopped the download in the background. Tap Resume.',
};

/// A job paused for room: how much more space it needs (the need less
/// the free space at the pause, at least 1 MB).
String noRoomLine(NoRoomDto? room) {
  if (room == null || room.needBytes <= room.freeBytes) {
    return 'The download is kept.';
  }
  final short = (room.needBytes - room.freeBytes).toInt();
  return 'Needs ${formatBytes(short < 1000000 ? 1000000 : short)} more. '
      'The download is kept.';
}

/// Paused for room, or failed: said in the warning colour.
bool jobInTrouble(DownloadJobDto j) =>
    j.phase == JobPhaseDto.failed ||
    (j.phase == JobPhaseDto.paused && j.pauseWhy == PauseWhyDto.noRoom);

/// An update never uses mobile data: on it, it waits (unless only the
/// unpack is left, which needs no network).
bool waitsForWifi(DownloadJobDto j, {required bool metered}) =>
    j.isUpdate && metered && !j.onlyUnpackLeft;

/// The full line about job [j]: its progress, or why it waits, is paused or
/// failed, or what it added.
String jobLine(
  DownloadsController controller,
  DownloadJobDto j, {
  required bool metered,
}) {
  final done = j.doneBytes.toInt();
  final total = j.totalBytes.toInt();
  switch (j.phase) {
    case JobPhaseDto.queued:
      // A job from an earlier run waits for the first chart scan.
      if (j.waitingForScan) return 'Waiting for charts to load';
      final running = controller.jobs
          .where(
            (o) =>
                o.phase == JobPhaseDto.downloading ||
                o.phase == JobPhaseDto.unpacking ||
                o.phase == JobPhaseDto.committing,
          )
          .firstOrNull;
      return running == null
          ? 'Waiting'
          : 'Waiting · starts after ${running.name}';
    case JobPhaseDto.downloading:
      final speed = controller.speedOf(j.id);
      return speed == null
          ? bytesOf(done, total)
          : '${bytesOf(done, total)} · ${formatSpeed(speed)}';
    case JobPhaseDto.unpacking:
      return 'Unpacking';
    case JobPhaseDto.committing:
      return 'Checking';
    case JobPhaseDto.paused:
      if (j.pauseWhy == PauseWhyDto.noRoom) {
        return 'Not enough space. ${noRoomLine(j.noRoom)}';
      }
      final why = waitsForWifi(j, metered: metered)
          ? PauseWhyDto.metered
          : j.pauseWhy;
      return '${bytesOf(done, total)} · ${pauseLine(why)}';
    case JobPhaseDto.failed:
      return j.failedWhy ?? 'The download failed.';
    case JobPhaseDto.done:
      final n = j.counts?.added.toInt();
      return n == null
          ? 'Charts added'
          : '$n ${n == 1 ? 'chart' : 'charts'} added';
  }
}

/// The time left of a downloading job, or null.
String? jobTimeLeft(DownloadsController controller, DownloadJobDto j) {
  final left = j.phase == JobPhaseDto.downloading
      ? controller.timeLeftOf(j.id)
      : null;
  return left == null ? null : formatTimeLeft(left);
}

/// The progress bar: bytes while downloading or paused, moving while
/// unpacking; none otherwise.
Widget? jobBar(BuildContext context, DownloadJobDto j) {
  final height = DhruvaSizes.of(context).gapSmall;
  switch (j.phase) {
    case JobPhaseDto.unpacking || JobPhaseDto.committing:
      return LinearProgressIndicator(minHeight: height);
    case JobPhaseDto.downloading || JobPhaseDto.paused
        when j.totalBytes > BigInt.zero && !jobInTrouble(j):
      return LinearProgressIndicator(
        value: (j.doneBytes / j.totalBytes).clamp(0.0, 1.0),
        minHeight: height,
      );
    default:
      return null;
  }
}

/// A job in a list: its name, bar and one line. A tap opens its page, which
/// has the buttons. The caller rebuilds it when [controller] changes.
class JobCard extends StatelessWidget {
  const JobCard({
    super.key,
    required this.job,
    required this.controller,
    required this.metered,
    required this.onTap,
  });

  final DownloadJobDto job;
  final DownloadsController controller;

  /// The network is metered now.
  final bool metered;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final warning =
        theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.error;
    final bar = jobBar(context, job);
    final left = jobTimeLeft(controller, job);
    final line = [
      jobLine(controller, job, metered: metered),
      ?left,
    ].join(' · ');
    final radius = BorderRadius.circular(sizes.noticeRadius);
    return Padding(
      padding: EdgeInsets.symmetric(
        horizontal: sizes.pagePad,
        vertical: sizes.gapSmall,
      ),
      child: Material(
        color: Colors.transparent,
        shape: RoundedRectangleBorder(
          borderRadius: radius,
          side: BorderSide(
            color: theme.colorScheme.primary,
            width: sizes.noteBorder,
          ),
        ),
        child: InkWell(
          key: Key('job_${job.id}'),
          borderRadius: radius,
          onTap: onTap,
          child: ConstrainedBox(
            constraints: BoxConstraints(minHeight: sizes.tile),
            child: Padding(
              padding: EdgeInsets.all(sizes.noticePad),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(
                    job.name,
                    style: sizes
                        .rowTitle(theme.textTheme)
                        ?.copyWith(color: jobInTrouble(job) ? warning : null),
                  ),
                  if (bar != null)
                    Padding(
                      padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
                      child: bar,
                    ),
                  Text(line, style: sizes.rowDetail(theme.textTheme)),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

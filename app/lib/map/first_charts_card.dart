// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../downloads/area_offer.dart';
import '../downloads/download_widgets.dart';
import '../downloads/downloads_controller.dart';
import '../downloads/downloads_list.dart';
import '../engine/engine_api.dart';
import '../settings/chart_import_controller.dart' show formatBytes;
import '../theme.dart';
import '../widgets/side_strips.dart' show ScrollWithCue;
import '../widgets/quiet_row.dart' show MainButton;

/// The first start's card: where do you sail, the area's charts, and their
/// download. Looks and measures as [NoChartCard]: it takes the width it is
/// given, up to [DhruvaSizes.chartCardMaxWidth], and scrolls in a lower
/// room. It only shows and asks: everything goes out through the callbacks.
class FirstChartsCard extends StatelessWidget {
  const FirstChartsCard({
    super.key,
    required this.state,
    required this.maxHeight,
    required this.onClose,
    required this.onFindPlace,
    required this.onDownload,
    required this.onCancel,
    required this.onAllAreas,
    required this.onAddFiles,
  });

  final FirstCharts state;

  /// The room the chart has for it.
  final double maxHeight;
  final VoidCallback onClose;

  /// The field "Town, sea or country" was tapped.
  final VoidCallback onFindPlace;

  /// "Download" and "Try again".
  final VoidCallback onDownload;

  /// "Cancel", after a yes where data would be deleted.
  final VoidCallback onCancel;
  final VoidCallback onAllAreas;
  final VoidCallback onAddFiles;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return LayoutBuilder(
      builder: (context, box) {
        // Too little room for its buttons: away, never a sliver.
        if (box.maxWidth < sizes.chartCardMinWidth ||
            maxHeight < 2 * sizes.button) {
          return const SizedBox.shrink();
        }
        return ConstrainedBox(
          constraints: BoxConstraints(maxHeight: maxHeight),
          child: SizedBox(
            width: math.min(box.maxWidth, sizes.chartCardMaxWidth),
            child: _card(context),
          ),
        );
      },
    );
  }

  Widget _card(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final title = switch (state) {
      AskPlace() => 'Where do you sail?',
      OfferArea() => 'No charts yet',
      NoArea() => 'No charts to download here.',
    };
    final close = IconButton(
      key: const Key('firstChartsClose'),
      tooltip: 'Close',
      style: IconButton.styleFrom(
        minimumSize: Size.square(sizes.button),
        foregroundColor: theme.colorScheme.onSurface,
      ),
      onPressed: onClose,
      icon: const Icon(Icons.close),
    );
    final (body, buttons) = switch (state) {
      AskPlace() => (
        <Widget>[
          Text(
            'Charts are offered for that place.',
            style: theme.textTheme.bodyMedium,
          ),
          SizedBox(height: sizes.gapSmall),
          _field(context),
        ],
        const <Widget>[],
      ),
      final OfferArea offer => _offer(context, offer),
      NoArea() => (const <Widget>[], [_addFiles(context), _allAreas(context)]),
    };
    return Material(
      key: const Key('firstChartsCard'),
      color: theme.colorScheme.surface,
      clipBehavior: Clip.antiAlias,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(sizes.chartCardRadius),
        side: BorderSide(
          color: theme.colorScheme.outline,
          width: sizes.chartCardBorder,
        ),
      ),
      // In a low room the buttons are below: the edge fades while there is
      // more.
      child: ScrollWithCue(
        shrinkWrap: true,
        fade: true,
        background: theme.colorScheme.surface,
        child: Padding(
          padding: EdgeInsets.fromLTRB(
            sizes.gap,
            sizes.gap,
            sizes.gapSmall,
            sizes.gap,
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(
                    child: Text(
                      title,
                      style: theme.textTheme.titleMedium?.copyWith(
                        fontWeight: FontWeight.w800,
                      ),
                    ),
                  ),
                  close,
                ],
              ),
              // The close button's side has less padding.
              Padding(
                padding: EdgeInsets.only(right: sizes.gapSmall),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    ...body,
                    if (buttons.isNotEmpty) ...[
                      SizedBox(height: sizes.gapSmall),
                      Wrap(
                        spacing: sizes.gapSmall,
                        runSpacing: sizes.gapSmall,
                        children: buttons,
                      ),
                    ],
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  /// Looks like a field; a tap opens the page that has the real one.
  Widget _field(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final radius = BorderRadius.circular(sizes.noticeRadius);
    return Semantics(
      button: true,
      child: InkWell(
        key: const Key('firstChartsPlace'),
        borderRadius: radius,
        onTap: onFindPlace,
        child: InputDecorator(
          decoration: InputDecoration(
            prefixIcon: const Icon(Icons.search),
            border: OutlineInputBorder(borderRadius: radius),
            constraints: BoxConstraints(minHeight: sizes.button),
          ),
          child: Text(
            'Town, sea or country',
            style: theme.textTheme.bodyMedium?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
        ),
      ),
    );
  }

  (List<Widget>, List<Widget>) _offer(BuildContext context, OfferArea offer) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final region = offer.region;
    final job = offer.job;
    final warning =
        theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.error;
    final name = Text(region.title, style: sizes.rowTitle(theme.textTheme));
    Widget line(String text, {Color? colour}) => Text(
      text,
      style: sizes.rowDetail(theme.textTheme)?.copyWith(color: colour),
    );
    if (offer.offline) {
      return (
        [
          name,
          line(
            'No internet. You need it only to get charts, not to use them.',
            colour: warning,
          ),
        ],
        [
          _main(
            context,
            'firstChartsRetry',
            'Try again',
            offer.busy ? null : onDownload,
          ),
          _addFiles(context),
        ],
      );
    }
    // The size of what Download gets.
    final about =
        '${sourceLine(region.source)} · '
        '${formatBytes(region.forms.first.pack.bytes.toInt())}';
    final download = _main(
      context,
      'firstChartsDownload',
      'Download',
      offer.busy ? null : onDownload,
    );
    if (job == null) {
      return ([name, line(about)], [download, _allAreas(context)]);
    }
    final bar = jobBar(context, job);
    final body = [
      name,
      if (bar != null)
        Padding(
          padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
          child: bar,
        ),
      line(_jobWords(job), colour: jobInTrouble(job) ? warning : null),
    ];
    final buttons = switch (job.phase) {
      JobPhaseDto.queued ||
      JobPhaseDto.downloading ||
      JobPhaseDto.unpacking => [
        _second(
          context,
          'firstChartsCancel',
          'Cancel',
          () => unawaited(_cancel(context, job)),
        ),
      ],
      // Moving into place: too late to cancel.
      JobPhaseDto.committing || JobPhaseDto.done => const <Widget>[],
      JobPhaseDto.paused ||
      JobPhaseDto.failed => [download, _allAreas(context)],
    };
    return (body, buttons);
  }

  Future<void> _cancel(BuildContext context, DownloadJobDto job) async {
    if (await confirmDiscard(context, job)) onCancel();
  }

  String _jobWords(DownloadJobDto j) {
    final bytes = bytesOf(j.doneBytes.toInt(), j.totalBytes.toInt());
    return switch (j.phase) {
      JobPhaseDto.queued => 'Waiting',
      JobPhaseDto.downloading => bytes,
      JobPhaseDto.unpacking => 'Unpacking',
      JobPhaseDto.committing => 'Checking',
      JobPhaseDto.paused =>
        j.pauseWhy == PauseWhyDto.noRoom
            ? 'Not enough space. ${noRoomLine(j.noRoom)}'
            : '$bytes · ${pauseLine(j.pauseWhy)}',
      JobPhaseDto.failed => j.failedWhy ?? 'The download failed.',
      JobPhaseDto.done => 'Charts added',
    };
  }

  Widget _main(
    BuildContext context,
    String key,
    String label,
    VoidCallback? onPressed,
  ) {
    final sizes = DhruvaSizes.of(context);
    return MainButton(
      key: Key(key),
      minimumSize: Size(sizes.buttonMinWidth, sizes.button),
      onPressed: onPressed,
      label: Text(label),
    );
  }

  Widget _second(
    BuildContext context,
    String key,
    String label,
    VoidCallback onPressed,
  ) => downloadButton(
    context,
    key: Key(key),
    label: label,
    onPressed: onPressed,
    filled: false,
  );

  Widget _allAreas(BuildContext context) =>
      _second(context, 'firstChartsAll', 'All areas', onAllAreas);

  Widget _addFiles(BuildContext context) =>
      _second(context, 'firstChartsFiles', 'Add files', onAddFiles);
}

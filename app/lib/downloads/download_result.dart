// SPDX-License-Identifier: GPL-3.0-or-later

/// What a finished download added (mock E): the charts, the files that
/// were skipped or could not be read, the credit, and "Show on chart".
library;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/chart_import_controller.dart' show formatBytes;
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'download_widgets.dart';

class DownloadResultScreen extends StatelessWidget {
  const DownloadResultScreen({
    super.key,
    required this.api,
    required this.job,
    this.attribution,
    this.onShowOnChart,
  });

  final EngineApi api;
  final DownloadJobDto job;

  /// The source's credit line, shown on the chart with these charts.
  final String? attribution;

  /// Move the chart to the pack's area; no button without it.
  final VoidCallback? onShowOnChart;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final c = job.counts;
    final added = c?.added.toInt();
    final files = c?.unreadableFiles ?? const <String>[];
    final more = (c?.unreadable.toInt() ?? 0) - files.length;
    final credit = attribution;
    return DhruvaPage(
      api: api,
      title: 'Get charts',
      child: ListView(
        padding: EdgeInsets.all(sizes.pagePad),
        children: [
          Text(
            added == null
                ? '${job.name}: charts added'
                : '${job.name}: $added ${added == 1 ? 'chart' : 'charts'} '
                      'added',
            key: const Key('resultTitle'),
            style: theme.textTheme.titleMedium,
          ),
          if (c != null) ...[
            SizedBox(height: sizes.gapSmall),
            KvRow('On this device', formatBytes(c.bytes.toInt())),
            KvRow('Skipped (not chart files)', '${c.skipped}'),
            KvRow('Could not be read', '${c.unreadable}'),
            for (final f in files) Text(f, style: theme.textTheme.bodyMedium),
            if (more > 0) Text('$more more', style: theme.textTheme.bodyMedium),
            if (c.unreadable > BigInt.zero)
              Text(
                'Skipped; every other chart loads.',
                style: theme.textTheme.bodyMedium,
              ),
          ],
          Padding(
            padding: EdgeInsets.symmetric(vertical: sizes.gap),
            child: Wrap(
              spacing: sizes.gapSmall,
              runSpacing: sizes.gapSmall,
              children: [
                if (onShowOnChart != null)
                  downloadButton(
                    context,
                    key: const Key('showOnChartButton'),
                    label: 'Show on chart',
                    onPressed: onShowOnChart,
                  ),
                downloadButton(
                  context,
                  key: const Key('resultDoneButton'),
                  label: 'Done',
                  filled: false,
                  onPressed: () => Navigator.of(context).maybePop(),
                ),
              ],
            ),
          ),
          if (credit != null) ...[
            Text('Credit', style: theme.textTheme.titleSmall),
            Text(credit, style: theme.textTheme.bodyMedium),
            Text(
              'Shown on the chart while these charts are on screen.',
              style: theme.textTheme.bodyMedium,
            ),
          ],
        ],
      ),
    );
  }
}

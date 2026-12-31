// SPDX-License-Identifier: GPL-3.0-or-later

/// Chart import, Android: screen B (the check before anything is copied)
/// and screen C (progress, and how it ended). The engine does the work;
/// [ChartImportController] runs it. Leaving screen C does not stop the
/// import.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'chart_import_controller.dart';
import 'old_charts.dart';
import 'settings_widgets.dart';

const _nothingAdded = 'Nothing from this import was added.';

/// Screen B. Opens the picker for [request], plans the import and shows
/// what it will do. "Import" starts the copy and moves on to screen C.
class ChartImportCheckScreen extends StatefulWidget {
  const ChartImportCheckScreen({
    super.key,
    required this.api,
    required this.controller,
    required this.request,
    this.onProblemFiles,
  });

  final EngineApi api;
  final ChartImportController controller;
  final ChartImportRequest request;

  /// Opens Problem files; passed on to screen C.
  final VoidCallback? onProblemFiles;

  @override
  State<ChartImportCheckScreen> createState() => _ChartImportCheckScreenState();
}

class _ChartImportCheckScreenState extends State<ChartImportCheckScreen> {
  ChartImportController get _c => widget.controller;

  /// This screen's own `prepare` made the plan that waits in the check.
  bool _ownsPlan = false;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) => _prepare());
  }

  Future<void> _prepare() async {
    // Owned from the start: leaving while it plans drops the plan too.
    _ownsPlan = true;
    final r = await _c.prepare(widget.request);
    if (r == ChartImportPrepare.busy) _ownsPlan = false;
    if (!mounted) return;
    switch (r) {
      case ChartImportPrepare.pickerCancelled:
        Navigator.of(context).maybePop();
      case ChartImportPrepare.busy:
        // One at a time: show the one that is running.
        unawaited(
          Navigator.of(context).pushReplacement(
            nextStepRoute<void>(
              context,
              (_) => ChartImportProgressScreen(
                api: widget.api,
                controller: _c,
                onProblemFiles: widget.onProblemFiles,
              ),
            ),
          ),
        );
      case ChartImportPrepare.ready:
      case ChartImportPrepare.failed:
        break;
    }
  }

  @override
  void dispose() {
    // Left without importing: throw the plan, or the error, away. After
    // this frame, so no listener rebuilds while the tree is locked.
    final own = _ownsPlan;
    scheduleMicrotask(() {
      if (!own) return;
      if (_c.state == ChartImportState.checking) {
        unawaited(_c.discard());
      } else if (_c.state == ChartImportState.failed && _c.plan == null) {
        _c.dismiss();
      }
    });
    super.dispose();
  }

  void _start() {
    unawaited(_c.begin());
    unawaited(
      Navigator.of(context).pushReplacement(
        nextStepRoute<void>(
          context,
          (_) => ChartImportProgressScreen(
            api: widget.api,
            controller: _c,
            onProblemFiles: widget.onProblemFiles,
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _c,
    builder: (context, _) => DhruvaPage(
      api: widget.api,
      title: widget.request is UpdateSet ? 'Update charts' : 'Import charts',
      child: _body(context),
    ),
  );

  Widget _body(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final plan = _c.plan;
    if (plan == null) {
      if (_c.state == ChartImportState.failed) {
        return _Padded(
          child: Text(
            _c.result?.message ?? 'The import could not start.',
            key: const Key('importError'),
            style: DhruvaSizes.of(context).rowDetail(text),
          ),
        );
      }
      return const Center(child: CircularProgressIndicator());
    }
    return _CheckBody(controller: _c, plan: plan, onStart: _start);
  }
}

/// What an import will do, with the Import button. Used by screen B and by
/// screen C when the copy ran out of room and went back to the check.
class _CheckBody extends StatelessWidget {
  const _CheckBody({
    required this.controller,
    required this.plan,
    required this.onStart,
  });

  final ChartImportController controller;
  final ImportPlanDto plan;
  final VoidCallback onStart;

  @override
  Widget build(BuildContext context) {
    final c = controller;
    final sizes = DhruvaSizes.of(context);
    final text = Theme.of(context).textTheme;
    final size = plan.bytes.toInt();
    final free = plan.freeBytes.toInt();
    final n = plan.files.length;
    return _Padded(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _Row(
            label: c.sourceName == null ? 'From' : 'Folder',
            value: c.sourceName ?? 'Picked files',
            valueKey: const Key('importSource'),
          ),
          _Row(
            label: 'Files to copy',
            value: n == 1 ? '1 file' : '$n files',
            valueKey: const Key('importFiles'),
          ),
          if (plan.skipped > 0)
            _Row(
              label: 'Already here',
              value: plan.skipped == 1 ? '1 file' : '${plan.skipped} files',
            ),
          _Row(
            label: 'Size',
            value: formatBytes(size),
            valueKey: const Key('importSize'),
          ),
          _Row(
            label: plan.fits ? 'Free space after' : 'Free space now',
            value: formatBytes(plan.fits ? (free - size).clamp(0, free) : free),
            valueKey: const Key('importFreeAfter'),
          ),
          SizedBox(height: sizes.gapLarge),
          Text(
            'Your original files stay where they are.',
            key: const Key('importOriginals'),
            style: sizes.rowDetail(text),
          ),
          SizedBox(height: sizes.sectionGap),
          FilledButton(
            key: const Key('importButton'),
            style: FilledButton.styleFrom(
              minimumSize: Size(sizes.buttonMinWidth, sizes.bigButton),
              textStyle: text.titleLarge,
            ),
            onPressed: plan.fits && n > 0 ? onStart : null,
            child: Text(
              plan.fits
                  ? 'Import'
                  : 'Needs ${formatBytes(plan.needsBytes.toInt())} more',
            ),
          ),
        ],
      ),
    );
  }
}

/// Screen C. Shows the running import, or how it ended. Back leaves it;
/// the import goes on.
class ChartImportProgressScreen extends StatefulWidget {
  const ChartImportProgressScreen({
    super.key,
    required this.api,
    required this.controller,
    this.onProblemFiles,
  });

  final EngineApi api;
  final ChartImportController controller;

  /// Opens Problem files from a result with files that can't be read. No
  /// button without it.
  final VoidCallback? onProblemFiles;

  @override
  State<ChartImportProgressScreen> createState() =>
      _ChartImportProgressScreenState();
}

class _ChartImportProgressScreenState extends State<ChartImportProgressScreen> {
  ChartImportController get _c => widget.controller;

  /// This screen saw the copy run, so a check that follows is its own.
  bool _sawCopying = false;

  /// This screen showed a stopped import, so a check that follows is the
  /// Resume check: leaving it goes back to the stopped import.
  bool _sawStopped = false;

  @override
  void initState() {
    super.initState();
    _sawCopying = _c.state == ChartImportState.copying;
    _sawStopped = _c.state == ChartImportState.stopped;
    _c.addListener(_watch);
  }

  void _watch() {
    if (_c.state == ChartImportState.copying) _sawCopying = true;
    if (_c.state == ChartImportState.stopped) _sawStopped = true;
  }

  @override
  void dispose() {
    _c.removeListener(_watch);
    final back = _sawCopying || _sawStopped;
    // A result that has been looked at is cleared; a running import is
    // left alone; a check the copy went back to is thrown away (a Resume
    // check goes back to the stopped import).
    scheduleMicrotask(() {
      if (_c.state == ChartImportState.checking) {
        if (back) unawaited(_c.discard());
      } else if (!_c.busy) {
        _c.dismiss();
      }
    });
    super.dispose();
  }

  /// Remove asks first; the stopped import is deleted only on "Remove".
  Future<void> _discard() async {
    final sure = await settingsConfirm(
      context,
      title: 'Remove the ${formatBytes(_c.stoppedBytesDone)} copied so far?',
      body: 'Your original files stay where they are.',
      okLabel: 'Remove',
      okKey: const Key('discardConfirm'),
      cancelLabel: 'Keep',
      cancelKey: const Key('discardKeep'),
    );
    if (!sure) return;
    await _c.discardStopped();
    if (mounted && _c.state == ChartImportState.idle) {
      unawaited(Navigator.of(context).maybePop());
    }
  }

  void _close() {
    _c.dismiss();
    Navigator.of(context).maybePop();
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _c,
    builder: (context, _) => PopScope(
      // Back from the check of a Resume goes back to the stopped import,
      // not out of the screen.
      canPop: !(_sawStopped && _c.state == ChartImportState.checking),
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) unawaited(_c.discard());
      },
      child: DhruvaPage(
        api: widget.api,
        title: 'Importing charts',
        child: _body(context),
      ),
    ),
  );

  Widget _body(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final text = Theme.of(context).textTheme;
    final result = _c.result;
    ButtonStyle big() => FilledButton.styleFrom(
      minimumSize: Size(sizes.buttonMinWidth, sizes.bigButton),
      textStyle: text.titleLarge,
    );
    Widget closeButton(String label) => FilledButton(
      key: const Key('importDoneButton'),
      style: big(),
      onPressed: _close,
      child: Text(label),
    );

    switch (_c.state) {
      case ChartImportState.idle:
        return const SizedBox.shrink();
      case ChartImportState.checking:
        // The check of a Resume, or the copy ran out of room and went back
        // to the check: show it.
        final plan = _c.plan;
        if (plan == null) {
          return _sawStopped
              ? const Center(child: CircularProgressIndicator())
              : const SizedBox.shrink();
        }
        return _CheckBody(
          controller: _c,
          plan: plan,
          onStart: () => unawaited(_c.begin()),
        );
      case ChartImportState.copying:
        final left = _c.timeLeft;
        return _Padded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(
                _c.finishing ? 'Moving charts into place…' : 'Copying charts…',
                style: sizes.sectionTitle(text),
              ),
              SizedBox(height: sizes.gap),
              LinearProgressIndicator(
                key: const Key('importProgressBar'),
                value: _c.finishing ? null : _c.fraction,
                minHeight: sizes.gapLarge,
              ),
              SizedBox(height: sizes.gap),
              Text(
                '${formatBytes(_c.bytesDone)} of ${formatBytes(_c.bytesTotal)}',
                style: sizes.rowDetail(text),
              ),
              SizedBox(height: sizes.gapSmall),
              if (_c.currentFile.isNotEmpty)
                Text(
                  _c.currentFile,
                  key: const Key('importFile'),
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: sizes.rowDetail(text),
                ),
              if (left != null)
                Text(
                  formatTimeLeft(left),
                  key: const Key('importTimeLeft'),
                  style: sizes.rowDetail(text),
                ),
              SizedBox(height: sizes.sectionGap),
              OutlinedButton(
                key: const Key('importCancelButton'),
                style: OutlinedButton.styleFrom(
                  minimumSize: Size(sizes.buttonMinWidth, sizes.bigButton),
                  textStyle: text.titleLarge,
                ),
                onPressed: _c.finishing ? null : () => unawaited(_c.cancel()),
                child: const Text('Cancel'),
              ),
              SizedBox(height: sizes.gap),
              Text(
                'Goes on if you leave Dhruva or lock the phone.',
                style: sizes.rowDetail(text),
              ),
            ],
          ),
        );
      case ChartImportState.done:
        final files = result?.files ?? 0;
        final charts = result?.charts;
        final unreadable = result?.unreadable ?? 0;
        final old = result?.cancelled ?? 0;
        // Without a report the files are all there is to count.
        final added = switch (charts) {
          null => files == 1 ? '1 file' : '$files files',
          0 => null,
          1 => '1 chart',
          _ => '$charts charts',
        };
        final lines = [
          if (added != null)
            ('importResult', '$added, ${formatBytes(result?.bytes ?? 0)} added')
          else if (unreadable == 0 && old == 0)
            (
              'importNoCharts',
              files == 1
                  ? 'There is no chart in this file.'
                  : 'There are no charts in these files.',
            ),
          if (unreadable > 0)
            (
              'importUnreadable',
              switch (result?.firstUnreadable) {
                final name? when unreadable == 1 => '$name can’t be read.',
                _ when unreadable == 1 => '1 file can’t be read.',
                _ => '$unreadable files can’t be read.',
              },
            ),
          if (old > 0) ('oldCharts', oldChartsLine(old)),
        ];
        final problems = widget.onProblemFiles;
        return _Padded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(
                added == null ? 'No charts added' : 'Import done',
                style: sizes.sectionTitle(text),
              ),
              SizedBox(height: sizes.gap),
              for (final (i, (key, line)) in lines.indexed) ...[
                if (i > 0) SizedBox(height: sizes.gapSmall),
                Text(line, key: Key(key), style: sizes.rowDetail(text)),
              ],
              SizedBox(height: sizes.sectionGap),
              if (unreadable > 0 && problems != null) ...[
                OutlinedButton(
                  key: const Key('importProblemsButton'),
                  style: OutlinedButton.styleFrom(
                    minimumSize: Size(sizes.buttonMinWidth, sizes.bigButton),
                    textStyle: text.titleLarge,
                  ),
                  onPressed: problems,
                  child: const Text('Problem files'),
                ),
                SizedBox(height: sizes.gap),
              ],
              closeButton('Done'),
            ],
          ),
        );
      case ChartImportState.stopped:
        final why = _c.stopWhy;
        return _Padded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text('Import stopped', style: sizes.sectionTitle(text)),
              SizedBox(height: sizes.gap),
              Text(
                '${formatBytes(_c.stoppedBytesDone)} of '
                '${formatBytes(_c.stoppedBytesTotal)} copied.',
                key: const Key('importStoppedLine'),
                style: sizes.rowDetail(text),
              ),
              if (why != null) ...[
                SizedBox(height: sizes.gapSmall),
                Text(
                  why,
                  key: const Key('importError'),
                  style: sizes.rowDetail(text),
                ),
              ],
              SizedBox(height: sizes.sectionGap),
              FilledButton(
                key: const Key('importResumeButton'),
                style: big(),
                onPressed: () => unawaited(_c.resume()),
                child: const Text('Resume'),
              ),
              SizedBox(height: sizes.gap),
              OutlinedButton(
                key: const Key('importDiscardButton'),
                style: OutlinedButton.styleFrom(
                  minimumSize: Size(sizes.buttonMinWidth, sizes.bigButton),
                  textStyle: text.titleLarge,
                ),
                onPressed: () => unawaited(_discard()),
                child: const Text('Remove'),
              ),
              SizedBox(height: sizes.gap),
              Text(
                'Your original files stay where they are.',
                style: sizes.rowDetail(text),
              ),
            ],
          ),
        );
      case ChartImportState.failed:
      case ChartImportState.cancelled:
        final failed = _c.state != ChartImportState.cancelled;
        return _Padded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(
                failed ? 'Import stopped' : 'Import cancelled',
                style: sizes.sectionTitle(text),
              ),
              SizedBox(height: sizes.gap),
              if (failed)
                if (result?.message case final m?)
                  Text(
                    m,
                    key: const Key('importError'),
                    style: sizes.rowDetail(text),
                  ),
              for (final f in result?.failedFiles ?? const <String>[])
                Text('Could not copy: $f', style: sizes.rowDetail(text)),
              SizedBox(height: sizes.gap),
              const Text(_nothingAdded, key: Key('importNothingAdded')),
              SizedBox(height: sizes.sectionGap),
              closeButton('Close'),
            ],
          ),
        );
    }
  }
}

class _Padded extends StatelessWidget {
  const _Padded({required this.child});
  final Widget child;

  @override
  Widget build(BuildContext context) => SingleChildScrollView(
    padding: EdgeInsets.all(DhruvaSizes.of(context).pagePad),
    child: child,
  );
}

class _Row extends StatelessWidget {
  const _Row({required this.label, required this.value, this.valueKey});
  final String label;
  final String value;
  final Key? valueKey;

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    return Padding(
      padding: EdgeInsets.symmetric(vertical: DhruvaSizes.of(context).rowPadV),
      child: Row(
        children: [
          Expanded(
            child: Text(label, style: DhruvaSizes.of(context).rowDetail(text)),
          ),
          Flexible(
            child: Text(
              value,
              key: valueKey,
              textAlign: TextAlign.end,
              style: DhruvaSizes.of(context)
                  .rowDetail(text)
                  ?.copyWith(fontWeight: FontWeight.w600),
            ),
          ),
        ],
      ),
    );
  }
}

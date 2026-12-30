// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'chart_group_edit_screen.dart' show normPath;
import 'settings_deps.dart';
import 'settings_widgets.dart';

/// The chart files and folders the Problem files page lists. On Android a
/// listed folder the app may not read has its own row on the Charts page,
/// so it is left out here.
List<ChartErrorDto> problemsOf(EngineApi api, {required bool android}) {
  final rows = android
      ? {for (final d in api.chartDirs()) normPath(d)}
      : const <String>{};
  return [
    for (final e in api.chartErrors())
      if (!(e.noAccess && rows.contains(normPath(e.path)))) e,
  ];
}

/// Heading and what to do, per kind, in the order shown.
const _groups = <ChartProblemDto, (String, String)>{
  ChartProblemDto.partlyDamaged: (
    'Partly damaged',
    'These charts show, but parts can be missing. Get a new copy before you '
        'sail by them.',
  ),
  ChartProblemDto.unreadable: (
    'Can’t be read',
    'Damaged or cut short, so they are left out. Copy or download them again.',
  ),
  ChartProblemDto.unsupported: (
    'Not supported',
    'Dhruva can’t read this kind of chart, so they are left out.',
  ),
  ChartProblemDto.cancelled: (
    'Withdrawn',
    'The chart maker has cancelled these charts, so they are left out. Get '
        'the new ones.',
  ),
  ChartProblemDto.updateIgnored: (
    'Update not used',
    'The chart shows, but without this update. Get a new copy.',
  ),
  ChartProblemDto.missing: (
    'Not found',
    'If they are on a memory card, put the card back in.',
  ),
  ChartProblemDto.noAccess: (
    'No access',
    'Dhruva is not allowed to read these.',
  ),
  ChartProblemDto.other: ('Something else', 'Look under Details.'),
};

/// The charts that failed, in plain words and by what to do, with Try
/// again. The engine's own text and the paths are under Details.
class ProblemFilesPage extends StatefulWidget {
  const ProblemFilesPage({super.key, required this.deps});

  final SettingsDeps deps;

  @override
  State<ProblemFilesPage> createState() => _ProblemFilesPageState();
}

class _ProblemFilesPageState extends State<ProblemFilesPage> {
  SettingsDeps get _deps => widget.deps;
  EngineApi get _api => _deps.api;
  bool get _android => _deps.platform.isAndroid && _deps.chartImport != null;

  List<ChartErrorDto> _problems = const [];
  bool _reading = false;
  bool _details = false;
  String? _error;
  StreamSubscription<EngineEventDto>? _sub;

  @override
  void initState() {
    super.initState();
    // A partly damaged chart is found when it is drawn, so follow changes.
    _sub = _api.events().listen((e) {
      if (e.kind != EngineEventKind.chartsChanged || !mounted) return;
      setState(_read);
    });
    _read();
  }

  @override
  void dispose() {
    _sub?.cancel();
    super.dispose();
  }

  void _read() {
    try {
      _problems = problemsOf(_api, android: _android);
    } catch (e) {
      _error = 'Could not read the charts: ${errorText(e)}';
    }
  }

  Future<void> _tryAgain() async {
    setState(() {
      _reading = true;
      _error = null;
    });
    try {
      // A memory card put back must be seen by this read.
      if (_android) {
        try {
          final dirs = await _deps.chartImport!.platform.libraryDirs();
          if (dirs.isNotEmpty) await _api.setLibraryDirs(dirs);
        } catch (e) {
          debugPrint('Dhruva: could not refresh the Charts folders: $e');
        }
      }
      await _api.rebuildChartList();
      if (mounted) setState(_read);
    } catch (e) {
      if (mounted) setState(() => _error = errorText(e));
    } finally {
      if (mounted) setState(() => _reading = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final colours = theme.extension<DhruvaColors>();
    final text = theme.textTheme;
    final side = EdgeInsets.symmetric(horizontal: sizes.pagePad + 8);
    final byKind = <ChartProblemDto, List<ChartErrorDto>>{};
    for (final e in _problems) {
      final kind = e.noAccess ? ChartProblemDto.noAccess : e.kind;
      (byKind[kind] ??= []).add(e);
    }
    final buttonStyle = ButtonStyle(
      minimumSize: WidgetStatePropertyAll(Size(sizes.button, sizes.button)),
    );
    final tryAgain = _reading ? null : _tryAgain;
    return DhruvaPage(
      key: const Key('problemFilesPage'),
      api: _api,
      title: 'Problem files',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(
            child: CustomScrollView(
              slivers: [
                if (_problems.isEmpty)
                  SliverPadding(
                    padding: side.add(EdgeInsets.only(top: sizes.gap)),
                    sliver: SliverToBoxAdapter(
                      child: Text(
                        'All your charts can be read.',
                        style: text.bodyLarge,
                      ),
                    ),
                  ),
                for (final MapEntry(:key, value: (title, what))
                    in _groups.entries)
                  if (byKind[key] case final group?) ...[
                    SliverPadding(
                      padding: side.add(EdgeInsets.only(top: sizes.sectionGap)),
                      sliver: SliverList.list(
                        children: [
                          Text(
                            title,
                            style: text.titleMedium?.copyWith(
                              fontWeight: FontWeight.w800,
                            ),
                          ),
                          Text(what, style: text.bodyLarge),
                        ],
                      ),
                    ),
                    SliverPadding(
                      padding: side,
                      sliver: SliverList.builder(
                        itemCount: group.length,
                        itemBuilder: (context, i) => _row(context, group[i]),
                      ),
                    ),
                  ],
                if (_problems.isNotEmpty) ...[
                  SliverPadding(
                    padding: side.add(EdgeInsets.only(top: sizes.gap)),
                    sliver: SliverToBoxAdapter(
                      child: Align(
                        alignment: Alignment.centerLeft,
                        child: TextButton.icon(
                          key: const Key('problemDetails'),
                          style: buttonStyle,
                          onPressed: () => setState(() => _details = !_details),
                          icon: Icon(
                            _details ? Icons.expand_less : Icons.expand_more,
                          ),
                          iconAlignment: IconAlignment.end,
                          label: const Text('Details'),
                        ),
                      ),
                    ),
                  ),
                  if (_details)
                    SliverPadding(
                      padding: side,
                      sliver: SliverList.builder(
                        itemCount: _problems.length,
                        itemBuilder: (context, i) {
                          final e = _problems[i];
                          return Padding(
                            padding: EdgeInsets.only(bottom: sizes.gap),
                            child: Text(
                              e.path.isEmpty
                                  ? e.message
                                  : '${e.path}\n${e.message}',
                              style: text.bodyMedium,
                            ),
                          );
                        },
                      ),
                    ),
                ],
              ],
            ),
          ),
          if (_error != null)
            ConstrainedBox(
              constraints: BoxConstraints(
                maxHeight: MediaQuery.sizeOf(context).height / 4,
              ),
              child: SingleChildScrollView(
                padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
                child: settingsNotice(
                  theme,
                  _error!,
                  key: const Key('problemError'),
                ),
              ),
            ),
          if (_problems.isNotEmpty || _reading)
            Padding(
              padding: EdgeInsets.all(sizes.pagePad),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (_reading)
                    Text('Reading charts…', style: text.titleMedium),
                  SizedBox(height: sizes.gapSmall),
                  // Night has no filled buttons but MOB.
                  (colours?.filledButtons ?? true)
                      ? FilledButton(
                          key: const Key('tryAgainButton'),
                          style: buttonStyle,
                          onPressed: tryAgain,
                          child: const Text('Try again'),
                        )
                      : OutlinedButton(
                          key: const Key('tryAgainButton'),
                          style: buttonStyle,
                          onPressed: tryAgain,
                          child: const Text('Try again'),
                        ),
                ],
              ),
            ),
        ],
      ),
    );
  }

  /// The file's name and its folder's. No path: that is under Details.
  Widget _row(BuildContext context, ChartErrorDto e) {
    final sizes = DhruvaSizes.of(context);
    final text = Theme.of(context).textTheme;
    final path = normPath(e.path);
    final end = path.lastIndexOf('/');
    final name = path.substring(end + 1);
    final folder = end <= 0 ? '' : _api.chartFolderName(path.substring(0, end));
    return Padding(
      padding: EdgeInsets.symmetric(vertical: sizes.rowPadV),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            name.isEmpty ? 'Chart folder' : name,
            style: sizes.rowTitle(text),
          ),
          if (folder.isNotEmpty)
            Text('In $folder', style: sizes.rowDetail(text)),
        ],
      ),
    );
  }
}

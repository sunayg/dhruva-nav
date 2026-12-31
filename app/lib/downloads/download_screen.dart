// SPDX-License-Identifier: GPL-3.0-or-later

/// The Download page of one region, open from before the download to after:
/// the sizes and the Download button, then the job with its buttons, then
/// what is on the device. It finds its job in the controller, whoever
/// started it. Where nothing of the pack is here yet, it checks the size with
/// the server (a network call) when the person opens the page or taps: a
/// format, Try again or Download. After Cancel or Remove it shows
/// the saved list's sizes and asks nothing until then. Nothing downloads
/// until Download is tapped.
library;

import 'dart:async';
import 'dart:math' show min;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/old_charts.dart';
import '../layout/places.dart';
import '../layout/sidebar.dart';
import '../settings/chart_import_controller.dart' show formatBytes;
import '../theme.dart';
import '../widgets/clear_dialog.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/segments.dart';
import 'download_widgets.dart';
import 'downloads_controller.dart';
import 'downloads_list.dart';
import 'network_state.dart';
import 'pack_map.dart';

const uninstallDownloadsLine = 'Uninstalling Dhruva deletes downloaded charts.';

/// Open the Download page of [region] over the current page.
Future<void> openDownloadPage(
  BuildContext context, {
  required EngineApi api,
  required DownloadsController downloads,
  required NetworkState network,
  required ChartRegion region,
  ValueListenable<ColourModeDto>? mode,
  void Function(PackBoxDto area, String? folder)? onShowOnChart,
}) => openPlace<void>(
  context,
  (_) => DownloadScreen(
    api: api,
    controller: downloads,
    network: network,
    region: region,
    mode: mode,
    onShowOnChart: onShowOnChart,
  ),
);

/// Open the Download page of [job]'s pack; a pack the list no longer has
/// gets a page made from the job alone.
Future<void> openJobPage(
  BuildContext context, {
  required EngineApi api,
  required DownloadsController downloads,
  required NetworkState network,
  required DownloadJobDto job,
  ValueListenable<ColourModeDto>? mode,
  void Function(PackBoxDto area, String? folder)? onShowOnChart,
}) async {
  var sources = const <SourceDto>[];
  try {
    sources = await api.chartSources();
  } on BridgeError {
    // The job alone still has its buttons.
  }
  if (!context.mounted) return;
  final region = regionOfJob(regionsOf(sources), job);
  await openPlace<void>(
    context,
    (_) => DownloadScreen(
      api: api,
      controller: downloads,
      network: network,
      region: region,
      job: region == null ? job : null,
      mode: mode,
      onShowOnChart: onShowOnChart,
    ),
  );
}

/// The size check of one format: waiting, answered or failed.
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
    this.region,
    this.job,
    this.mode,
    this.onShowOnChart,
  }) : assert(region != null || job != null);

  final EngineApi api;
  final DownloadsController controller;
  final NetworkState network;

  /// The pack, with each format it comes in; null when the list no longer
  /// has it, and then [job] says which pack this is.
  final ChartRegion? region;
  final DownloadJobDto? job;

  /// The colour mode, for the map; taken from the theme when null.
  final ValueListenable<ColourModeDto>? mode;

  /// Move the chart to the pack's area; no "Show" without it.
  final void Function(PackBoxDto area, String? folder)? onShowOnChart;

  @override
  State<DownloadScreen> createState() => _DownloadScreenState();
}

class _DownloadScreenState extends State<DownloadScreen> {
  int _form = 0;
  final _checks = <int, _Check>{};
  bool _metered = false;
  bool _starting = false;
  bool _details = false;

  /// Why the last Download could not start.
  Object? _error;
  String? _actionError;
  StreamSubscription<bool>? _netSub;
  StreamSubscription<EngineEventDto>? _events;
  ValueNotifier<ColourModeDto>? _themeMode;

  /// The installed pack of this page, if any, with its size and charts.
  InstalledPackDto? _installed;
  BigInt? _installedBytes;
  int _installedCharts = 0;

  /// The installed packs are being read; [_known] once they were.
  bool _reading = true;
  bool _known = false;
  bool _readFailed = false;
  bool _removed = false;

  /// The job this page started, until the controller has it: no second
  /// Download meanwhile.
  String? _awaiting;

  /// Done jobs already read about.
  final _doneSeen = <String>{};

  /// The engine runs one server call a person started at a time and says
  /// Busy to a second: this page's calls (size checks, Download) wait for
  /// each other, and the buttons that start one are off meanwhile.
  Future<void> _netTail = Future<void>.value();
  int _netCalls = 0;

  List<ChartForm> get _forms => widget.region?.forms ?? const [];

  bool _isMine(String sourceId, String packId) => _forms.isEmpty
      ? sourceId == widget.job!.sourceId && packId == widget.job!.packId
      : _forms.any((f) => f.source.id == sourceId && f.pack.id == packId);

  Iterable<DownloadJobDto> get _jobs =>
      widget.controller.jobs.where((j) => _isMine(j.sourceId, j.packId));

  /// The job with something left to do, shown before what is installed.
  DownloadJobDto? get _active =>
      _jobs.where((j) => j.phase != JobPhaseDto.done).firstOrNull;

  DownloadJobDto? get _done =>
      _jobs.where((j) => j.phase == JobPhaseDto.done).lastOrNull;

  /// On the device: the installed pack says so. A finished job stands in
  /// only where that record cannot be had.
  bool get _onDevice =>
      _installed != null ||
      (_done != null && !_removed && (_readFailed || widget.region == null));

  /// Nothing here and nothing running: the sizes and Download.
  bool get _offers =>
      widget.region != null &&
      _known &&
      !_reading &&
      _active == null &&
      !_onDevice;

  @override
  void initState() {
    super.initState();
    widget.controller.addListener(_jobsChanged);
    _doneSeen.addAll(
      _jobs.where((j) => j.phase == JobPhaseDto.done).map((j) => j.id),
    );
    _events = widget.api.events().listen((e) {
      if (e.kind == EngineEventKind.chartsChanged && mounted) {
        unawaited(_read());
      }
    }, onError: (Object _) {});
    unawaited(_open());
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
    widget.controller.removeListener(_jobsChanged);
    unawaited(_netSub?.cancel());
    unawaited(_events?.cancel());
    _themeMode?.dispose();
    super.dispose();
  }

  Future<void> _open() async {
    await widget.controller.load();
    await _read();
    // Opening the page asks the server; later changes on it do not.
    _checkIfOffered();
  }

  /// The installed pack and what it holds: local reads only.
  Future<void> _read() async {
    InstalledPackDto? mine;
    BigInt? bytes;
    var charts = 0;
    var failed = false;
    try {
      mine = (await widget.api.installedPacks())
          .where((p) => _isMine(p.sourceId, p.packId))
          .firstOrNull;
      if (mine != null) {
        final folder = mine.folder;
        charts = widget.api
            .charts()
            .where((c) => c.path.startsWith('$folder/'))
            .length;
        bytes = (await widget.api.librarySets())
            .where((s) => s.path == folder)
            .firstOrNull
            ?.bytes;
      }
    } on BridgeError catch (e) {
      failed = true;
      if (mounted) setState(() => _actionError = errorText(e));
    }
    if (!mounted) return;
    setState(() {
      _installed = mine;
      _installedBytes = bytes;
      _installedCharts = charts;
      _readFailed = failed;
      _reading = false;
      _known = true;
      _matchForm();
    });
  }

  /// Show the format that runs or is installed.
  void _matchForm() {
    final job = _active;
    final sourceId = job?.sourceId ?? _installed?.sourceId;
    final packId = job?.packId ?? _installed?.packId;
    final i = _forms.indexWhere(
      (f) => f.source.id == sourceId && f.pack.id == packId,
    );
    if (i >= 0) _form = i;
  }

  void _jobsChanged() {
    if (!mounted) return;
    var finished = false;
    for (final j in _jobs) {
      if (j.id == _awaiting) _awaiting = null;
      if (j.phase == JobPhaseDto.done && _doneSeen.add(j.id)) finished = true;
    }
    // What is installed is old until read again: offer nothing meanwhile.
    if (finished) _reading = true;
    setState(() {
      if (_active != null) {
        // What was asked before the download is old news after it.
        _checks.clear();
        _removed = false;
        _matchForm();
      }
    });
    if (finished) {
      _removed = false;
      unawaited(_read());
    }
  }

  void _checkIfOffered() {
    if (mounted && _offers && !_checks.containsKey(_form)) {
      unawaited(_check(_form));
    }
  }

  /// Who the chosen format comes from, short.
  String get _who => shortPublisher(_forms[_form].source.publisher);

  /// The technical reason behind what the page says went wrong, where the
  /// page does not say it as it is.
  String? get _reason {
    final job = _active;
    if (job != null) {
      final detail = job.failedDetail;
      return job.phase == JobPhaseDto.failed && detail != job.failedWhy
          ? detail
          : null;
    }
    if (!_offers) return null;
    final check = _checks[_form];
    // No internet says it all.
    final e = _error ?? ((check?.offline ?? false) ? null : check?.error);
    if (e == null) return null;
    final raw = errorText(e);
    return raw == serverErrorText(e, _who) ? null : raw;
  }

  /// Run [call] after this page's earlier server calls have ended.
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

  Future<void> _check(int i) async {
    final f = _forms[i];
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
    if (_starting) return;
    final form = _form;
    var c = _checks[form]?.dto;
    if (c == null) {
      // Not asked since a Cancel or a Remove: ask now, on this tap.
      if (_checks[form] != null) return;
      final wasMetered = _metered;
      setState(() {
        _starting = true;
        _error = null;
      });
      await _check(form);
      if (!mounted) return;
      setState(() => _starting = false);
      // Mobile data came up meanwhile: show its warning, and ask again.
      if (_form != form || !_offers || (_metered && !wasMetered)) return;
      c = _checks[form]?.dto;
    }
    // The free space is checked before anything starts.
    if (c == null || !c.fits) return;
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
      _actionError = null;
    });
    try {
      // "Wait": the engine lists it paused, and it runs when the user taps
      // Resume. Only this job waits: the engine's metered flag stays the
      // network's own, which an unknown network never sets (#121).
      final chosen = _forms[_form];
      Future<String> start() => _serial(
        () => widget.controller.start(
          chosen.source.id,
          chosen.pack.id,
          metered: metered,
          replace: replace,
          waitForWifi: wait,
        ),
      );
      String id;
      try {
        id = await start();
      } on BridgeError catch (e) {
        if (!needsReplace(e) || replace || !mounted) rethrow;
        if (!await confirmReplace(context, e.message) || !mounted) return;
        replace = true;
        id = await start();
      }
      if (mounted && !widget.controller.jobs.any((j) => j.id == id)) {
        setState(() => _awaiting = id);
      }
    } on BridgeError catch (e) {
      if (mounted) setState(() => _error = e);
    } finally {
      if (mounted) setState(() => _starting = false);
    }
  }

  Future<void> _run(Future<void> Function() call) async {
    setState(() => _actionError = null);
    try {
      await call();
    } on BridgeError catch (e) {
      if (mounted) setState(() => _actionError = errorText(e));
    }
  }

  /// Resume. On mobile data, ask first: nothing uses it unasked.
  Future<void> _resume(DownloadJobDto j) async {
    var useMobile = false;
    // An update never uses mobile data: nothing to offer. Only the unpack
    // left (the engine says so): no network, no question.
    if (_metered && !j.onlyUnpackLeft && !j.isUpdate) {
      // All bytes here but a new check needed: it may download it all.
      final left = j.doneBytes >= j.totalBytes
          ? j.totalBytes
          : j.totalBytes - j.doneBytes;
      final ok = await _ask(
        'Wait for Wi-Fi?',
        '${formatBytes(left.toInt())} on mobile data.',
        ('waitForWifiButton', 'Wait'),
        ('useMobileDataButton', 'Download'),
      );
      if (!ok || !mounted) return;
      useMobile = true;
    }
    await _run(() async {
      try {
        await widget.controller.resume(j.id, metered: useMobile);
      } on BridgeError catch (e) {
        // The folder now holds the other form of the region: ask first.
        if (!needsReplace(e) || !mounted) rethrow;
        if (!await confirmReplace(context, e.message)) return;
        await widget.controller.resume(j.id, metered: useMobile, replace: true);
      }
    });
  }

  /// Cancel or Discard of a job with data on disk: ask first. A job with
  /// nothing on disk goes at once.
  Future<void> _discard(DownloadJobDto j) async {
    if (j.doneBytes > BigInt.zero) {
      final ok = await _ask(
        'Remove the download?',
        '${formatBytes(j.doneBytes.toInt())} so far is deleted.',
        ('keepButton', 'Keep'),
        ('discardConfirmButton', 'Remove'),
      );
      if (!ok || !mounted) return;
    }
    await _run(() => widget.controller.cancel(j.id));
  }

  /// A question with a "no" and a "yes"; true only for yes.
  Future<bool> _ask(
    String title,
    String body,
    (String, String) no,
    (String, String) yes,
  ) async {
    final answer = await showClearDialog<bool>(
      context: context,
      builder: (dialog) => AlertDialog(
        scrollable: true,
        title: Text(title),
        content: Text(body),
        actions: [
          for (final (value, (key, label)) in [(false, no), (true, yes)])
            TextButton(
              key: Key(key),
              style: TextButton.styleFrom(
                minimumSize: DhruvaSizes.of(dialog).dialogButton,
              ),
              onPressed: () => Navigator.of(dialog).pop(value),
              child: Text(label),
            ),
        ],
      ),
    );
    return answer ?? false;
  }

  /// Asks first, then deletes the downloaded folder.
  Future<void> _remove(InstalledPackDto p, String name) async {
    final bytes = _installedBytes;
    final ok = await confirmDelete(
      context,
      title: 'Remove $name?',
      body: bytes == null
          ? 'You can download it again.'
          : 'Frees ${formatBytes(bytes.toInt())}. You can download it again.',
      confirmLabel: 'Remove',
    );
    if (!ok || !mounted) return;
    await _run(() async {
      await widget.api.removeLibrarySet(p.folder);
      _removed = true;
      await _read();
    });
  }

  ValueListenable<ColourModeDto> _mode(BuildContext context) {
    final given = widget.mode;
    if (given != null) return given;
    // A caller with no mode: the one the theme was made for, so the map is
    // never a day map at night.
    final ground = Theme.of(context).scaffoldBackgroundColor;
    final mode = ColourModeDto.values.firstWhere(
      (m) => DhruvaTheme.of(m).scaffoldBackgroundColor == ground,
      orElse: () => ColourModeDto.day,
    );
    return (_themeMode ??= ValueNotifier(mode))..value = mode;
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final region = widget.region;
    final job = _active;
    final onDevice = job == null && _onDevice;
    final (body, buttons) = switch ((job, onDevice)) {
      (final j?, _) => _jobView(context, j),
      (_, true) => _installedView(context),
      _ when _offers => _offerView(context),
      _ => (_waitingView(context), const <Widget>[]),
    };
    // The whole world has no box worth a map.
    final box = region == null || region.isWorld ? null : region.bbox;
    // Beside the chart, the chart is the map.
    final side = SidebarScope.maybeOf(context) != null;
    final pad = EdgeInsets.symmetric(horizontal: sizes.pagePad);
    return DhruvaPage(
      api: widget.api,
      title: region?.title ?? widget.job!.name,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(
            child: ListView(
              key: const Key('downloadBody'),
              padding: EdgeInsets.symmetric(vertical: sizes.gap),
              children: [
                if (box != null && !side) ...[
                  SizedBox(
                    key: const Key('packStillMap'),
                    height: [
                      sizes.packStillMapHeight,
                      MediaQuery.sizeOf(context).height * 0.25,
                    ].reduce((a, b) => a < b ? a : b),
                    child: PackMap(
                      api: widget.api,
                      mode: _mode(context),
                      regions: [region!],
                      still: box,
                    ),
                  ),
                  SizedBox(height: sizes.gap),
                ],
                for (final w in [..._header(context), ...body])
                  Padding(padding: pad, child: w),
                if (_actionError != null)
                  Padding(
                    padding: pad,
                    child: Notice(
                      key: const Key('actionError'),
                      child: Text(_actionError!),
                    ),
                  ),
                ..._detailsSection(context),
              ],
            ),
          ),
          // Pinned, so the main button stays in reach at any text size.
          if (buttons.isNotEmpty)
            DecoratedBox(
              key: const Key('downloadPin'),
              decoration: BoxDecoration(
                border: Border(
                  top: BorderSide(color: Theme.of(context).dividerColor),
                ),
              ),
              child: Padding(
                padding: EdgeInsets.fromLTRB(
                  sizes.pagePad,
                  sizes.gapSmall,
                  sizes.pagePad,
                  sizes.gapSmall,
                ),
                // Two to a row; a third (Try again) goes under them.
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Row(
                      children: [
                        for (var i = 0; i < min(buttons.length, 2); i++) ...[
                          if (i > 0) SizedBox(width: sizes.gapSmall),
                          Expanded(child: buttons[i]),
                        ],
                      ],
                    ),
                    for (final b in buttons.skip(2)) ...[
                      SizedBox(height: sizes.gapSmall),
                      b,
                    ],
                  ],
                ),
              ),
            ),
        ],
      ),
    );
  }

  /// Who makes the charts, and any warning.
  List<Widget> _header(BuildContext context) {
    if (_forms.isEmpty) return const [];
    final sizes = DhruvaSizes.of(context);
    final src = _forms[_form].source;
    return [
      Text(
        sourceLine(src),
        key: const Key('sourceLine'),
        style: DhruvaSizes.of(context).rowTitle(Theme.of(context).textTheme),
      ),
      if (!src.official)
        Padding(
          padding: EdgeInsets.only(top: sizes.gapSmall),
          child: const Align(
            alignment: Alignment.centerLeft,
            child: ChartChip('Not official', caution: true),
          ),
        ),
      if (src.warning != null)
        Notice(
          key: const Key('sourceWarning'),
          child: Text('"${src.warning}"'),
        ),
      if (widget.region!.approx)
        Text(
          'The box is approximate.',
          key: const Key('roughBox'),
          style: DhruvaSizes.of(context).rowDetail(Theme.of(context).textTheme),
        ),
    ];
  }

  /// Before the installed packs are read, or while they are read again.
  List<Widget> _waitingView(BuildContext context) => [
    Padding(
      padding: EdgeInsets.symmetric(vertical: DhruvaSizes.of(context).gap),
      child: Text(
        widget.region == null && _known && !_reading
            ? 'This download was removed.'
            : 'Reading…',
        key: const Key('waiting'),
        style: DhruvaSizes.of(context).rowDetail(Theme.of(context).textTheme),
      ),
    ),
  ];

  (List<Widget>, List<Widget>) _offerView(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final chosen = _forms[_form];
    final check = _checks[_form];
    final dto = check?.dto;
    final download = (dto?.length ?? chosen.pack.bytes).toInt();
    final unpacked = dto?.unpackedBytes ?? chosen.pack.unpackedBytes;
    final noRoom = dto != null && !dto.fits;
    final missing = noRoom ? dto.needBytes - dto.freeBytes : BigInt.zero;
    final idle = _netCalls == 0;
    // With no check yet, the tap makes it.
    final canStart =
        (check == null || (dto != null && dto.fits)) &&
        !_starting &&
        idle &&
        _awaiting == null;
    final mobile = _metered && (dto != null || check == null);
    final small = DhruvaSizes.of(context).rowDetail(theme.textTheme);
    Widget number(String key, BigInt bytes, String label) => Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          formatBytes(bytes.toInt()),
          key: Key(key),
          style: DhruvaSizes.of(context).figure(theme.textTheme),
        ),
        Text(label, style: small),
      ],
    );
    final body = <Widget>[
      Padding(
        padding: EdgeInsets.symmetric(vertical: sizes.gap),
        child: Wrap(
          alignment: WrapAlignment.spaceBetween,
          spacing: sizes.gapLarge,
          runSpacing: sizes.gap,
          children: [
            number('downloadSize', BigInt.from(download), 'to download'),
            number('unpackedSize', unpacked, 'on this device'),
            if (dto != null) number('freeSpace', dto.freeBytes, 'free'),
          ],
        ),
      ),
      if (check != null && check.loading)
        Text('Checking size…', key: const Key('checking'), style: small),
      if (check != null && check.offline)
        const Notice(
          key: Key('noInternet'),
          child: Text(
            'No internet. You can download when you are back online.\n'
            'Sizes are from the saved list.',
          ),
        )
      else if (check?.error != null)
        Notice(
          key: const Key('checkError'),
          child: Text(serverErrorText(check!.error!, _who)),
        ),
      if (noRoom)
        Notice(
          key: const Key('noRoom'),
          child: Text(
            'Not enough space. Free up ${formatBytes(missing.toInt())} first.',
          ),
        ),
      if (dto?.replaces != null)
        Text(
          'Replaces the charts in ${dto!.replaces}.',
          key: const Key('replaces'),
          style: small,
        ),
      if (mobile)
        Notice(
          key: const Key('meteredWarning'),
          child: Text(
            '${formatBytes(download)} on mobile data. Wait for Wi-Fi?',
          ),
        ),
      if (_error != null)
        Notice(
          key: const Key('startError'),
          child: Text(serverErrorText(_error!, _who)),
        ),
    ];
    final buttons = [
      if (mobile) ...[
        downloadButton(
          context,
          key: const Key('useMobileDataButton'),
          label: 'Download',
          onPressed: canStart ? () => _start(metered: true) : null,
        ),
        downloadButton(
          context,
          key: const Key('waitForWifiButton'),
          label: 'Wait',
          filled: false,
          onPressed: canStart ? () => _start(metered: false, wait: true) : null,
        ),
      ] else
        downloadButton(
          context,
          key: const Key('downloadButton'),
          label: 'Download',
          onPressed: canStart ? () => _start(metered: false) : null,
        ),
      // Failed, or no room: space may be freed in another app.
      if (check != null && !check.loading && !(check.dto?.fits ?? false))
        downloadButton(
          context,
          key: const Key('tryAgainButton'),
          label: 'Try again',
          filled: false,
          onPressed: idle ? () => _check(_form) : null,
        ),
    ];
    return (body, buttons);
  }

  (List<Widget>, List<Widget>) _jobView(
    BuildContext context,
    DownloadJobDto j,
  ) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final warning =
        theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.error;
    final small = DhruvaSizes.of(context).rowDetail(theme.textTheme);
    final bar = jobBar(context, j);
    final left = jobTimeLeft(widget.controller, j);
    final wifi = waitsForWifi(j, metered: _metered);
    final noRoom =
        j.phase == JobPhaseDto.paused && j.pauseWhy == PauseWhyDto.noRoom;
    final body = <Widget>[
      SizedBox(height: sizes.gap),
      if (bar != null)
        Padding(
          padding: EdgeInsets.only(bottom: sizes.gapSmall),
          child: bar,
        ),
      Wrap(
        alignment: WrapAlignment.spaceBetween,
        spacing: sizes.gap,
        children: [
          Text(
            jobLine(widget.controller, j, metered: _metered),
            key: const Key('jobLine'),
            style: DhruvaSizes.of(context)
                .rowTitle(theme.textTheme)
                ?.copyWith(color: jobInTrouble(j) ? warning : null),
          ),
          if (left != null) Text(left, style: small),
        ],
      ),
      // Nothing resumes by itself (that would use the network with no tap):
      // say what to do.
      if (j.phase == JobPhaseDto.paused &&
          (wifi || j.pauseWhy == PauseWhyDto.metered))
        Padding(
          padding: EdgeInsets.only(top: sizes.gapSmall),
          child: Text(
            waitingForWifiLine,
            key: Key('wifiWaitLine${j.id}'),
            style: small,
          ),
        )
      else if (j.phase == JobPhaseDto.paused &&
          j.pauseWhy == PauseWhyDto.noInternet)
        Padding(
          padding: EdgeInsets.only(top: sizes.gapSmall),
          child: Text(
            'Tap Resume when online.',
            key: const Key('keptLine'),
            style: small,
          ),
        ),
    ];
    Widget button(String key, String label, VoidCallback? fn, bool filled) =>
        downloadButton(
          context,
          key: Key('$key${j.id}'),
          label: label,
          onPressed: fn,
          filled: filled,
        );
    // The archive is whole on disk: Resume only unpacks it. The engine
    // decides (it may need a new size check first).
    final whole = j.onlyUnpackLeft;
    final resume = wifi ? null : () => _resume(j);
    final buttons = switch (j.phase) {
      JobPhaseDto.queued => [
        button('cancel', 'Cancel', () => _discard(j), false),
      ],
      JobPhaseDto.downloading => [
        button(
          'pause',
          'Pause',
          () => _run(() => widget.controller.pause(j.id)),
          false,
        ),
        button('cancel', 'Cancel', () => _discard(j), false),
      ],
      // The archive is deleted: Cancel asks as Remove does.
      JobPhaseDto.unpacking => [
        button('cancel', 'Cancel', () => _discard(j), false),
      ],
      // Moving into place: too late to cancel.
      JobPhaseDto.committing || JobPhaseDto.done => <Widget>[],
      JobPhaseDto.paused => [
        button(
          'resume',
          noRoom && whole ? 'Unpack again' : 'Resume',
          resume,
          true,
        ),
        button('cancel', 'Remove', () => _discard(j), false),
      ],
      JobPhaseDto.failed => [
        button(
          'resume',
          whole ? 'Unpack again' : 'Download again',
          resume,
          true,
        ),
        button(
          'cancel',
          j.doneBytes > BigInt.zero ? 'Remove' : 'Dismiss',
          () => _discard(j),
          false,
        ),
      ],
    };
    return (body, buttons);
  }

  (List<Widget>, List<Widget>) _installedView(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final small = DhruvaSizes.of(context).rowDetail(theme.textTheme);
    final installed = _installed;
    final counts = _done?.counts;
    final charts = counts?.added.toInt() ?? _installedCharts;
    final bytes = counts?.bytes ?? _installedBytes;
    final holds = [
      if (charts > 0) '$charts ${charts == 1 ? 'chart' : 'charts'}',
      if (bytes != null) formatBytes(bytes.toInt()),
    ].join(', ');
    final files = counts?.unreadableFiles ?? const <String>[];
    final more = (counts?.unreadable.toInt() ?? 0) - files.length;
    final old = counts?.cancelled.length ?? 0;
    final credit =
        installed?.attribution ??
        (_forms.isEmpty ? null : _forms[_form].source.attribution);
    final newer = _forms.any(
      (f) => widget.controller.newerOnServer.contains(f.key),
    );
    final body = <Widget>[
      Padding(
        padding: EdgeInsets.symmetric(vertical: sizes.gap),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Icon(Icons.check, size: sizes.icon),
            SizedBox(width: sizes.gapSmall),
            Expanded(
              child: Text(
                holds.isEmpty ? 'On this device.' : 'On this device. $holds.',
                key: const Key('onDevice'),
                style: sizes.rowTitle(theme.textTheme),
              ),
            ),
          ],
        ),
      ),
      if (newer)
        Text(
          'Update available in Charts.',
          key: const Key('newerLine'),
          style: small,
        ),
      if (counts != null) ...[
        if (counts.skipped > BigInt.zero)
          KvRow('Skipped (not chart files)', '${counts.skipped}'),
        if (old > 0)
          Text(oldChartsLine(old), key: const Key('oldCharts'), style: small),
        if (counts.unreadable > BigInt.zero)
          KvRow('Could not be read', '${counts.unreadable}'),
        for (final f in files) Text(f, style: small),
        if (more > 0) Text('$more more', style: small),
        if (counts.unreadable > BigInt.zero)
          Text('Skipped. Your other charts still work.', style: small),
      ],
      if (credit != null) ...[
        SizedBox(height: sizes.gap),
        Text('Credit', style: sizes.sectionTitle(theme.textTheme)),
        Text(credit, style: small),
        Text(
          'Shown on the chart while these charts are on screen.',
          style: small,
        ),
      ],
    ];
    final show = widget.onShowOnChart;
    // For the whole world, what was installed says more than its box.
    final listed = widget.region;
    final area =
        (listed == null || listed.isWorld ? null : listed.bbox) ??
        (installed == null
            ? null
            : chartsBox(widget.api.charts(), installed.folder));
    final buttons = [
      if (show != null && area != null)
        downloadButton(
          context,
          key: const Key('showOnChartButton'),
          label: 'Show',
          onPressed: () => show(area, installed?.folder),
        ),
      if (installed != null)
        downloadButton(
          context,
          key: const Key('removeButton'),
          label: 'Remove',
          filled: false,
          onPressed: () =>
              _remove(installed, widget.region?.title ?? widget.job!.name),
        ),
    ];
    return (body, buttons);
  }

  /// Behind "Details": why something failed, then what is known of the
  /// pack. Nothing when neither is there.
  List<Widget> _detailsSection(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final reason = _reason;
    final listed = widget.region != null;
    final old = _done?.counts?.cancelled ?? const <String>[];
    if (!listed && reason == null && old.isEmpty) return const [];
    final pad = EdgeInsets.symmetric(horizontal: sizes.pagePad);
    return [
      InkWell(
        key: const Key('detailsButton'),
        onTap: () => setState(() => _details = !_details),
        child: ConstrainedBox(
          constraints: BoxConstraints(minHeight: sizes.button),
          child: Padding(
            padding: pad,
            child: Row(
              children: [
                Flexible(
                  child: Text(
                    'Details',
                    style: sizes.rowTitle(theme.textTheme),
                  ),
                ),
                Icon(_details ? Icons.expand_less : Icons.expand_more),
              ],
            ),
          ),
        ),
      ),
      if (_details)
        for (final w in <Widget>[
          if (reason != null)
            // Long, so under its label, where it wraps.
            Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.rowPadV),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text('Reason', style: sizes.rowTitle(theme.textTheme)),
                  Text(
                    reason,
                    key: const Key('failReason'),
                    style: DhruvaSizes.of(context).rowDetail(theme.textTheme),
                  ),
                ],
              ),
            ),
          if (old.isNotEmpty)
            Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.rowPadV),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text('Left out', style: sizes.rowTitle(theme.textTheme)),
                  Text(old.join(', '), style: sizes.rowDetail(theme.textTheme)),
                ],
              ),
            ),
          if (listed) ..._packRows(context),
        ])
          Padding(padding: pad, child: w),
    ];
  }

  /// The format, edition, licence and folder.
  List<Widget> _packRows(BuildContext context) {
    final theme = Theme.of(context);
    final small = DhruvaSizes.of(context).rowDetail(theme.textTheme);
    final chosen = _forms[_form];
    final installed = _installed;
    final offering = _offers;
    final edition = installed?.edition ?? chosen.pack.edition;
    final dto = _checks[_form]?.dto;
    final folder = installed != null
        ? installed.folder.split(RegExp(r'[/\\]')).last
        : dto?.destName;
    final kind = chosen.pack.kind;
    return [
      if (offering && _forms.length > 1) ...[
        Text('Format', style: small),
        Segments<int>(
          value: _form,
          onChanged: (i) {
            setState(() => _form = i);
            _checkIfOffered();
          },
          choices: [
            for (var i = 0; i < _forms.length; i++)
              (i, 'form$i', _forms[i].label),
          ],
        ),
        if (_forms.any((f) => f.source.format == SourceFormatDto.kap) &&
            _forms.any((f) => f.source.format == SourceFormatDto.mbtiles))
          Text('KAP is the smaller download.', style: small),
      ] else
        KvRow('Format', chosen.label, valueKey: const Key('format')),
      if (kind != null) KvRow('Kind', kind),
      if (edition != null)
        KvRow(
          'Edition',
          formatEdition(edition),
          valueKey: const Key('edition'),
        ),
      KvRow('Licence', chosen.source.licence, valueKey: const Key('licence')),
      if (folder != null)
        KvRow('Saved to', 'Charts / $folder', valueKey: const Key('savedTo')),
      Text(
        uninstallDownloadsLine,
        key: const Key('uninstallLine'),
        style: small,
      ),
    ];
  }
}

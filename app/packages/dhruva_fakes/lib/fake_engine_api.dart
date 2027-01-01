// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;
import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/draft_sheet.dart' show DraftWithPoints;
import 'package:flutter/foundation.dart' show listEquals;

/// In-memory [EngineApi] for widget tests. Push events with [emit].
class FakeEngineApi extends EngineApi {
  final _events = StreamController<EngineEventDto>.broadcast();

  PositionFixDto? fix;

  /// What [positionIsOld] returns; a fix clears it.
  bool positionOld = false;

  void emitPositionOld() {
    positionOld = true;
    emit(const EngineEventDto(kind: EngineEventKind.positionOld));
  }

  /// What [positionMissing] returns while there is no [fix].
  bool missing = false;

  /// The engine's word that there is no position though one is needed.
  void emitPositionMissing() {
    missing = true;
    emit(const EngineEventDto(kind: EngineEventKind.positionOld));
  }

  AnchorStateDto anchor = const AnchorStateDto(
    kind: AnchorStateKind.disarmed,
    isAlarm: false,
  );
  FollowStatusDto? follow;
  SimConfigDto? sim;
  final pushed = <PositionFixDto>[];

  /// Order of the state reads and the events() subscription.
  final calls = <String>[];
  final tileRequests = <(int, int, int, ColourModeDto)>[];

  /// A valid 1x1 transparent PNG.
  static final Uint8List tilePng = Uint8List.fromList(const [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, //
    0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
    0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00,
    0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
    0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
  ]);

  void emit(EngineEventDto e) {
    if (e.kind == EngineEventKind.fix) {
      fix = e.fix;
      positionOld = false;
    }
    _events.add(e);
  }

  void emitFix(
    PositionFixDto f, {
    VariationDto? var_,
    double? cogMagDeg,
    MotionDto? shown,
  }) => emit(
    EngineEventDto(
      kind: EngineEventKind.fix,
      fix: f,
      var_: var_,
      cogMagDeg: cogMagDeg,
      shown: shown,
    ),
  );

  /// Change what the GPS source should do and send the event.
  void emitGpsRequest(GpsRequestDto r) {
    gpsReq = r;
    emit(EngineEventDto(kind: EngineEventKind.gpsRequest, gpsRequest: r));
  }

  /// End the event stream. A second call does nothing (its future would
  /// wait on a fake clock that has stopped).
  Future<void> close() =>
      _events.isClosed ? Future<void>.value() : _events.close();

  /// When set, [events] returns a stream that has already ended (as
  /// BridgeEngineApi does when the engine cannot forward events).
  bool endEventsAtOnce = false;

  @override
  Stream<EngineEventDto> events() {
    calls.add('events');
    if (endEventsAtOnce) return const Stream.empty();
    return _events.stream;
  }

  // Chart import. Script [nextPlan], [startError], [state] and
  // [resumePlan]; every call is recorded in [importCalls]. A started
  // import runs until the test sends its end with [emitImportEnded].
  final importCalls = <String>[];
  final planCalls = <(String, List<SourceEntryDto>)>[];

  /// What the next plan call returns, or throws when [planError] is set.
  ImportPlanDto nextPlan = ImportPlanDto(
    id: 'imp1',
    dest: '/charts/Maps',
    files: const [],
    sources: Uint32List(0),
    skipped: 0,
    bytes: BigInt.zero,
    totalBytes: BigInt.zero,
    doneFiles: 0,
    freeBytes: BigInt.from(8000000000),
    needsBytes: BigInt.zero,
    fits: true,
    update: false,
  );
  BridgeError? planError;

  /// Holds every plan call open until it completes.
  Future<void>? planGate;

  /// `importStart` throws this when set.
  BridgeError? startError;

  /// What `importState` returns (an import running or stopped).
  ImportStateDto? state;

  /// What `importResumePlan` returns, or throws when [resumeError] is set.
  ImportPlanDto? resumePlan;
  Object? resumeError;

  /// What `importDiscard` returns, or throws when [discardError] is set.
  int discardBytes = 0;
  Object? discardError;
  List<LibrarySetDto> sets = [];

  Future<ImportPlanDto> _plan(String call, List<SourceEntryDto> entries) async {
    importCalls.add(call);
    planCalls.add((call, entries));
    await planGate;
    if (planError != null) throw planError!;
    return nextPlan;
  }

  @override
  Future<ImportPlanDto> importPlan(
    String root,
    String name,
    String source,
    List<SourceEntryDto> entries,
  ) => _plan('importPlan $root $name', entries);

  @override
  Future<ImportPlanDto> importUpdatePlan(
    String root,
    String folder,
    String source,
    List<SourceEntryDto> entries,
  ) => _plan('importUpdatePlan $root $folder', entries);

  @override
  Future<ImportPlanDto> importFilesPlan(
    String root,
    List<SourceEntryDto> entries,
  ) => _plan('importFilesPlan $root', entries);

  @override
  Future<void> importStart(String id) async {
    importCalls.add('importStart $id');
    if (startError != null) throw startError!;
  }

  @override
  Future<void> importStop(String id) async => importCalls.add('importStop');

  @override
  Future<void> importCancel(String id) async => importCalls.add('importCancel');

  @override
  Future<ImportStateDto?> importState() async {
    importCalls.add('importState');
    return state;
  }

  @override
  Future<ImportPlanDto> importResumePlan(
    String id,
    List<SourceEntryDto> entries,
  ) async {
    importCalls.add('importResumePlan $id');
    planCalls.add(('importResumePlan $id', entries));
    if (resumeError != null) throw resumeError!;
    return resumePlan ?? nextPlan;
  }

  /// What `importStoppedEntries` returns.
  List<SourceEntryDto> stoppedEntries = [];

  @override
  Future<List<SourceEntryDto>> importStoppedEntries(String id) async {
    importCalls.add('importStoppedEntries $id');
    return stoppedEntries;
  }

  @override
  Future<int> importDiscard(String id) async {
    importCalls.add('importDiscard $id');
    if (discardError != null) throw discardError!;
    state = null;
    return discardBytes;
  }

  @override
  Future<void> importAbort(String id) async => importCalls.add('importAbort');

  /// What `importReport` returns, or throws when [reportError] is set.
  ImportReportDto? report;
  Object? reportError;

  @override
  ImportReportDto? importReport(String id) {
    importCalls.add('importReport $id');
    if (reportError != null) throw reportError!;
    return report;
  }

  /// The engine's `ImportEnded` event for import [id].
  void emitImportEnded(
    String id, {
    bool done = false,
    bool cancelled = false,
    String? why,
    String? dest,
  }) => emit(
    EngineEventDto(
      kind: EngineEventKind.importEnded,
      importEnd: ImportEndDto(
        id: id,
        done: done,
        cancelled: cancelled,
        why: why,
        dest: dest,
      ),
    ),
  );

  @override
  Future<List<LibrarySetDto>> librarySets() async => sets;
  @override
  Future<int> removeLibrarySet(String path) async {
    sets = sets.where((s) => s.path != path).toList();
    return 0;
  }

  // Chart downloads. Script [sources], [refreshResult], [nextCheck],
  // [nextJobId], [jobs], [installed] and [updates]; [downloadErrors] makes
  // the named call (e.g. 'checkPack') throw. Every call is recorded in
  // [downloadCalls].
  final downloadCalls = <String>[];
  final downloadErrors = <String, BridgeError>{};
  List<SourceDto> sources = [];
  bool refreshResult = false;
  PackCheckDto nextCheck = PackCheckDto(
    length: BigInt.from(100000000),
    unpackedBytes: BigInt.from(300000000),
    freeBytes: BigInt.from(8000000000),
    needBytes: BigInt.from(600000000),
    fits: true,
    destName: 'OpenSeaMap Pack',
  );
  String nextJobId = 'job1';
  List<DownloadJobDto> jobs = [];
  List<InstalledPackDto> installed = [];
  List<PackUpdateDto> updates = [];

  /// The last value given to [setMetered]; null until then.
  bool? metered;

  Future<void> _download(String call, String name) async {
    downloadCalls.add(call);
    final e = downloadErrors[name];
    if (e != null) throw e;
  }

  @override
  Future<List<SourceDto>> chartSources() async {
    await _download('chartSources', 'chartSources');
    return sources;
  }

  /// What [searchPlaces] answers for a query; none by default.
  List<PlaceDto> Function(String query) places = (_) => const [];

  /// The queries [searchPlaces] was asked, in order.
  final placeSearches = <String>[];

  @override
  Future<List<PlaceDto>> searchPlaces(String query) async {
    placeSearches.add(query);
    return places(query);
  }

  @override
  Future<bool> refreshChartSources() async {
    await _download('refreshChartSources', 'refreshChartSources');
    return refreshResult;
  }

  /// When set, [checkPack] waits for it before it answers.
  Future<void>? checkPackHold;

  @override
  Future<PackCheckDto> checkPack(String sourceId, String packId) async {
    await _download('checkPack $sourceId $packId', 'checkPack');
    final hold = checkPackHold;
    if (hold != null) await hold;
    return nextCheck;
  }

  @override
  Future<String> downloadPack(
    String sourceId,
    String packId, {
    required bool metered,
    bool replace = false,
    bool waitForWifi = false,
  }) async {
    await _download(
      'downloadPack $sourceId $packId metered=$metered'
          '${replace ? ' replace' : ''}${waitForWifi ? ' wifi' : ''}',
      'downloadPack',
    );
    _needsReplace(replace);
    final hold = downloadHold;
    if (hold != null) return hold;
    return nextJobId;
  }

  /// When set, [downloadPack] answers with this (a slow engine) instead of
  /// [nextJobId].
  Future<String>? downloadHold;

  @override
  Future<void> pauseDownload(String id) =>
      _download('pauseDownload $id', 'pauseDownload');

  @override
  Future<void> pauseForTimeout(String id) =>
      _download('pauseForTimeout $id', 'pauseForTimeout');

  @override
  Future<void> pauseForServiceRefused(String id) =>
      _download('pauseForServiceRefused $id', 'pauseForServiceRefused');

  /// When set, a download or resume without `replace` is refused with
  /// replaceNeeded naming this folder, as the engine does when the folder
  /// holds other downloaded charts.
  String? replaceNeeded;

  void _needsReplace(bool replace) {
    final folder = replaceNeeded;
    if (folder != null && !replace) {
      throw BridgeError(kind: BridgeErrorKind.replaceNeeded, message: folder);
    }
  }

  @override
  Future<void> resumeDownload(
    String id, {
    required bool metered,
    bool replace = false,
  }) async {
    await _download(
      'resumeDownload $id metered=$metered${replace ? ' replace' : ''}',
      'resumeDownload',
    );
    _needsReplace(replace);
  }

  @override
  Future<void> cancelDownload(String id) =>
      _download('cancelDownload $id', 'cancelDownload');

  @override
  Future<List<DownloadJobDto>> downloads() async {
    await _download('downloads', 'downloads');
    return List.of(jobs);
  }

  @override
  Future<List<InstalledPackDto>> installedPacks() async {
    await _download('installedPacks', 'installedPacks');
    return installed;
  }

  Completer<void>? _checkHold;

  /// Make [checkUpdates] wait until [releaseCheckUpdates].
  void holdCheckUpdates() => _checkHold = Completer<void>();
  void releaseCheckUpdates() => _checkHold?.complete();

  @override
  Future<List<PackUpdateDto>> checkUpdates() async {
    await _download('checkUpdates', 'checkUpdates');
    final hold = _checkHold;
    if (hold != null) await hold.future;
    return updates;
  }

  @override
  Future<void> setMetered(bool metered) async {
    await _download('setMetered $metered', 'setMetered');
    this.metered = metered;
  }

  /// A `download` event for [job]; [jobs] keeps it (by id), as the
  /// engine's list would.
  void emitDownload(DownloadJobDto job) {
    final i = jobs.indexWhere((j) => j.id == job.id);
    if (i < 0) {
      jobs = [...jobs, job];
    } else {
      jobs = [...jobs]..[i] = job;
    }
    emit(EngineEventDto(kind: EngineEventKind.download, download: job));
  }

  /// An engine progress event for import [id].
  void emitImportProgress(String id, int done, int total) => emit(
    EngineEventDto(
      kind: EngineEventKind.importProgress,
      importProgress: ImportProgressDto(
        id: id,
        bytesDone: BigInt.from(done),
        bytesTotal: BigInt.from(total),
      ),
    ),
  );

  /// Whether each next tile render (chart, band or overlay) is complete;
  /// the first is taken each time. Empty: complete.
  List<bool> tileComplete = [];

  bool _nextComplete() =>
      tileComplete.isEmpty ? true : tileComplete.removeAt(0);

  /// What [renderTile] and [renderBandTile] return; [tilePng] when null.
  Uint8List? tileBytes;

  @override
  Future<TileDto> renderTile(int z, int x, int y, ColourModeDto mode) {
    tileRequests.add((z, x, y, mode));
    return Future.value(
      TileDto(png: tileBytes ?? tilePng, complete: _nextComplete()),
    );
  }

  /// The folder order as the "engine" holds it (top first), every
  /// [setChartFolderOrder] call, and the bands [chartBands] returns
  /// (default: raster, vector, raster, as today).
  List<String> folderOrder = [];
  final folderOrderCalls = <List<String>>[];
  List<ChartBandDto> bands = const [
    ChartBandDto(vector: false),
    ChartBandDto(vector: true),
    ChartBandDto(vector: false),
  ];

  /// Every band tile request: (band, z, x, y).
  final bandTileRequests = <(int, int, int, int)>[];

  @override
  List<String> chartFolderOrder() => List.of(folderOrder);
  @override
  Future<void> setChartFolderOrder(List<String> folders) async {
    folderOrderCalls.add(List.of(folders));
    folderOrder = List.of(folders);
  }

  /// When set, [chartBands] throws (the bands cannot be read).
  bool chartBandsFail = false;
  @override
  List<ChartBandDto> chartBands() {
    if (chartBandsFail) throw StateError('no bands');
    return List.of(bands);
  }

  @override
  Future<TileDto?> renderBandTile(
    int band,
    int z,
    int x,
    int y,
    ColourModeDto mode,
  ) {
    bandTileRequests.add((band, z, x, y));
    return renderTile(z, x, y, mode);
  }

  @override
  Future<Uint8List?> vectorBandTile(
    int band,
    int z,
    int x,
    int y,
    double pxPerMm,
  ) {
    bandTileRequests.add((band, z, x, y));
    return vectorTile(z, x, y, pxPerMm);
  }

  /// Chart folders as the "engine" holds them, every [setChartDirs] call,
  /// and what the next scan finds.
  List<String> dirs = [];
  final setChartDirsCalls = <List<String>>[];
  List<ChartInfoDto> chartList = [];
  List<ChartErrorDto> chartErrorList = [];
  BridgeError? failSetChartDirs;
  @override
  List<String> chartDirs() => List.of(dirs);
  @override
  Future<List<ChartErrorDto>> setChartDirs(List<String> d) async {
    if (failSetChartDirs != null) throw failSetChartDirs!;
    calls.add('setChartDirs');
    setChartDirsCalls.add(List.of(d));
    dirs = List.of(d);
    // As the engine: a rescan ends with ChartsChanged.
    _chartsChanged();
    return chartErrorList;
  }

  /// What the platform last gave as Charts folders, and every
  /// [setLibraryDirs] call as (and its `rescan`). `calls` gets
  /// `setLibraryDirs` and `setChartDirs` in order.
  List<String> libraryDirs = [];
  final setLibraryDirsCalls = <List<String>>[];
  final setLibraryDirsRescans = <bool>[];
  @override
  Future<bool> setLibraryDirs(List<String> d, {bool rescan = false}) async {
    calls.add('setLibraryDirs');
    setLibraryDirsCalls.add(List.of(d));
    setLibraryDirsRescans.add(rescan);
    final changed = !_sameList(libraryDirs, d);
    libraryDirs = List.of(d);
    if (changed && rescan) _chartsChanged();
    return changed;
  }

  static bool _sameList(List<String> a, List<String> b) =>
      a.length == b.length &&
      [for (var i = 0; i < a.length; i++) a[i] == b[i]].every((e) => e);

  /// How many times the chart list was rebuilt.
  int rebuildChartListCalls = 0;
  @override
  Future<List<ChartErrorDto>> rebuildChartList() async {
    rebuildChartListCalls++;
    return chartErrorList;
  }

  @override
  List<ChartInfoDto> charts() => chartList;
  @override
  List<ChartErrorDto> chartErrors() => chartErrorList;

  /// The draw list fixture of the S-52 crate (Task 7), read from the file
  /// the first time a test asks for it: `flutter test` runs in `app/`, and
  /// a sync read works in widget tests (no pubspec asset, so it never
  /// ships in the app).
  static final Uint8List drawListSample = File(
    'test/fixtures/draw_list_sample.bin',
  ).readAsBytesSync();

  /// What [vectorTile] returns (null: no vector chart), and every request.
  /// Lazy: a test that never asks for a vector tile never reads the file.
  late Uint8List? vectorTileBytes = drawListSample;
  final vectorTileRequests = <(int, int, int, double)>[];

  /// When set, [vectorTile] returns what this gives (to hold a request
  /// open, or to fail it).
  Future<Uint8List?> Function(int z, int x, int y)? onVectorTile;
  S52SettingsDto s52 = const S52SettingsDto(
    shallowM: 2,
    safetyM: 3,
    deepM: 6,
    category: DisplayCategoryDto.standard,
    text: true,
    showNames: false,
    showLightDescriptions: false,
  );

  @override
  Future<Uint8List?> vectorTile(int z, int x, int y, double pxPerMm) {
    vectorTileRequests.add((z, x, y, pxPerMm));
    final hook = onVectorTile;
    if (hook != null) return hook(z, x, y);
    return Future.value(vectorTileBytes);
  }

  /// What [objectsAt] returns (default: nothing found), and every
  /// request (lat, lon, zoom, radiusPx, pxPerMm).
  ObjectsAtDto objectsAtResult = const ObjectsAtDto(objects: []);
  final objectsAtRequests = <(double, double, double, double, double)>[];

  /// When set, [objectsAt] returns what this gives (to hold a request
  /// open, or to fail it).
  Future<ObjectsAtDto> Function(double lat, double lon)? onObjectsAt;

  @override
  Future<ObjectsAtDto> objectsAt(
    double lat,
    double lon,
    double zoom,
    double radiusPx,
    double pxPerMm,
  ) {
    objectsAtRequests.add((lat, lon, zoom, radiusPx, pxPerMm));
    final hook = onObjectsAt;
    if (hook != null) return hook(lat, lon);
    return Future.value(objectsAtResult);
  }

  /// Every [setCm93Offset] and [cm93AreaOutline] call: (key, east, north).
  final cm93OffsetCalls = <(String, double, double)>[];
  final cm93OutlineCalls = <(String, double, double)>[];

  @override
  Future<List<LatLonDto>?> cm93AreaOutline(
    String key,
    double eastM,
    double northM,
  ) async {
    cm93OutlineCalls.add((key, eastM, northM));
    // A small square about (40, -74), moved by the offset in a flat way:
    // 1 deg of latitude is 111,320 m, and a degree of longitude shrinks
    // with the cosine of the latitude.
    final dLat = northM / 111320;
    final dLon = eastM / (111320 * math.cos(40 * math.pi / 180));
    return [
      for (final (lat, lon) in [
        (40.0, -74.0),
        (40.0, -73.99),
        (40.01, -73.99),
        (40.01, -74.0),
      ])
        LatLonDto(lat: lat + dLat, lon: lon + dLon),
    ];
  }

  /// When set, [setCm93Offset] throws this.
  Object? cm93OffsetError;

  @override
  Future<void> setCm93Offset(String key, double eastM, double northM) async {
    cm93OffsetCalls.add((key, eastM, northM));
    final e = cm93OffsetError;
    if (e != null) throw e;
  }

  /// Every [s52Colours] and [s52Atlas] call, by mode.
  final s52ColourRequests = <ColourModeDto>[];
  final s52AtlasRequests = <ColourModeDto>[];

  /// The colour table: by default two colours, black and grey.
  Uint8List s52ColourTable = Uint8List.fromList(const [
    0, 0, 0, 255, 128, 128, 128, 255, //
  ]);

  /// The symbol table [s52Symbols] returns.
  List<S52SymbolDto> s52SymbolList = const [];

  /// What [s52ShallowColours] answers.
  List<int> shallowColours = const [];

  @override
  List<int> s52ShallowColours() => shallowColours;

  @override
  Uint8List s52Colours(ColourModeDto mode) {
    s52ColourRequests.add(mode);
    return s52ColourTable;
  }

  @override
  Uint8List s52Atlas(ColourModeDto mode) {
    s52AtlasRequests.add(mode);
    return tilePng;
  }

  @override
  List<S52SymbolDto> s52Symbols() => s52SymbolList;
  @override
  S52SettingsDto s52Settings() => s52;

  /// Checks the depths as the engine does (`InvalidInput`).
  @override
  Future<void> setS52Settings(S52SettingsDto s) async =>
      _saveS52(s, depthsConfirmed: false);

  @override
  Future<void> saveS52Depths(S52SettingsDto s) async =>
      _saveS52(s, depthsConfirmed: true);

  /// As the engine: a save that leaves the depths as they are does not
  /// clear a restore error unless it comes from "Save depths".
  void _saveS52(S52SettingsDto s, {required bool depthsConfirmed}) {
    final ok =
        s.shallowM.isFinite &&
        s.safetyM.isFinite &&
        s.deepM.isFinite &&
        0 <= s.shallowM &&
        s.shallowM <= s.safetyM &&
        s.safetyM <= s.deepM &&
        s.deepM <= 1000;
    if (!ok) throw _invalid('contour depths out of order or range');
    final sameDepths =
        s.shallowM == s52.shallowM &&
        s.safetyM == s52.safetyM &&
        s.deepM == s52.deepM;
    if (depthsConfirmed || !sameDepths) s52RestoreErrorText = null;
    s52 = s;
    _chartsChanged();
  }

  /// What [s52RestoreError] returns; a save clears it, as in the engine.
  String? s52RestoreErrorText;

  @override
  String? s52RestoreError() => s52RestoreErrorText;

  @override
  Future<Uint8List> renderTileWithVectors(
    int z,
    int x,
    int y,
    ColourModeDto mode,
    double pxPerMm,
  ) => Future.value(tilePng);

  /// Chart groups in order, the active one, detail and hidden paths, held
  /// as the engine holds them (paths normalised lexically, names trimmed).
  final groups = <ChartGroupDto>[];
  String? activeGroup;
  int detail = 0;
  final hidden = <String>{};
  int _groupIds = 0;

  static String _norm(String p) {
    final abs = p.startsWith('/');
    final parts = [
      for (final s in p.split('/'))
        if (s.isNotEmpty && s != '.') s,
    ];
    return (abs ? '/' : '') + parts.join('/');
  }

  static bool _under(String path, String base) =>
      path == base || path.startsWith(base.endsWith('/') ? base : '$base/');

  static BridgeError _invalid(String m) =>
      BridgeError(kind: BridgeErrorKind.invalidInput, message: m);

  void _chartsChanged() =>
      emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));

  @override
  Future<List<ChartGroupDto>> listChartGroups() async => List.of(groups);

  @override
  Future<void> saveChartGroup(ChartGroupDto g) async {
    final name = g.name.trim();
    if (name.isEmpty) throw _invalid('group name must not be blank');
    for (final o in groups) {
      if (o.id != g.id && o.name.trim().toLowerCase() == name.toLowerCase()) {
        throw _invalid('a group named ${o.name} already exists');
      }
    }
    final n = ChartGroupDto(
      id: g.id,
      name: name,
      elements: [
        for (final e in g.elements)
          GroupElementDto(
            path: _norm(e.path),
            excluded: [for (final x in e.excluded) _norm(x)],
          ),
      ],
    );
    final i = groups.indexWhere((x) => x.id == g.id);
    if (i >= 0) {
      groups[i] = n;
    } else {
      groups.add(n);
    }
    if (activeGroup == g.id) _chartsChanged();
  }

  @override
  Future<void> deleteChartGroup(String id) async {
    groups.removeWhere((x) => x.id == id);
    if (activeGroup == id) {
      activeGroup = null;
      _chartsChanged();
    }
  }

  @override
  String? activeChartGroup() => activeGroup;

  @override
  Future<void> setActiveChartGroup(String? id) async {
    final auto = id != null && autoOn && autoGroups.any((g) => g.id == id);
    if (id != null && !auto && !groups.any((g) => g.id == id)) {
      throw _invalid('no chart group with id $id');
    }
    activeGroup = id;
    _chartsChanged();
  }

  /// Automatic groups, by id. They are listed while [autoOn].
  List<ChartGroupDto> autoGroups = [];
  bool autoOn = true;

  /// What [takeGroupNotice] gives next (once).
  GroupNoticeDto? notice;

  /// Paths switched off (saved in the real engine).
  final switchedOff = <String>{};

  /// Every [setFolderOn] call (folder, on), and the folder names given.
  final folderCalls = <(String, bool)>[];
  final folderNames = <String, String>{};

  /// When set, the next [setFolderOn] or [renameChartFolder] throws it.
  BridgeError? failFolder;
  List<ChartHereDto> chartsHereList = [];

  /// Forces [anyChartSwitched] on, besides [switchedOff].
  bool anySwitched = false;
  bool overlayPacksOnValue = false;

  /// What [renderOverlayTile] returns (null: no overlay pack covers it),
  /// and every request.
  Uint8List? overlayTileBytes;
  final overlayTileRequests = <(int, int, int, ColourModeDto)>[];

  @override
  List<ChartGroupDto> listAutoChartGroups() =>
      autoOn ? List.of(autoGroups) : [];

  @override
  bool autoChartGroupsOn() => autoOn;

  @override
  Future<void> setAutoChartGroupsOn(bool on) async {
    autoOn = on;
    if (!on && activeGroup != null && activeGroup!.startsWith('auto:')) {
      activeGroup = null;
    }
    _chartsChanged();
  }

  @override
  Future<ChartGroupDto> copyAutoChartGroup(String id) async {
    final auto = autoGroups.where((g) => g.id == id).firstOrNull;
    if (auto == null) throw _invalid('no automatic chart group with id $id');
    final taken = {for (final g in groups) g.name.trim().toLowerCase()};
    var name = auto.name;
    for (var n = 2; taken.contains(name.trim().toLowerCase()); n++) {
      name = '${auto.name} $n';
    }
    final copy = ChartGroupDto(
      id: 'copy-${groups.length + 1}-${auto.id.hashCode}',
      name: name,
      elements: auto.elements,
    );
    groups.add(copy);
    return copy;
  }

  @override
  GroupNoticeDto? takeGroupNotice() {
    final n = notice;
    notice = null;
    return n;
  }

  /// What [takeChartNotice] gives, first first, each once.
  final chartNotices = <ChartNoticeDto>[];

  @override
  ChartNoticeDto? takeChartNotice() =>
      chartNotices.isEmpty ? null : chartNotices.removeAt(0);

  @override
  Future<void> setChartOn(String path, bool on) async {
    final p = _norm(path);
    if (on) {
      switchedOff.remove(p);
    } else {
      switchedOff.add(p);
    }
    _chartsChanged();
  }

  @override
  Future<void> setFolderOn(String folder, bool on) async {
    final fail = failFolder;
    if (fail != null) {
      failFolder = null;
      throw fail;
    }
    folderCalls.add((folder, on));
    final paths = {
      for (final c in chartList) _norm(c.path),
      for (final c in chartsHereList) _norm(c.info.path),
    }.where((p) => p.substring(0, p.lastIndexOf('/')) == folder);
    if (on) {
      switchedOff.removeAll(paths);
      coverage = null;
    } else {
      switchedOff.addAll(paths);
    }
    _chartsChanged();
  }

  @override
  Future<void> renameChartFolder(String folder, String name) async {
    final fail = failFolder;
    if (fail != null) {
      failFolder = null;
      throw fail;
    }
    if (name.trim().isEmpty) {
      folderNames.remove(_norm(folder));
    } else {
      folderNames[_norm(folder)] = name.trim();
    }
    _chartsChanged();
  }

  @override
  String chartFolderName(String folder) {
    final p = _norm(folder);
    return folderNames[p] ?? p.substring(p.lastIndexOf('/') + 1);
  }

  @override
  bool anyChartSwitched() => anySwitched || switchedOff.isNotEmpty;

  @override
  List<String> switchedOffCharts() =>
      switchedOff.difference(hidden).toList()..sort();

  @override
  List<ChartHereDto> chartsHere(
    double lat,
    double lon,
    double south,
    double west,
    double north,
    double east,
    int z,
  ) {
    calls.add('chartsHere $z');
    return List.of(chartsHereList);
  }

  /// What [chartsUnder] answers, and the zoom of every request.
  Map<String, String> chartsUnderMap = {};
  final chartsUnderRequests = <int>[];

  @override
  Future<Map<String, String>> chartsUnder(
    double lat,
    double lon,
    double south,
    double west,
    double north,
    double east,
    int z,
  ) async {
    chartsUnderRequests.add(z);
    return Map.of(chartsUnderMap);
  }

  /// What [chartPlaces] answers, once [chartPlacesHold] ends.
  Map<String, String> chartPlacesMap = {};
  Future<void>? chartPlacesHold;

  @override
  Future<Map<String, String>> chartPlaces(String folder) async {
    await chartPlacesHold;
    return Map.of(chartPlacesMap);
  }

  @override
  bool overlayPacksOn() => overlayPacksOnValue;

  @override
  Future<TileDto?> renderOverlayTile(int z, int x, int y, ColourModeDto mode) {
    overlayTileRequests.add((z, x, y, mode));
    final bytes = overlayTileBytes;
    return Future.value(
      bytes == null ? null : TileDto(png: bytes, complete: _nextComplete()),
    );
  }

  @override
  int chartDetail() => detail;

  @override
  Future<void> setChartDetail(int d) async {
    if (d < -5 || d > 5) throw _invalid('chart detail $d is outside -5..=5');
    detail = d;
    _chartsChanged();
  }

  @override
  List<String> hiddenCharts() => hidden.toList()..sort();

  @override
  Future<void> setChartHidden(String path, bool h) async {
    final p = _norm(path);
    if (h) {
      hidden.add(p);
    } else {
      hidden.remove(p);
    }
    _chartsChanged();
  }

  @override
  Future<bool> groupCovers(String? id, double lat, double lon) async {
    ChartGroupDto? g;
    if (id != null) {
      final i = groups.indexWhere((x) => x.id == id);
      if (i < 0) return false;
      g = groups[i];
    }
    return chartList.any((c) {
      if (c.kind == ChartKindDto.basemap || hidden.contains(_norm(c.path))) {
        return false;
      }
      final p = _norm(c.path);
      final inGroup =
          g == null ||
          g.elements.any(
            (e) => _under(p, e.path) && !e.excluded.any((x) => _under(p, x)),
          );
      return inGroup &&
          lat >= c.south &&
          lat <= c.north &&
          lon >= c.west &&
          lon <= c.east;
    });
  }

  /// What [viewCoverage] answers; when null, shown or nothing from
  /// [groupCovers] of the active group. Every request is kept (lat, lon, z).
  ViewCoverageDto? coverage;
  final coverageRequests = <(double, double, int)>[];

  @override
  Future<ViewCoverageDto> viewCoverage(
    double lat,
    double lon,
    double south,
    double west,
    double north,
    double east,
    int z,
  ) async {
    coverageRequests.add((lat, lon, z));
    final set = coverage;
    if (set != null) return set;
    final covered = await groupCovers(activeGroup, lat, lon);
    return coverageOf(
      covered ? ViewCoverageKind.shown : ViewCoverageKind.nothing,
    );
  }

  /// What [packView] answers; every request is kept (folder, area, zoom).
  /// [packViewGate] holds the answer back; [packViewError] fails it.
  PackViewDto? packViewAnswer;
  final packViewRequests = <(String, PackBoxDto, int)>[];
  Completer<void>? packViewGate;
  BridgeError? packViewError;

  @override
  Future<PackViewDto?> packView(String folder, PackBoxDto area, int z) async {
    packViewRequests.add((folder, area, z));
    await packViewGate?.future;
    final error = packViewError;
    if (error != null) throw error;
    return packViewAnswer;
  }

  /// What [chartCard] answers; every request is kept (lat, lon, z).
  ChartCardKind? card;
  final cardRequests = <(double, double, int)>[];

  @override
  Future<ChartCardKind?> chartCard(double lat, double lon, int z) async {
    cardRequests.add((lat, lon, z));
    return card;
  }

  @override
  String newChartGroupId() => 'group-${++_groupIds}';

  /// When set, the next [pushFix] throws it (once).
  Object? failPushFix;

  @override
  void pushFix(PositionFixDto fix) {
    final fail = failPushFix;
    if (fail != null) {
      failPushFix = null;
      throw fail;
    }
    pushed.add(fix);
  }

  /// Checks the config like the engine does (`InvalidInput`).
  @override
  void setSimulator(SimConfigDto? cfg) {
    if (cfg != null &&
        !(cfg.sogKn.isFinite &&
            cfg.sogKn >= 0 &&
            cfg.cogDeg >= 0 &&
            cfg.cogDeg <= 360 &&
            cfg.start.lat.abs() <= 90 &&
            cfg.start.lon.abs() <= 180)) {
      throw const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'bad simulator config',
      );
    }
    sim = cfg;
    simConfig = cfg;
    simulating.value = cfg != null;
  }

  @override
  bool positionIsOld() => positionOld && fix != null;

  @override
  bool positionMissing() => missing && fix == null;

  /// Every question put to [coloursNow], in order.
  final coloursAsks = <ColoursAskDto>[];

  /// The answer of [coloursNow]. The fake works out no sun: left null, it
  /// keeps the hand choice, or else what is shown, with no place.
  ColoursNowDto Function(ColoursAskDto ask)? coloursAnswer;

  @override
  ColoursNowDto coloursNow(ColoursAskDto ask) {
    coloursAsks.add(ask);
    return coloursAnswer?.call(ask) ??
        ColoursNowDto(
          mode: ask.hand?.mode ?? ask.shown,
          hand: ask.hand,
          place: ColourPlaceDto.none,
          waiting: false,
          checkInMs: 60000,
        );
  }

  @override
  PositionFixDto? lastFix() {
    calls.add('lastFix');
    return fix;
  }

  /// What [lastMotion] returns.
  MotionDto motion = const MotionDto();

  /// What [gpsRequest] returns.
  GpsRequestDto gpsReq = const GpsRequestDto(
    intervalMs: 1000,
    recording: false,
    following: false,
  );

  /// What [fixIntervalS] returns.
  double? fixInterval;

  /// Every value [setAppVisible] was called with, in order.
  final List<bool> visibleCalls = [];

  @override
  MotionDto lastMotion() => motion;

  @override
  void setAppVisible(bool visible) => visibleCalls.add(visible);

  @override
  GpsRequestDto gpsRequest() => gpsReq;

  @override
  double? fixIntervalS() => fixInterval;

  /// Whether this device may run the anchor watch (false: a phone or
  /// tablet).
  bool anchorAllowedHere = true;
  @override
  bool anchorAllowed() => anchorAllowedHere;

  /// The Boat GPS mark, and every value set.
  bool? boat;
  final boatGpsSet = <bool>[];
  @override
  bool? boatGps() => boat;
  @override
  void setBoatGps(bool v) {
    boatGpsSet.add(v);
    boat = v;
  }

  /// Magnetic variation. [magVar] is what the model gives; a manual value
  /// replaces it.
  double magVar = -1.2;
  MagZoneDto magZone = MagZoneDto.normal;

  /// Gives a different variation per place, when set (else [magVar]).
  double Function(double lat, double lon)? magVarAt;

  /// Every rangeBearing call as (from, to).
  final rangeBearingCalls = <(LatLonDto, LatLonDto)>[];

  /// Every magneticBearing call as (lat, lon, trueDeg).
  final magneticBearingCalls = <(double, double, double)>[];
  double? manual;
  final manualVarSet = <double?>[];
  Object? failSetManualVar;
  ModelInfoDto modelInfo = const ModelInfoDto(
    name: 'WMM-2025',
    epoch: 2025.0,
    coefDate: '11/13/2024',
    validToYear: 2030.0,
    fromFile: false,
  );
  final loadedModels = <String>[];
  int removedModels = 0;
  BridgeError? failLoadModel;
  @override
  VariationDto variationAt(double lat, double lon) => VariationDto(
    varDeg: manual ?? magVarAt?.call(lat, lon) ?? magVar,
    annualChangeDeg: manual == null ? 0.1 : 0,
    zone: manual == null ? magZone : MagZoneDto.normal,
    uncertaintyDeg: manual == null ? 0.5 : 0,
    manual: manual != null,
    expired: false,
    dateSuspect: false,
    modelName: manual == null ? modelInfo.name : 'Manual',
  );
  @override
  RangeBearingDto rangeBearing(LatLonDto from, LatLonDto to) {
    rangeBearingCalls.add((from, to));
    final p1 = from.lat * math.pi / 180, p2 = to.lat * math.pi / 180;
    final dl = (to.lon - from.lon) * math.pi / 180;
    final h =
        math.pow(math.sin((p2 - p1) / 2), 2) +
        math.cos(p1) * math.cos(p2) * math.pow(math.sin(dl / 2), 2);
    final nm = 2 * 3440.065 * math.asin(math.sqrt(h.clamp(0, 1).toDouble()));
    final y = math.sin(dl) * math.cos(p2);
    final x =
        math.cos(p1) * math.sin(p2) -
        math.sin(p1) * math.cos(p2) * math.cos(dl);
    final deg = (math.atan2(y, x) * 180 / math.pi + 360) % 360;
    return RangeBearingDto(distanceNm: nm, bearingDeg: deg);
  }

  @override
  double? magneticBearing(double lat, double lon, double trueDeg) {
    magneticBearingCalls.add((lat, lon, trueDeg));
    final v = variationAt(lat, lon);
    if (v.zone == MagZoneDto.blackout && !v.manual) return null;
    // East is least: magnetic = true - east variation, as the engine.
    return (trueDeg - v.varDeg) % 360;
  }

  @override
  ModelInfoDto magneticModel() => modelInfo;
  @override
  Future<ModelInfoDto> loadMagneticModel(String path) async {
    if (failLoadModel != null) throw failLoadModel!;
    loadedModels.add(path);
    modelInfo = ModelInfoDto(
      name: 'WMM-2025',
      epoch: 2025.0,
      coefDate: '11/13/2024',
      validToYear: 2030.0,
      fromFile: true,
    );
    return modelInfo;
  }

  @override
  Future<ModelInfoDto> removeMagneticModel() async {
    removedModels++;
    modelInfo = const ModelInfoDto(
      name: 'WMM-2025',
      epoch: 2025.0,
      coefDate: '11/13/2024',
      validToYear: 2030.0,
      fromFile: false,
    );
    return modelInfo;
  }

  @override
  double? manualVariation() => manual;
  @override
  Future<void> setManualVariation(double? varDeg) async {
    if (failSetManualVar != null) throw failSetManualVar!;
    manualVarSet.add(varDeg);
    manual = varDeg;
  }

  /// Every arm call as (at, radius). Like the engine, a successful arm
  /// emits Watching at 0 m (no fix yet) and saves the config.
  final arms = <(LatLonDto?, double)>[];
  int disarms = 0;

  /// Thrown by these calls when set: a BridgeError, or anything else
  /// (e.g. a flutter_rust_bridge PanicException).
  Object? failArm;
  Object? failDisarm;
  Object? failAnchorState;
  Object? failRestoreError;
  AnchorConfigDto? config;
  String? restoreError;

  /// Set the anchor state and send it as an event.
  void emitAnchor(AnchorStateDto s) {
    anchor = s;
    emit(EngineEventDto(kind: EngineEventKind.anchor, anchor: s));
  }

  @override
  void armAnchor(LatLonDto? at, double radiusM) {
    if (failArm != null) throw failArm!;
    arms.add((at, radiusM));
    final pos = at ?? fix?.pos;
    if (pos == null) {
      throw const BridgeError(kind: BridgeErrorKind.noFix, message: '');
    }
    config = AnchorConfigDto(anchor: pos, radiusM: radiusM);
    restoreError = null;
    // As the engine: no distance until a good fix after arming.
    emitAnchor(
      const AnchorStateDto(kind: AnchorStateKind.watching, isAlarm: false),
    );
  }

  @override
  void disarmAnchor() {
    if (failDisarm != null) throw failDisarm!;
    disarms++;
    config = null;
    emitAnchor(
      const AnchorStateDto(kind: AnchorStateKind.disarmed, isAlarm: false),
    );
  }

  @override
  AnchorStateDto anchorState() {
    calls.add('anchorState');
    if (failAnchorState != null) throw failAnchorState!;
    return anchor;
  }

  @override
  String? anchorRestoreError() {
    calls.add('anchorRestoreError');
    if (failRestoreError != null) throw failRestoreError!;
    return restoreError;
  }

  @override
  AnchorConfigDto? anchorConfig() => config;

  /// Stand-alone marks, and every call that changed them.
  final waypoints = <WaypointDto>[];
  final savedWaypoints = <WaypointDto>[];
  final deletedWaypoints = <String>[];
  @override
  Future<void> saveWaypoint(WaypointDto w) async {
    savedWaypoints.add(w);
    waypoints.removeWhere((x) => x.id == w.id);
    waypoints.add(w);
  }

  /// Every `marksInView` request, as (south, west, north, east, zoom, cellPx).
  final marksInViewCalls = <(double, double, double, double, double, double)>[];

  /// Every `listMarksPage` request, as (offset, limit, query).
  final listMarksPageCalls = <(int, int, String?)>[];

  /// The `near` and `byName` of each of those requests.
  final listMarksPageOrders = <(LatLonDto?, bool)>[];

  /// When set, [listMarksPage] waits for it.
  Completer<void>? listMarksPageGate;

  /// When set, `marksInView` waits for it (to test a slow, stale reply).
  /// One gate per call: the list is taken from the front.
  final marksInViewGates = <Completer<void>>[];

  @override
  Future<MarksInViewDto> marksInView(
    double south,
    double west,
    double north,
    double east,
    double zoom,
    double cellPx,
  ) async {
    marksInViewCalls.add((south, west, north, east, zoom, cellPx));
    if (marksInViewGates.isNotEmpty) await marksInViewGates.removeAt(0).future;
    if (failListWaypoints != null) throw failListWaypoints!;
    final inBox = _inBox(south, west, north, east);
    MarkItemDto one(WaypointDto w) => MarkItemDto(mark: w);
    if (inBox.length <= 300) {
      final clat = (south + north) / 2;
      final clon = _wrap(west + _width(west, east) / 2);
      inBox.sort(
        (a, b) => _d2(a.pos, clat, clon).compareTo(_d2(b.pos, clat, clon)),
      );
      return MarksInViewDto(
        items: inBox.map(one).toList(),
        total: inBox.length,
      );
    }
    final cellLon = cellPx * 360 / (256 * math.pow(2, zoom));
    final cellLat =
        cellLon * math.max(0.05, math.cos((south + north) / 2 * math.pi / 180));
    final cells = <(int, int), List<WaypointDto>>{};
    final items = <MarkItemDto>[];
    for (final w in inBox) {
      final sym = (w.sym ?? '').toLowerCase();
      if (sym == 'mob' || sym == 'man overboard') {
        items.add(one(w));
        continue;
      }
      final d = (w.pos.lon - west + 360) % 360;
      cells
          .putIfAbsent((
            (d / cellLon).floor(),
            ((w.pos.lat - south) / cellLat).floor(),
          ), () => [])
          .add(w);
    }
    for (final g in cells.values) {
      if (g.length == 1) {
        items.add(one(g.single));
        continue;
      }
      final lats = g.map((w) => w.pos.lat);
      final ds = g.map((w) => (w.pos.lon - west + 360) % 360);
      final minD = ds.reduce(math.min);
      items.add(
        MarkItemDto(
          cluster: MarkClusterDto(
            center: LatLonDto(
              lat: lats.reduce((a, b) => a + b) / g.length,
              lon: _wrap(west + ds.reduce((a, b) => a + b) / g.length),
            ),
            count: g.length,
            south: lats.reduce(math.min),
            west: _wrap(west + minD),
            north: lats.reduce(math.max),
            east: _wrap(west + minD) + (ds.reduce(math.max) - minD),
          ),
        ),
      );
    }
    return MarksInViewDto(items: items, total: inBox.length);
  }

  static double _wrap(double x) => ((x + 180) % 360 + 360) % 360 - 180;
  static double _width(double west, double east) {
    var w = east - west;
    if (w < 0) w += 360;
    return w;
  }

  static double _d2(LatLonDto p, double clat, double clon) {
    final dl = ((p.lon - clon).abs() % 360);
    final dlon = math.min(dl, 360 - dl);
    return (p.lat - clat) * (p.lat - clat) + dlon * dlon;
  }

  List<WaypointDto> _inBox(
    double south,
    double west,
    double north,
    double east,
  ) {
    final width = _width(west, east);
    return [
      for (final w in waypoints)
        if (w.pos.lat >= south &&
            w.pos.lat <= north &&
            ((w.pos.lon - west + 360) % 360 <= width || width >= 360))
          w,
    ];
  }

  @override
  Future<MarkListDto> listMarksPage(
    int offset,
    int limit, {
    String? query,
    LatLonDto? near,
    bool byName = false,
  }) async {
    listMarksPageCalls.add((offset, limit, query));
    listMarksPageOrders.add((near, byName));
    if (listMarksPageGate != null) await listMarksPageGate!.future;
    if (failListWaypoints != null) throw failListWaypoints!;
    final q = (query ?? '').toLowerCase();
    final all = [
      for (final w in waypoints)
        if (q.isEmpty || w.name.toLowerCase().contains(q)) w,
    ].reversed.toList(); // newest first, as the engine lists them
    int byNameThenId(WaypointDto a, WaypointDto b) {
      final n = a.name.compareTo(b.name);
      return n != 0 ? n : a.id.compareTo(b.id);
    }

    if (near != null) {
      all.sort((a, b) {
        final d = _away(near, a.pos).compareTo(_away(near, b.pos));
        return d != 0 ? d : byNameThenId(a, b);
      });
    } else if (byName) {
      all.sort((a, b) {
        final n = a.name.toLowerCase().compareTo(b.name.toLowerCase());
        return n != 0 ? n : a.id.compareTo(b.id);
      });
    }
    return MarkListDto(
      marks: all.skip(offset).take(limit).toList(),
      total: all.length,
    );
  }

  /// The angle between two places on a sphere: enough to order by.
  static double _away(LatLonDto a, LatLonDto b) {
    const r = math.pi / 180;
    final s = math.sin((b.lat - a.lat) * r / 2);
    final t = math.sin((b.lon - a.lon) * r / 2);
    return math.asin(
      math.sqrt(s * s + math.cos(a.lat * r) * math.cos(b.lat * r) * t * t),
    );
  }

  @override
  Future<void> deleteWaypoint(String id) async {
    deletedWaypoints.add(id);
    waypoints.removeWhere((x) => x.id == id);
  }

  /// Routes by id, and every call that changed or used them.
  final routes = <String, RouteDto>{};
  final savedRoutes = <RouteDto>[];
  final deletedRoutes = <String>[];
  final activated = <String>[];

  /// 'deactivate' and 'delete' calls, in the order they came.
  final routeCalls = <String>[];
  int deactivations = 0;
  @override
  Future<void> saveRoute(RouteDto r) async {
    savedRoutes.add(r);
    routes[r.id] = r;
  }

  @override
  Future<RouteDto> getRoute(String id) async =>
      routes[id] ??
      (throw const BridgeError(kind: BridgeErrorKind.notFound, message: ''));

  /// When set, [listRoutesPage] and [listTracks] throw it.
  Object? failListRoutes;
  Object? failListTracks;

  /// Every `listRoutesPage` request, as (offset, limit).
  final listRoutesPageCalls = <(int, int)>[];

  @override
  Future<RouteListDto> listRoutesPage(int offset, int limit) async {
    listRoutesPageCalls.add((offset, limit));
    if (failListRoutes != null) throw failListRoutes!;
    final all = [
      for (final r in routes.values)
        RouteSummaryDto(
          id: r.id,
          name: r.name,
          lengthNm: r.points.length * 1.5,
          points: r.points.length,
        ),
    ];
    return RouteListDto(
      routes: all.skip(offset).take(limit).toList(),
      total: all.length,
    );
  }

  @override
  Future<void> deleteRoute(String id) async {
    routeCalls.add('delete');
    deletedRoutes.add(id);
    if (failDeleteRoute != null) throw failDeleteRoute!;
    routes.remove(id);
    // Like the engine: deleting the followed route stops following it.
    if (activeId == id) {
      activeId = null;
      followedCopy = null;
      follow = null;
      emit(const EngineEventDto(kind: EngineEventKind.follow));
    }
    if (suspendedId == id) suspendedId = null;
  }

  /// When set, [deleteRoute] throws it, before anything stops or goes.
  BridgeError? failDeleteRoute;

  /// Every [renameRoute] and [renameTrack] call, as (id, name).
  final routeRenames = <(String, String)>[];
  final trackRenames = <(String, String)>[];

  /// When set, [renameRoute] and [renameTrack] throw it.
  BridgeError? failRename;

  /// Like the engine: trimmed, and blank is refused.
  String _newName(String name) {
    if (failRename != null) throw failRename!;
    final trimmed = name.trim();
    if (trimmed.isEmpty) {
      throw const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'Enter a name',
      );
    }
    return trimmed;
  }

  @override
  Future<void> renameRoute(String id, String name) async {
    routeRenames.add((id, name));
    final to = _newName(name);
    final route = routes[id];
    if (route == null) {
      throw const BridgeError(kind: BridgeErrorKind.notFound, message: '');
    }
    RouteDto renamed(RouteDto r) =>
        RouteDto(id: r.id, name: to, points: r.points);
    routes[id] = renamed(route);
    if (activeId == id && followedCopy != null) {
      followedCopy = renamed(followedCopy!);
    }
    if (suspendedId == id && suspendedCopy != null) {
      suspendedCopy = renamed(suspendedCopy!);
    }
  }

  /// What [suggestRouteName] answers; null: the fallback.
  String? suggestedRouteName;

  /// Every [suggestRouteName] call: from, to, fallback.
  final suggestRouteNameCalls = <(LatLonDto, LatLonDto, String)>[];

  @override
  Future<String> suggestRouteName(
    LatLonDto from,
    LatLonDto to,
    String fallback,
  ) async {
    suggestRouteNameCalls.add((from, to, fallback));
    return suggestedRouteName ?? fallback;
  }

  /// The route the fake "engine" follows (a copy, like the real one).
  String? activeId;
  RouteDto? followedCopy;

  /// When set, these calls throw it.
  BridgeError? failStopTrack;
  BridgeError? failActivate;
  BridgeError? failListWaypoints;

  /// When set, [deactivateRoute] throws it and following goes on. The
  /// real call cannot fail today; the app must still show what the engine
  /// reports, not what it asked for.
  BridgeError? failDeactivate;
  @override
  Future<void> activateRoute(String id) async {
    if (failActivate != null) throw failActivate!;
    activated.add(id);
    activeId = id;
    activeNext = 0;
    followedCopy = routes[id];
    // Like the engine: no status until the next fix.
    follow = null;
    emit(const EngineEventDto(kind: EngineEventKind.follow));
  }

  @override
  void deactivateRoute() {
    routeCalls.add('deactivate');
    deactivations++;
    if (failDeactivate != null) throw failDeactivate!;
    activeId = null;
    followedCopy = null;
    follow = null;
    emit(const EngineEventDto(kind: EngineEventKind.follow));
  }

  @override
  String? activeRouteId() => activeId;

  /// The followed route's next point, while one is followed.
  int activeNext = 0;
  @override
  int? activeRouteNext() => activeId == null ? null : activeNext;

  /// Every [goToRoutePoint] call: route id, from, to.
  final goToCalls = <(String, int, int)>[];

  /// When set, [goToRoutePoint] throws it and nothing changes.
  BridgeError? failGoTo;

  /// Where the next [goToRoutePoint] ends up, when the boat has already
  /// reached the point asked for.
  int? goToLands;

  @override
  Future<void> goToRoutePoint(String routeId, int from, int to) async {
    goToCalls.add((routeId, from, to));
    if (failGoTo != null) throw failGoTo!;
    if (from != activeNext) {
      throw const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'The next point has changed',
      );
    }
    activeNext = goToLands ?? to;
    goToLands = null;
    // The fake works out no status; a test sets [follow] itself.
    follow = null;
    emit(const EngineEventDto(kind: EngineEventKind.follow));
  }

  /// When set, [activeRoute] throws it.
  BridgeError? failActiveRoute;

  /// Every [activeRoute] call.
  int activeRouteReads = 0;
  @override
  Future<RouteDto?> activeRoute() async {
    activeRouteReads++;
    if (failActiveRoute != null) throw failActiveRoute!;
    final id = activeId;
    if (id == null) return null;
    return followedCopy ?? routes[id];
  }

  /// The route the MOB suspended (its id and copy), like the engine's.
  String? suspendedId;
  RouteDto? suspendedCopy;
  @override
  FollowStatusDto? followStatus() => follow;

  /// Tracks by id, the one being recorded, and the calls made.
  final tracks = <String, TrackDto>{};
  final trackStartedMs = <String, int>{};

  /// When a track ended, by id. Unset: the track has no end time.
  final trackEndedMs = <String, int>{};
  String? recording;
  final startedTracks = <String>[];
  int stops = 0;
  final deletedTracks = <String>[];

  /// 'stop' and 'delete' track calls, in the order they came.
  final trackCalls = <String>[];
  // Man overboard.
  MobStateDto mob = const MobStateDto(
    active: false,
    marks: [],
    causes: [],
    sounding: false,
    elapsedS: 0,
    tickSeq: 0,
    restored: false,
    simulatorNote: false,
  );
  final mobCalls = <String>[];

  /// The position of the last [moveMobMark] call.
  LatLonDto? movedMobTo;
  Object? clearMobError;

  /// While set, [clearMob] waits for it to complete (a slow engine).
  Completer<void>? clearMobGate;

  /// What [clearMob] says about the man overboard track.
  MobClearTrackDto clearMobTrack = MobClearTrackDto.none;

  /// The device offset from UTC given to the last [clearMob].
  int? clearMobUtcOffsetMin;

  /// When set, [markMob] throws it (the engine cannot really fail here).
  Object? markMobError;

  /// When set, [moveMobMark] throws it.
  Object? moveMobMarkError;

  /// When set, [undoMobMove] throws it.
  Object? undoMobMoveError;

  /// Each mark as it was before its moves, newest last.
  final _mobBeforeMove = <String, List<MobMarkDto>>{};

  /// When set, [silenceMob] throws it.
  Object? silenceMobError;
  String? mobRestoreErrorText;

  /// One engine tick: `tickSeq` moves on by one, and `elapsedS` by one while
  /// there are marks (as the engine's does), then the state is sent. Actions
  /// (press, silence, target, move) send events without ticking.
  void tickMob() {
    emitMob(
      MobStateDto(
        active: mob.active,
        marks: mob.marks,
        targetId: mob.targetId,
        guidance: mob.guidance,
        causes: mob.causes,
        sounding: mob.sounding,
        elapsedS: mob.marks.isEmpty ? mob.elapsedS : mob.elapsedS + 1,
        tickSeq: mob.tickSeq + 1,
        saveError: mob.saveError,
        restored: mob.restored,
        simulatorNote: mob.simulatorNote,
        suspendedRoute: mob.suspendedRoute,
      ),
    );
  }

  /// Set the MOB state and send it as an event.
  void emitMob(MobStateDto s) {
    mob = s;
    emit(EngineEventDto(kind: EngineEventKind.mob, mob: s));
  }

  MobMarkDto _mobMark(int number) => MobMarkDto(
    id: 'mob-mark-$number',
    number: number,
    pressedAtMs: 0,
    pos: fix?.pos,
    placedByHand: false,
    movedByHand: false,
    simulated: false,
  );

  /// Like the engine: a press makes (or adds to) an active MOB with an
  /// unacknowledged Press cause, and sends the state.
  @override
  MobStateDto markMob() {
    mobCalls.add('markMob');
    final fail = markMobError;
    if (fail != null) throw fail;
    final marks = [...mob.marks, _mobMark(mob.marks.length + 1)];
    // A press while active brings the Press cause back, unacknowledged, and
    // sounds again; other causes stay as they are.
    final causes = mob.active
        ? [
            for (final c in mob.causes)
              if (c.kind == MobCauseKind.press)
                const MobCauseDto(kind: MobCauseKind.press, acknowledged: false)
              else
                c,
            if (!mob.causes.any((c) => c.kind == MobCauseKind.press))
              const MobCauseDto(kind: MobCauseKind.press, acknowledged: false),
          ]
        : const [MobCauseDto(kind: MobCauseKind.press, acknowledged: false)];
    // Like the engine: the first press suspends the followed route.
    final suspend = !mob.active ? activeId : null;
    if (suspend != null) {
      suspendedId = suspend;
      suspendedCopy = followedCopy ?? routes[suspend];
      activeId = null;
      followedCopy = null;
      follow = null;
    }
    emitMob(
      MobStateDto(
        active: true,
        marks: marks,
        targetId: mob.targetId ?? marks.first.id,
        causes: causes,
        sounding: true,
        elapsedS: mob.elapsedS,
        tickSeq: mob.tickSeq,
        restored: mob.restored,
        simulatorNote: mob.simulatorNote,
        suspendedRoute: suspend != null
            ? routes[suspend]?.name ?? suspend
            : mob.suspendedRoute,
      ),
    );
    if (suspend != null) {
      emit(const EngineEventDto(kind: EngineEventKind.follow));
    }
    return mob;
  }

  @override
  void silenceMob() {
    mobCalls.add('silenceMob');
    final fail = silenceMobError;
    if (fail != null) throw fail;
    if (!mob.active) return;
    emitMob(
      MobStateDto(
        active: true,
        marks: mob.marks,
        targetId: mob.targetId,
        guidance: mob.guidance,
        causes: [
          for (final c in mob.causes)
            MobCauseDto(
              kind: c.kind,
              acknowledged: true,
              sinceMs: c.sinceMs,
              accuracyM: c.accuracyM,
            ),
        ],
        sounding: false,
        elapsedS: mob.elapsedS,
        tickSeq: mob.tickSeq,
        saveError: mob.saveError,
        restored: mob.restored,
        simulatorNote: mob.simulatorNote,
        suspendedRoute: mob.suspendedRoute,
      ),
    );
  }

  MobMarkDto _knownMark(String id) {
    return mob.marks.firstWhere(
      (m) => m.id == id,
      orElse: () => throw BridgeError(
        kind: BridgeErrorKind.notFound,
        message: 'no such mark',
      ),
    );
  }

  @override
  void setMobTarget(String id) {
    mobCalls.add('setMobTarget');
    _knownMark(id);
    emitMob(
      MobStateDto(
        active: mob.active,
        marks: mob.marks,
        targetId: id,
        guidance: mob.guidance,
        causes: mob.causes,
        sounding: mob.sounding,
        elapsedS: mob.elapsedS,
        tickSeq: mob.tickSeq,
        saveError: mob.saveError,
        restored: mob.restored,
        simulatorNote: mob.simulatorNote,
        suspendedRoute: mob.suspendedRoute,
      ),
    );
  }

  @override
  void moveMobMark(String id, LatLonDto to) {
    mobCalls.add('moveMobMark');
    movedMobTo = to;
    final fail = moveMobMarkError;
    if (fail != null) throw fail;
    (_mobBeforeMove[id] ??= []).add(_knownMark(id));
    emitMob(
      MobStateDto(
        active: mob.active,
        marks: [
          for (final m in mob.marks)
            if (m.id == id)
              MobMarkDto(
                id: m.id,
                number: m.number,
                pressedAtMs: m.pressedAtMs,
                pos: to,
                filledLateS: m.pos == null ? null : m.filledLateS,
                placedByHand: m.placedByHand || m.pos == null,
                movedByHand: m.movedByHand || m.pos != null,
                simulated: m.simulated,
                accuracyM: m.accuracyM,
                lastKnown: m.lastKnown,
                lastKnownAgeS: m.lastKnownAgeS,
              )
            else
              m,
        ],
        targetId: mob.targetId,
        guidance: mob.guidance,
        causes: mob.causes,
        sounding: mob.sounding,
        elapsedS: mob.elapsedS,
        tickSeq: mob.tickSeq,
        saveError: mob.saveError,
        restored: mob.restored,
        simulatorNote: mob.simulatorNote,
        suspendedRoute: mob.suspendedRoute,
      ),
    );
  }

  /// Like the engine: puts the mark back as it was before its last move.
  @override
  void undoMobMove(String id) {
    mobCalls.add('undoMobMove');
    final fail = undoMobMoveError;
    if (fail != null) throw fail;
    _knownMark(id);
    final before = _mobBeforeMove[id];
    if (before == null || before.isEmpty) {
      throw BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'there is no move to take back',
      );
    }
    final was = before.removeLast();
    emitMob(
      MobStateDto(
        active: mob.active,
        marks: [
          for (final m in mob.marks)
            if (m.id == id) was else m,
        ],
        targetId: mob.targetId,
        guidance: mob.guidance,
        causes: mob.causes,
        sounding: mob.sounding,
        elapsedS: mob.elapsedS,
        tickSeq: mob.tickSeq,
        saveError: mob.saveError,
        restored: mob.restored,
        simulatorNote: mob.simulatorNote,
        suspendedRoute: mob.suspendedRoute,
      ),
    );
  }

  @override
  MobStateDto mobState() => mob;

  @override
  String? mobRestoreError() => mobRestoreErrorText;

  /// What [dataStoreError] returns.
  DataStoreErrorDto? dataStoreErrorValue;

  /// Set it, and tell the app as the engine does.
  void setDataStoreError(DataStoreErrorDto? e) {
    dataStoreErrorValue = e;
    emit(EngineEventDto(kind: EngineEventKind.dataStore, dataStore: e));
  }

  int startNewDataFileCalls = 0;
  Object? startNewDataFileError;

  @override
  DataStoreErrorDto? dataStoreError() => dataStoreErrorValue;

  @override
  Future<void> startNewDataFile() async {
    startNewDataFileCalls++;
    if (startNewDataFileError != null) throw startNewDataFileError!;
    setDataStoreError(null);
  }

  /// What [takeDataNotice] returns once.
  String? dataNoticeText;

  /// What [followNote] returns.
  String? followNoteText;

  @override
  String? takeDataNotice() {
    final t = dataNoticeText;
    dataNoticeText = null;
    return t;
  }

  /// If set, [followNote] throws it.
  Object? followNoteError;

  @override
  String? followNote() {
    if (followNoteError != null) throw followNoteError!;
    return followNoteText;
  }

  /// Fails with [clearMobError] if set (the MOB then stays active). Else
  /// every mark with a position is saved, and the MOB goes inactive.
  @override
  Future<MobClearReportDto> clearMob(int utcOffsetMin) async {
    mobCalls.add('clearMob');
    clearMobUtcOffsetMin = utcOffsetMin;
    // A test can hold the call open to see the screen while it is pending.
    final gate = clearMobGate;
    if (gate != null) await gate.future;
    final err = clearMobError;
    if (err != null) throw err;
    _mobBeforeMove.clear();
    final saved = mob.marks.where((m) => m.pos != null).length;
    final skipped = [
      for (final m in mob.marks)
        if (m.pos == null) m.number,
    ];
    final route = mob.suspendedRoute;
    // Each mark with a position is kept as a mark, and the engine says so.
    for (final m in mob.marks) {
      if (m.pos case final pos?) {
        waypoints.removeWhere((w) => w.id == m.id);
        waypoints.add(
          WaypointDto(id: m.id, name: 'MOB ${m.number}', pos: pos, sym: 'mob'),
        );
      }
    }
    if (saved > 0) {
      emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
    }
    emitMob(
      const MobStateDto(
        active: false,
        marks: [],
        causes: [],
        sounding: false,
        elapsedS: 0,
        tickSeq: 0,
        restored: false,
        simulatorNote: false,
      ),
    );
    return MobClearReportDto(
      saved: saved,
      skipped: Uint32List.fromList(skipped),
      resumeRouteName: route,
      track: clearMobTrack,
    );
  }

  /// When set, [resumeSuspendedRoute] throws it and nothing is followed.
  BridgeError? failResume;

  /// Like the engine: the suspended route is followed again, with the
  /// points it has now (an edit during the MOB reached the engine's copy).
  @override
  void resumeSuspendedRoute() {
    mobCalls.add('resumeSuspendedRoute');
    if (failResume != null) throw failResume!;
    final id = suspendedId;
    if (id == null) return;
    suspendedId = null;
    activeId = id;
    followedCopy = routes[id] ?? suspendedCopy;
    follow = null;
    emit(const EngineEventDto(kind: EngineEventKind.follow));
  }

  @override
  void discardSuspendedRoute() {
    mobCalls.add('discardSuspendedRoute');
    suspendedId = null;
  }

  @override
  Future<String> startTrack(String name) async {
    startedTracks.add(name);
    recording = 'rec${startedTracks.length}';
    return recording!;
  }

  @override
  void stopTrack() {
    if (failStopTrack != null) throw failStopTrack!;
    trackCalls.add('stop');
    stops++;
    recording = null;
  }

  @override
  String? recordingTrack() => recording;

  /// What [recordingPaused] answers.
  bool recordingPausedNow = false;
  @override
  bool recordingPaused() => recordingPausedNow;

  @override
  Future<void> renameTrack(String id, String name) async {
    trackRenames.add((id, name));
    final to = _newName(name);
    final track = tracks[id];
    if (track == null) {
      throw const BridgeError(kind: BridgeErrorKind.notFound, message: '');
    }
    tracks[id] = TrackDto(id: id, name: to, points: track.points);
  }

  /// The recording's points, oldest first, for [recordingPath].
  List<TrackPointDto> recordingPoints = [];
  @override
  Future<List<TrackPointDto>> recordingPath(int max) async {
    if (recording == null) return [];
    final skip = recordingPoints.length - max;
    return recordingPoints.sublist(skip > 0 ? skip : 0);
  }

  /// When set, [getTrack] and [deleteTrack] wait for it: a call still in
  /// flight, as a delete of a 2M-point track is.
  Completer<void>? getTrackGate;
  Completer<void>? deleteTrackGate;

  /// When set, [deleteTrack] throws it after the call is logged.
  BridgeError? failDeleteTrack;

  /// With [failDeleteTrack]: the recording is stopped before the throw.
  bool failDeleteTrackAfterStop = false;

  /// [getTrack] for these ids waits for the gate.
  final getTrackGates = <String, Completer<void>>{};

  @override
  Future<TrackDto> getTrack(String id) async {
    if (getTrackGate != null) await getTrackGate!.future;
    if (getTrackGates[id] != null) await getTrackGates[id]!.future;
    return tracks[id] ??
        (throw const BridgeError(kind: BridgeErrorKind.notFound, message: ''));
  }

  @override
  Future<List<TrackSummaryDto>> listTracks() async {
    if (failListTracks != null) throw failListTracks!;
    // The list as it was when asked, even if the reply is held back.
    final list = [
      for (final t in tracks.values)
        TrackSummaryDto(
          id: t.id,
          name: t.name,
          startedMs: trackStartedMs[t.id] ?? 1766000000000,
          endedMs: trackEndedMs[t.id],
          lengthNm: 2.5,
          points: t.points.length,
        ),
    ];
    if (listTracksGates.isNotEmpty) await listTracksGates.removeAt(0).future;
    return list;
  }

  /// Each `listTracks` call waits for the next gate here, if any.
  final listTracksGates = <Completer<void>>[];
  @override
  Future<void> deleteTrack(String id) async {
    deletedTracks.add(id);
    trackCalls.add('delete');
    if (deleteTrackGate != null) await deleteTrackGate!.future;
    if (failDeleteTrack != null) {
      // A late failure: the engine had already stopped the recording.
      if (failDeleteTrackAfterStop && recording == id) {
        recording = null;
        stops++;
      }
      throw failDeleteTrack!;
    }
    // As the engine does: deleting the recorded track stops the recording.
    if (recording == id) {
      recording = null;
      stops++;
    }
    tracks.remove(id);
  }

  // GPX. Set the results; the calls are recorded.

  /// What [gpxPreview] returns, and what it throws instead when set.
  GpxPreviewDto? gpxPreviewResult;
  Object? gpxPreviewError;
  final gpxPreviewPaths = <String>[];

  /// What [gpxImport] returns (or throws), every call, and a hook to
  /// change the fake's data like the engine does. A completer in
  /// [gpxImportGate] holds the import until it completes.
  GpxImportReportDto gpxImportResult = const GpxImportReportDto(
    waypoints: 0,
    routes: 0,
    tracks: 0,
    skippedCount: 0,
    skipped: [],
  );
  Object? gpxImportError;
  Completer<void>? gpxImportGate;
  void Function()? onGpxImport;
  final gpxImports = <(String, GpxSelectionDto)>[];

  /// What [gpxExportPointCount] says, what [gpxExport] returns (the points
  /// left out), and every call.
  int gpxPointCount = 0;
  int gpxExportSkipped = 0;
  Object? gpxExportError;

  /// Holds an export open until it completes.
  Completer<void>? gpxExportGate;
  final gpxExports = <(ExportSelectionDto, String)>[];
  final gpxCountQueries = <ExportSelectionDto>[];

  @override
  Future<GpxPreviewDto> gpxPreview(String path) async {
    gpxPreviewPaths.add(path);
    if (gpxPreviewError != null) throw gpxPreviewError!;
    return gpxPreviewResult ??
        (throw const BridgeError(kind: BridgeErrorKind.badFile, message: ''));
  }

  @override
  Future<GpxImportReportDto> gpxImport(String path, GpxSelectionDto sel) async {
    gpxImports.add((path, sel));
    await gpxImportGate?.future;
    if (gpxImportError != null) throw gpxImportError!;
    onGpxImport?.call();
    final r = gpxImportResult;
    if (r.waypoints + r.routes + r.tracks > 0) {
      emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
    }
    return r;
  }

  @override
  Future<GpxExportCheckDto> gpxExportCheck(ExportSelectionDto sel) async {
    gpxCountQueries.add(sel);
    // The engine owns the limit (dhruva_gpx::TRACK_POINT_LIMIT).
    return GpxExportCheckDto(
      points: gpxPointCount,
      limit: 2000000,
      tooMany: gpxPointCount > 2000000,
    );
  }

  @override
  Future<int> gpxExport(ExportSelectionDto sel, String path) async {
    gpxExports.add((sel, path));
    await gpxExportGate?.future;
    if (gpxExportError != null) throw gpxExportError!;
    return gpxExportSkipped;
  }

  // Tides. Set the results; the calls are recorded.
  List<TideSourceDto> tideSourceList = [];
  List<TideStationStateDto> tideStates = [];
  TidePredictionDto? tidePredictionResult;
  BridgeError? tidePredictionError;
  TideDayDto tideDay = const TideDayDto(startMs: 0, endMs: 86400000);

  /// What `tideNow` gives; `notFound` when null.
  TideNowDto? tideNowResult;
  BridgeError? tideNowError;

  /// `tideNow` arguments: (id, atMs).
  final tideNowQueries = <(String, int)>[];

  /// Paths of each `addTideFiles` call.
  final addedTideFiles = <List<String>>[];

  /// `stationsIn` arguments: (south, west, north, east, atMs, max).
  final tideStationQueries = <(double, double, double, double, int, int)>[];

  /// `tidePrediction` arguments: (id, fromMs, toMs).
  final tidePredictionQueries = <(String, int, int)>[];

  /// Source changes and day lookups, as short strings.
  final tideCalls = <String>[];

  @override
  List<TideSourceDto> tideSources() => tideSourceList;

  /// When set, `addTideFiles` throws it (after recording the paths).
  BridgeError? addTideError;

  @override
  Future<void> addTideFiles(List<String> paths) async {
    addedTideFiles.add(List.of(paths));
    final e = addTideError;
    if (e != null) throw e;
  }

  @override
  void removeTideSource(String key) => tideCalls.add('remove $key');
  @override
  void moveTideSource(String key, bool up) =>
      tideCalls.add('move $key ${up ? 'up' : 'down'}');
  @override
  void setBuiltinTidesEnabled(String key, bool on) =>
      tideCalls.add('builtin $key ${on ? 'on' : 'off'}');
  @override
  Future<List<TideStationStateDto>> tideStationsIn(
    double south,
    double west,
    double north,
    double east,
    int atMs,
    int max,
  ) async {
    tideStationQueries.add((south, west, north, east, atMs, max));
    return tideStates;
  }

  @override
  Future<TidePredictionDto> tidePrediction(
    String id,
    int fromMs,
    int toMs,
  ) async {
    tidePredictionQueries.add((id, fromMs, toMs));
    final err = tidePredictionError;
    if (err != null) throw err;
    return tidePredictionResult ??
        (throw const BridgeError(kind: BridgeErrorKind.notFound, message: ''));
  }

  @override
  Future<TideNowDto> tideNow(String id, int atMs) async {
    tideNowQueries.add((id, atMs));
    final err = tideNowError;
    if (err != null) throw err;
    return tideNowResult ??
        (throw const BridgeError(kind: BridgeErrorKind.notFound, message: ''));
  }

  @override
  TideDayDto tideStationDay(String id, int year, int month, int day) {
    tideCalls.add('day $id $year-$month-$day');
    return tideDay;
  }

  // Plugins (plan Task 15). The fake follows the engine's rules: an offer
  // is used up by one install try, a downgrade never installs, a different
  // author installs only when accepted, a draft needs the hash the person
  // saw, and every change is announced as a plugins event.

  static BridgeError _plugErr(BridgeErrorKind k, String m) =>
      BridgeError(kind: k, message: m);

  /// What [pluginInspect] offers next (null: "not a package").
  InstallOfferDto? nextOffer;

  /// Makes [pluginInspect] fail with badFile.
  bool failInspect = false;

  /// The package bytes of every [pluginInspect] call.
  final inspected = <Uint8List>[];
  final _offers = <int, InstallOfferDto>{};
  final _plugins = <String, _FakePlugin>{};
  bool masterOn = true;
  bool internetOn = true; // the engine's default
  String? pluginsOffReasonText;

  /// The settings pages the "plugins" describe (JSON schema text).
  final settingsSchemas = <String, String>{};
  final _settings = <String, String>{};

  /// Panel trees by (plugin, panel).
  final panels = <(String, String), UiNodeDto>{};

  /// Every [pluginUi] call.
  final uiActions =
      <({String plugin, String panel, String node, UiActionDto action})>[];

  /// Every [pluginPressSave] call.
  final saveActions =
      <({String plugin, String panel, String node, String label})>[];
  List<PluginLayerInfoDto> pluginLayerList = [];

  /// Time-based layers: the features each shows and when, by (plugin,
  /// layer). Set one and the fake reports the layer as timed, with the set
  /// shown at [pluginNowMs], and logs the labels of the features each tile
  /// request would draw.
  final pluginTimed = <(String, String), List<FakeTimedFeature>>{};

  /// The time the fake engine calls now, UTC milliseconds.
  int pluginNowMs = 0;

  /// How many times the app read the layer list.
  int pluginLayersCalls = 0;

  /// When set, reading the layer list throws it (the read is still counted).
  Object? pluginLayersError;

  /// For each tile request of a time-based layer: its layer and the labels
  /// of the features drawn at [pluginNowMs].
  final pluginTileShown = <(String, List<String>)>[];

  /// The field layers the fake engine has. A test changes them and calls
  /// [emitFieldsChanged].
  List<FieldLayerDto> fieldLayerList = [];
  int fieldLayersCalls = 0;
  Object? fieldLayersError;

  /// Every [fieldWashTile] or [fieldMarksTile] request: layer, z, x, y.
  final fieldTileRequests = <(String, int, int, int)>[];
  FieldTileDto? fieldTileResult;

  /// How long [fieldWashTile] or [fieldMarksTile] takes to answer (zero: at once).
  Duration fieldTileDelay = Duration.zero;

  /// The time each [fieldWashTile] or [fieldMarksTile] was asked for (what the engine draws).
  final fieldTileTimes = <int>[];

  /// When set, how long [fieldWashTile] or [fieldMarksTile] takes for a tile of that time (instead
  /// of [fieldTileDelay]): to make answers arrive out of order.
  Duration Function(int timeMs)? fieldTileDelayFor;

  /// When set, [fieldWashTile] or [fieldMarksTile] throws this (after [fieldTileDelay]).
  Object? fieldTileError;

  /// What [fieldLegend] returns.
  List<FieldLegendBandDto> fieldLegendBands = const [];

  /// The chart time: null is now (at [pluginNowMs]). Without
  /// [chartTimeWorks] (no plugin manager) [setChartTime] does nothing.
  int? chartTimeMs;
  bool chartTimeWorks = true;
  final chartTimeSets = <int?>[];

  /// What [fieldsAt] returns, and the points it was asked for.
  List<PointValueDto> pointValues = [];
  final fieldsAsked = <(double, double)>[];
  Object? fieldsError;

  /// What [pluginChartButtons] lists (less those of a plugin switched off),
  /// and the presses. [emitChartButtonsChanged] after changing it.
  List<ChartButtonDto> chartButtonList = [];
  final pressedChartButtons = <(String, String)>[];

  /// What [pluginPlaceButtons] lists, the presses, and what the next press
  /// is refused with.
  List<PlaceButtonDto> placeButtonList = [];
  final pressedPlaces = <(String, String, LatLonDto, String?)>[];
  String? pressPlaceRefusal;

  /// What [pluginPickAt] answers, and each tap asked about.
  PanelPickDto? panelPick;
  final panelPickTaps = <(LatLonDto, double, double)>[];

  /// What [fieldHere] answers for a plugin's field ids, and each call.
  FieldHereDto? Function(String plugin, List<String> ids)? fieldHereResult;
  final fieldHereCalls = <(String, List<String>, LatLonDto?, LatLonDto)>[];

  /// The plugins the person switched off.
  final hiddenPlugins = <String>{};

  /// What [shownAreas] answers, by plugin.
  Map<String, List<GeoBoxDto>> shownAreasByPlugin = {};

  /// What [pluginPanels] lists (the engine lists the panels of running
  /// plugins; set it and send a stateChanged event).
  List<PluginPanelInfoDto> pluginPanelList = [];

  /// What [pluginLayerTile] returns (null: nothing in the tile) and every
  /// request.
  Uint8List? pluginTileBytes;
  final pluginTileRequests = <(String, String, int, int, int, double)>[];
  ColourModeDto? pluginColourMode;
  List<DraftDto> draftList = [];
  final approvedDrafts = <String>[];

  /// The hash each approved draft was approved with.
  final approvedHashes = <String, Uint8List>{};
  final pickedFiles = <(int, String?)>[];
  final cancelledJobs = <(String, int)>[];
  bool foreground = true;

  /// Announce a plugin event, as the engine does.
  void emitPluginEvent(PluginEventDto e) =>
      emit(EngineEventDto(kind: EngineEventKind.plugins, plugin: e));

  void _changed(String id) => emitPluginEvent(
    PluginEventDto(
      kind: PluginEventKind.stateChanged,
      plugin: id,
      extensions: const [],
      names: const [],
    ),
  );

  _FakePlugin _plugin(String id) =>
      _plugins[id] ?? (throw _plugErr(BridgeErrorKind.notFound, 'no $id'));

  @override
  Future<List<PluginInfoDto>> plugins() async => [
    for (final p in _plugins.values) p.dto(),
  ];

  @override
  String? pluginsOffReason() => pluginsOffReasonText;

  @override
  Future<InstallOfferDto> pluginInspect(Uint8List package) async {
    inspected.add(package);
    final o = nextOffer;
    if (failInspect || o == null) {
      throw _plugErr(BridgeErrorKind.badFile, 'This is not a plugin package');
    }
    _offers[o.token] = o;
    return o;
  }

  @override
  Future<void> pluginInstall(
    int token, {
    required bool turnOn,
    bool acceptNewKey = false,
  }) async {
    final o = _offers.remove(token);
    if (o == null) {
      throw _plugErr(
        BridgeErrorKind.invalidInput,
        'This install ran out of time. Choose the file again.',
      );
    }
    if (o.trust == TrustDto.downgrade) {
      throw _plugErr(
        BridgeErrorKind.invalidInput,
        'This version is not newer than the one you have.',
      );
    }
    if (o.trust == TrustDto.differentKey && !acceptNewKey) {
      throw _plugErr(
        BridgeErrorKind.invalidInput,
        'This is signed by a different author than the version you have.',
      );
    }
    final m = o.manifest;
    _plugins[m.id] = _FakePlugin(
      id: m.id,
      name: m.name,
      icon: m.icon,
      version: m.version,
      author: m.author,
      licence: m.licence,
      signed: o.signed,
      keyFingerprint: o.keyFingerprint,
      state: turnOn ? PluginStateDto.running : PluginStateDto.off,
      permissions: {
        for (final p in m.permissions) p.permission: (p.reason, true),
      },
      memoryBytes: m.memoryBytes,
      storageBytes: m.storageBytes,
    );
    _changed(m.id);
  }

  /// Put a plugin in a state the engine would (a fault, strikes), with the
  /// engine's reason text. [quietly]: its event has not arrived yet.
  void setPluginState(
    String id,
    PluginStateDto state, {
    String? reason,
    bool quietly = false,
  }) {
    _plugin(id)
      ..state = state
      ..stateReason = reason;
    if (!quietly) _changed(id);
  }

  @override
  Future<void> pluginRemove(String id) async {
    _plugin(id);
    _plugins.remove(id);
    _settings.remove(id);
    _changed(id);
  }

  @override
  Future<void> pluginSetOn(String id, bool on) async {
    _plugin(id)
      ..state = on ? PluginStateDto.running : PluginStateDto.off
      ..stateReason = null;
    _changed(id);
  }

  @override
  Future<void> pluginTurnOn(String id) => pluginSetOn(id, true);

  @override
  Future<bool> pluginsMasterOn() async => masterOn;

  @override
  Future<bool> pluginsInternetOn() async => internetOn;

  @override
  Future<void> pluginsSetMaster(bool on) async => masterOn = on;

  @override
  Future<void> pluginsSetInternet(bool on) async => internetOn = on;

  @override
  Future<void> pluginRevoke(String id, PermissionDto p, bool revoked) async {
    final plugin = _plugin(id);
    final had = plugin.permissions[p];
    if (had == null) {
      throw _plugErr(
        BridgeErrorKind.invalidInput,
        'this plugin never had that permission',
      );
    }
    plugin.permissions[p] = (had.$1, !revoked);
    _changed(id);
  }

  @override
  Future<void> pluginMuteNotices(String id, bool muted) async {
    _plugin(id).noticesMuted = muted;
  }

  @override
  String? pluginSettingsSchema(String id) => settingsSchemas[id];

  @override
  Future<String> pluginSettings(String id) async {
    _plugin(id);
    return _settings[id] ?? '{}';
  }

  @override
  Future<void> pluginSetSettings(String id, String json) async {
    _plugin(id);
    _settings[id] = json;
  }

  @override
  UiNodeDto? pluginPanel(String id, String panel) => panels[(id, panel)];

  /// Thrown by the next presses of a plugin's controls ([pluginUi] and
  /// [pluginPressChartButton]).
  BridgeError? pluginPressError;

  @override
  Future<void> pluginUi(
    String id,
    String panel,
    String node,
    UiActionDto a,
  ) async {
    if (pluginPressError case final e?) throw e;
    final p = _plugin(id);
    if (p.state != PluginStateDto.running) {
      throw _plugErr(BridgeErrorKind.invalidInput, 'plugin is not running');
    }
    uiActions.add((plugin: id, panel: panel, node: node, action: a));
    await pluginUiGate;
  }

  /// While set, [pluginUi] answers only once it completes (a slow plugin).
  Future<void>? pluginUiGate;

  @override
  Future<void> pluginPressSave(
    String id,
    String panel,
    String node,
    String label,
  ) async {
    final p = _plugin(id);
    if (p.state != PluginStateDto.running) {
      throw _plugErr(BridgeErrorKind.invalidInput, 'plugin is not running');
    }
    saveActions.add((plugin: id, panel: panel, node: node, label: label));
  }

  @override
  List<PluginPanelInfoDto> pluginPanels() => List.of(pluginPanelList);

  @override
  Future<List<PluginLayerInfoDto>> pluginLayers() async {
    pluginLayersCalls++;
    if (pluginLayersError case final e?) throw e;
    return [
      for (final l in pluginLayerList)
        if (pluginTimed[(l.plugin, l.layer)] case final f?)
          PluginLayerInfoDto(
            plugin: l.plugin,
            layer: l.layer,
            name: l.name,
            on_: l.on_,
            opacity: l.opacity,
            stopped: l.stopped,
            timed: true,
            timeState: _timeState(f, pluginNowMs),
          )
        else
          l,
    ];
  }

  /// The number of range edges `nowMs` is past, as the engine counts them.
  static int _timeState(List<FakeTimedFeature> f, int nowMs) {
    final edges = <int>{
      for (final t in f) ...[t.fromMs, t.toMs + 1],
    };
    return edges.where((e) => e <= nowMs).length;
  }

  @override
  Future<Uint8List?> pluginLayerTile(
    String plugin,
    String layer,
    int z,
    int x,
    int y,
    double pxPerMm,
  ) async {
    if (z < 0 || z > 22 || x < 0 || y < 0 || x >= 1 << z || y >= 1 << z) {
      throw _plugErr(
        BridgeErrorKind.invalidInput,
        'tile $z/$x/$y is off the world',
      );
    }
    pluginTileRequests.add((plugin, layer, z, x, y, pxPerMm));
    if (pluginTimed[(plugin, layer)] case final f?) {
      pluginTileShown.add((
        layer,
        [
          for (final t in f)
            if (t.fromMs <= pluginNowMs && pluginNowMs <= t.toMs) t.label,
        ],
      ));
    }
    return pluginTileBytes;
  }

  @override
  Uint8List pluginPalette(ColourModeDto mode) {
    // 16 colours, RGBA. Night is red on black.
    final night = mode == ColourModeDto.night;
    final out = Uint8List(64);
    for (var i = 0; i < 16; i++) {
      out[i * 4] = 40 + i * 12;
      out[i * 4 + 1] = night ? 0 : 40 + i * 12;
      out[i * 4 + 2] = night ? 0 : 40 + i * 12;
      out[i * 4 + 3] = 255;
    }
    return out;
  }

  @override
  void pluginSetColourMode(ColourModeDto mode) => pluginColourMode = mode;

  @override
  Future<void> setPluginLayer(
    String plugin,
    String layer,
    bool on,
    double opacity,
  ) async {
    if (!opacity.isFinite || opacity < 0.1 || opacity > 1.0) {
      throw _plugErr(
        BridgeErrorKind.invalidInput,
        'opacity must be between 0.1 and 1',
      );
    }
    final i = pluginLayerList.indexWhere(
      (l) => l.plugin == plugin && l.layer == layer,
    );
    if (i < 0) throw _plugErr(BridgeErrorKind.notFound, 'no such layer');
    final l = pluginLayerList[i];
    pluginLayerList = List.of(pluginLayerList)
      ..[i] = PluginLayerInfoDto(
        plugin: l.plugin,
        layer: l.layer,
        name: l.name,
        on_: on,
        opacity: opacity,
        stopped: l.stopped,
        timed: l.timed,
        timeState: l.timeState,
      );
    emitPluginEvent(
      PluginEventDto(
        kind: PluginEventKind.layerChanged,
        plugin: plugin,
        layer: layer,
        extensions: const [],
        names: const [],
      ),
    );
  }

  @override
  Future<List<FieldLayerDto>> fieldLayers() async {
    fieldLayersCalls++;
    if (fieldLayersError case final e?) throw e;
    final t = chartTime().utcMs;
    return [
      for (final l in fieldLayerList)
        FieldLayerDto(
          id: l.id,
          plugin: l.plugin,
          quantity: l.quantity,
          source: l.source,
          runMs: l.runMs,
          validTimes: l.validTimes,
          on_: l.on_ && pluginOnChart(l.plugin),
          look: l.look,
          looks: l.looks,
          wash: l.wash,
          marks: l.marks,
          inRangeAtChartTime:
              l.validTimes.inner.isNotEmpty &&
              t >= l.validTimes.inner.first &&
              t <= l.validTimes.inner.last,
          stopped: l.stopped,
          generation: l.generation,
        ),
    ];
  }

  Future<FieldTileDto?> _fieldAnswer(
    String layer,
    int z,
    int x,
    int y,
    double pxPerMm,
    ColourModeDto mode,
    int timeMs,
  ) async {
    fieldTileRequests.add((layer, z, x, y));
    fieldTileTimes.add(timeMs);
    final delay = fieldTileDelayFor?.call(timeMs) ?? fieldTileDelay;
    if (delay > Duration.zero) {
      await Future<void>.delayed(delay);
    }
    if (fieldTileError case final e?) throw e;
    return fieldTileResult;
  }

  @override
  Future<FieldTileDto?> fieldWashTile(
    String layer,
    int z,
    int x,
    int y,
    double pxPerMm,
    ColourModeDto mode,
    int timeMs,
  ) async {
    final t = await _fieldAnswer(layer, z, x, y, pxPerMm, mode, timeMs);
    return t == null || !t.png ? null : t;
  }

  @override
  Future<FieldTileDto?> fieldMarksTile(
    String layer,
    int z,
    int x,
    int y,
    double pxPerMm,
    ColourModeDto mode,
    int timeMs,
  ) async {
    final t = await _fieldAnswer(layer, z, x, y, pxPerMm, mode, timeMs);
    return t == null || t.png ? null : t;
  }

  @override
  Uint8List fieldPalette(ColourModeDto mode) {
    final night = mode == ColourModeDto.night;
    final ink = night ? [200, 0, 0, 255] : [14, 24, 38, 255];
    final outline = night ? [0, 0, 0, 255] : [255, 255, 255, 255];
    return Uint8List.fromList([...pluginPalette(mode), ...ink, ...outline]);
  }

  /// The sizes last set with [setFieldMarkSizes].
  FieldMarkSizesDto? fieldMarkSizes;

  @override
  void setFieldMarkSizes(FieldMarkSizesDto sizes) => fieldMarkSizes = sizes;

  /// What [fieldGlyphs] returns, and the calls made: mode and scale.
  FieldGlyphsDto? fieldGlyphsResult;
  final fieldGlyphsCalls = <(ColourModeDto, double)>[];

  @override
  FieldGlyphsDto fieldGlyphs(ColourModeDto mode, double scale, double pxPerMm) {
    fieldGlyphsCalls.add((mode, scale));
    return fieldGlyphsResult ??
        FieldGlyphsDto(png: Uint8List(0), symbols: const []);
  }

  @override
  Future<List<FieldLegendBandDto>> fieldLegend(
    String layer,
    ColourModeDto mode,
  ) async => fieldLegendBands;

  @override
  ChartTimeDto chartTime() => chartTimeMs == null
      ? ChartTimeDto(utcMs: pluginNowMs, isNow: true)
      : ChartTimeDto(utcMs: chartTimeMs!, isNow: false);

  @override
  void setChartTime(int? utcMs) {
    chartTimeSets.add(utcMs);
    if (chartTimeWorks) chartTimeMs = utcMs;
  }

  @override
  Future<List<int>> chartTimeSteps() async => ({
    for (final l in fieldLayerList)
      if (l.on_ && pluginOnChart(l.plugin)) ...l.validTimes.inner,
  }.toList()..sort());

  @override
  Future<List<PointValueDto>> fieldsAt(double lat, double lon) async {
    fieldsAsked.add((lat, lon));
    if (fieldsError case final e?) throw e;
    return pointValues;
  }

  @override
  List<ChartButtonDto> pluginChartButtons() => [
    for (final b in chartButtonList)
      if (pluginOnChart(b.plugin)) b,
  ];

  @override
  Future<void> pluginPressChartButton(String plugin, String id) async {
    if (pluginPressError case final e?) throw e;
    pressedChartButtons.add((plugin, id));
  }

  @override
  Future<PanelPickDto?> pluginPickAt(
    LatLonDto at,
    double zoom,
    double radiusPx,
  ) async {
    panelPickTaps.add((at, zoom, radiusPx));
    return panelPick;
  }

  /// Set to answer [pluginTimeSpan] with this, whatever the panel says.
  TimeSpanDto? timeSpan;

  /// As the engine reads them: the hints `time-from` and `time-to` on the
  /// root of the tree in [panels], both numbers from 1970 to 9999 and in
  /// order.
  @override
  TimeSpanDto? pluginTimeSpan(String plugin, String panel) {
    if (timeSpan case final set?) return set;
    final hints = panels[(plugin, panel)]?.hints;
    int? ms(String name) {
      final v = hints?.where((h) => h.name == name).firstOrNull?.value;
      if (v == null || !RegExp(r'^\+?[0-9]+$').hasMatch(v)) return null;
      final n = int.tryParse(v);
      return n != null && n <= 253402300799999 ? n : null;
    }

    final from = ms('time-from');
    final to = ms('time-to');
    if (from == null || to == null || from >= to) return null;
    return TimeSpanDto(fromMs: from, toMs: to);
  }

  /// What [pluginTimeNear] answers, or throws, and what it was asked.
  int? timeNear;
  Object? timeNearError;
  final List<(String, String, LatLonDto, double, double)> timeNearAsks = [];

  @override
  Future<int?> pluginTimeNear(
    String plugin,
    String panel,
    LatLonDto at,
    double zoom,
    double radiusPx,
  ) async {
    timeNearAsks.add((plugin, panel, at, zoom, radiusPx));
    if (timeNearError case final e?) throw e;
    return timeNear;
  }

  /// What [pluginLayerBounds] answers, by (plugin, layer).
  final Map<(String, String), BoundsDto> pluginLayerBoundsMap = {};

  @override
  BoundsDto? pluginLayerBounds(String plugin, String layer) =>
      pluginLayerBoundsMap[(plugin, layer)];

  /// As the engine lists them, from [panels]: a position with the hint
  /// `chart`, set and not greyed out, of a listed panel of a plugin that is
  /// not hidden, whose layer is in [pluginLayerList] and on.
  @override
  Future<List<PluginPlaceDto>> pluginPlaces() async {
    final out = <PluginPlaceDto>[];
    for (final p in pluginPanelList) {
      final tree = panels[(p.plugin, p.panel)];
      if (tree == null || !pluginOnChart(p.plugin)) continue;
      void walk(UiNodeDto n) {
        if (n.off != null) return;
        final layer = n.hints.where((h) => h.name == 'chart').firstOrNull;
        if (n.at case final at?
            when n.kind == UiKindDto.position &&
                layer != null &&
                pluginLayerList.any(
                  (l) =>
                      l.plugin == p.plugin && l.layer == layer.value && l.on_,
                )) {
          out.add(
            PluginPlaceDto(
              plugin: p.plugin,
              panel: p.panel,
              node: n.id,
              label: n.label ?? '',
              at: at,
            ),
          );
        }
        n.children.forEach(walk);
      }

      walk(tree);
    }
    return out;
  }

  @override
  List<PlaceButtonDto> pluginPlaceButtons() => placeButtonList;

  @override
  Future<void> pluginPressPlace(
    String plugin,
    String command,
    LatLonDto at,
    String? name,
  ) async {
    if (pressPlaceRefusal case final why?) {
      throw BridgeError(kind: BridgeErrorKind.invalidInput, message: why);
    }
    pressedPlaces.add((plugin, command, at, name));
  }

  @override
  Future<FieldHereDto?> fieldHere(
    String plugin,
    List<String> fieldIds,
    LatLonDto? boat,
    LatLonDto mid,
  ) async {
    fieldHereCalls.add((plugin, fieldIds, boat, mid));
    return fieldHereResult?.call(plugin, fieldIds);
  }

  /// The plugins whose drawing goes with their panel. [emitFieldsChanged]
  /// and the like are not needed after [setOpenPluginPanel]: it sends them.
  final panelPlugins = <String>{};

  /// Every call of [setOpenPluginPanel], in order.
  final openPanelCalls = <String?>[];

  /// What the next [setOpenPluginPanel] throws.
  Object? openPanelError;

  String? get openPluginPanel => openPanelCalls.lastOrNull;

  @override
  void setOpenPluginPanel(String? plugin) {
    final before = {for (final p in panelPlugins) p: pluginOnChart(p)};
    openPanelCalls.add(plugin);
    if (openPanelError case final e?) throw e;
    for (final p in panelPlugins) {
      if (pluginOnChart(p) != before[p]) _shownChanged(p);
    }
  }

  @override
  bool pluginOnChart(String plugin) => panelPlugins.contains(plugin)
      ? openPluginPanel == plugin
      : !hiddenPlugins.contains(plugin);

  @override
  bool pluginGoesWithPanel(String plugin) => panelPlugins.contains(plugin);

  @override
  bool pluginShown(String plugin) =>
      panelPlugins.contains(plugin) || !hiddenPlugins.contains(plugin);

  @override
  Future<void> setPluginShown(String plugin, bool on) async {
    on ? hiddenPlugins.remove(plugin) : hiddenPlugins.add(plugin);
    _shownChanged(plugin);
  }

  /// As the engine does: everything is read again.
  void _shownChanged(String plugin) {
    emitChartButtonsChanged();
    emitFieldsChanged();
    for (final l in pluginLayerList.where((l) => l.plugin == plugin)) {
      emitPluginEvent(
        PluginEventDto(
          kind: PluginEventKind.layerChanged,
          plugin: plugin,
          layer: l.layer,
          extensions: const [],
          names: const [],
        ),
      );
    }
  }

  @override
  List<GeoBoxDto> shownAreas(String plugin) => !pluginOnChart(plugin)
      ? const []
      : shownAreasByPlugin[plugin] ?? const [];

  /// Where each plugin's layers draw. A plugin with none here and no
  /// [shownAreasByPlugin] draws nothing.
  Map<String, List<GeoBoxDto>> drawnByPlugin = {};

  /// What [pluginInView] throws, when set.
  Object? pluginInViewError;

  /// Like the engine, for boxes that do not cross the date line.
  @override
  bool pluginInView(
    String plugin,
    double west,
    double south,
    double east,
    double north,
  ) {
    if (pluginInViewError case final e?) throw e;
    final drawn = [...?drawnByPlugin[plugin], ...shownAreas(plugin)];
    return drawn.isEmpty ||
        drawn.any(
          (b) =>
              b.south <= north &&
              b.north >= south &&
              const [
                -360,
                0,
                360,
              ].any((turn) => b.west + turn <= east && b.east + turn >= west),
        );
  }

  /// What [fieldGaps] gives for a time.
  List<FieldGapDto> Function(int timeMs) fieldGapsAt = (_) => const [];

  @override
  List<FieldGapDto> fieldGaps(double lat, double lon, int timeMs) => [
    for (final g in fieldGapsAt(timeMs))
      if (pluginOnChart(g.plugin)) g,
  ];

  void emitChartButtonsChanged() => emitPluginEvent(
    const PluginEventDto(
      kind: PluginEventKind.chartButtonsChanged,
      extensions: [],
      names: [],
    ),
  );

  /// Like the engine's list: the drafts without their points.
  @override
  List<DraftDto> drafts() => [
    for (final d in draftList) d.withPoints(const []),
  ];

  /// The ids [draftPoints] was asked for.
  final draftPointRequests = <String>[];

  /// While set, [draftPoints] waits for it (a slow engine).
  Completer<void>? draftPointsGate;

  @override
  Future<List<DraftPointDto>> draftPoints(String id) async {
    draftPointRequests.add(id);
    await draftPointsGate?.future;
    return [for (final d in draftList.where((d) => d.id == id)) ...d.points];
  }

  void _draftsChanged() => emitPluginEvent(
    const PluginEventDto(
      kind: PluginEventKind.draftsChanged,
      extensions: [],
      names: [],
    ),
  );

  @override
  Future<void> approveDraft(String id, Uint8List hash) async {
    if (hash.length != 32) {
      throw _plugErr(
        BridgeErrorKind.invalidInput,
        'a draft hash is 32 bytes, not ${hash.length}',
      );
    }
    final i = draftList.indexWhere((d) => d.id == id);
    if (i < 0) throw _plugErr(BridgeErrorKind.notFound, 'no such draft');
    if (!listEquals(draftList[i].hash, hash)) {
      throw _plugErr(
        BridgeErrorKind.invalidInput,
        'invalid input: draft changed',
      );
    }
    draftList = List.of(draftList)..removeAt(i);
    approvedDrafts.add(id);
    approvedHashes[id] = Uint8List.fromList(hash);
    _draftsChanged();
  }

  /// The drafts [savePressedDraft] saved and [undoSavedDraft] took back.
  final savedDrafts = <String>[];
  final undoneDrafts = <String>[];

  /// What the next [savePressedDraft] or [undoSavedDraft] throws.
  BridgeError? savePressedError;
  BridgeError? undoSavedError;

  /// The fake does not check the press's mark: the engine does.
  @override
  Future<void> savePressedDraft(String id) async {
    if (savePressedError case final e?) {
      _draftsChanged();
      throw e;
    }
    final i = draftList.indexWhere((d) => d.id == id);
    if (i < 0) throw _plugErr(BridgeErrorKind.notFound, 'no such draft');
    draftList = List.of(draftList)..removeAt(i);
    savedDrafts.add(id);
    _draftsChanged();
  }

  @override
  Future<void> undoSavedDraft(String id) async {
    if (undoSavedError case final e?) throw e;
    if (savedDrafts.lastOrNull != id || undoneDrafts.contains(id)) {
      throw _plugErr(BridgeErrorKind.notFound, 'no such draft');
    }
    undoneDrafts.add(id);
  }

  @override
  void dismissDraft(String id) {
    final i = draftList.indexWhere((d) => d.id == id);
    if (i < 0) throw _plugErr(BridgeErrorKind.notFound, 'no such draft');
    draftList = List.of(draftList)..removeAt(i);
    _draftsChanged();
  }

  @override
  Future<void> pluginFilePicked(int req, String? path) async =>
      pickedFiles.add((req, path));

  @override
  void pluginCancelJob(String id, int job) => cancelledJobs.add((id, job));

  /// What [pluginJobs] gives; set it with [emitPluginJobs].
  List<PluginJobDto> jobsOfPlugins = const [];

  /// Jobs taken away with [pluginDismissJob].
  final List<(String, int)> dismissedJobs = [];

  /// The jobs are now [now]; the app is told.
  void emitPluginJobs(List<PluginJobDto> now) {
    jobsOfPlugins = List.unmodifiable(now);
    emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.jobsChanged,
        extensions: [],
        names: [],
      ),
    );
  }

  /// A forecast came, went or changed; the app is told.
  void emitFieldsChanged() => emitPluginEvent(
    const PluginEventDto(
      kind: PluginEventKind.fieldsChanged,
      extensions: [],
      names: [],
    ),
  );

  @override
  List<PluginJobDto> pluginJobs() => jobsOfPlugins;

  @override
  void pluginDismissJob(String id, int job) {
    dismissedJobs.add((id, job));
    emitPluginJobs([
      for (final j in jobsOfPlugins)
        if (j.plugin != id || j.job != job) j,
    ]);
  }

  @override
  void setForeground(bool fg) => foreground = fg;
}

/// One installed plugin of [FakeEngineApi].
/// A feature of a time-based layer in the fake: a label (what a test sees
/// drawn) and the time it shows, in UTC milliseconds, both ends included.
class FakeTimedFeature {
  const FakeTimedFeature(this.label, this.fromMs, this.toMs);
  final String label;
  final int fromMs;
  final int toMs;
}

class _FakePlugin {
  _FakePlugin({
    required this.id,
    required this.name,
    required this.icon,
    required this.version,
    required this.author,
    required this.licence,
    required this.signed,
    required this.keyFingerprint,
    required this.state,
    required this.permissions,
    required this.memoryBytes,
    required this.storageBytes,
  });

  final String id;
  final String name;
  final String? icon;
  final String version;
  final String author;
  final String licence;
  final bool signed;
  final String? keyFingerprint;
  PluginStateDto state;
  String? stateReason;
  bool noticesMuted = false;

  /// Permission to (reason, granted).
  final Map<PermissionDto, (String, bool)> permissions;
  final int memoryBytes;
  final int storageBytes;

  PluginInfoDto dto() => PluginInfoDto(
    id: id,
    name: name,
    icon: icon,
    version: version,
    author: author,
    licence: licence,
    signed: signed,
    keyFingerprint: keyFingerprint,
    state: state,
    stateReason: stateReason,
    permissions: [
      for (final e in permissions.entries)
        PluginPermissionDto(
          permission: e.key,
          reason: e.value.$1,
          granted: e.value.$2,
        ),
    ],
    memoryBytes: 0,
    storageUsedBytes: 0,
    storageBytes: storageBytes,
    builtIn: false,
    host: PluginHostDto.gpl,
    noticesMuted: noticesMuted,
  );
}

/// A [ViewCoverageDto] of [kind], with the rest empty unless given.
ViewCoverageDto coverageOf(
  ViewCoverageKind kind, {
  int zoom = 0,
  ChartFolderDto? folder,
  double south = 0,
  double west = 0,
  double north = 0,
  double east = 0,
  List<ChartFolderDto> offFolders = const [],
}) => ViewCoverageDto(
  kind: kind,
  zoom: zoom,
  folder: folder,
  south: south,
  west: west,
  north: north,
  east: east,
  offFolders: offFolders,
);

// SPDX-License-Identifier: GPL-3.0-or-later

/// The weather plugin's panel, played in Dart. Follows the clickable HTML
/// prototype (docs/superpowers/specs/2026-12-28-weather-panel-prototype.html,
/// weather part C): get a forecast, saved forecasts, and the problem cases.
library;

import 'dart:math' as math;

import 'package:dhruva/engine/engine_api.dart';

import 'plugin_sim.dart';

class _Model {
  const _Model(
    this.id,
    this.group,
    this.name,
    this.res,
    this.days,
    this.lic,
    this.bosun,
    this.mbDay,
  );
  final String id, group, name, res, lic;
  final int days;
  final bool bosun;
  final double mbDay;
}

const _models = [
  _Model(
    'ecmwf0p25',
    'Wind',
    'ECMWF IFS 0.25°',
    '0.25°',
    15,
    'ECMWF IFS, CC BY 4.0',
    true,
    0.9,
  ),
  _Model('gfs', 'Wind', 'GFS 0.25° (NOAA)', '0.25°', 16, 'NOAA', false, 2.2),
  _Model(
    'icon0p25',
    'Wind',
    'DWD ICON 0.25°',
    '0.25°',
    7,
    'DWD ICON, CC BY 4.0',
    true,
    0.9,
  ),
  _Model(
    'icon0p125',
    'Wind',
    'DWD ICON 0.125° (Europe)',
    '0.125°',
    5,
    'DWD ICON, CC BY 4.0',
    true,
    3.4,
  ),
  _Model(
    'aifs',
    'Wind',
    'ECMWF AIFS 0.25°',
    '0.25°',
    15,
    'ECMWF, CC BY 4.0',
    true,
    0.8,
  ),
  _Model(
    'arpege',
    'Wind',
    'Météo-France ARPEGE 0.25°',
    '0.25°',
    4,
    'Météo-France, Licence Ouverte 2.0',
    true,
    0.9,
  ),
  _Model(
    'gdps',
    'Wind',
    'ECCC GDPS 0.15°',
    '0.15°',
    10,
    'Environment and Climate Change Canada end-use licence',
    true,
    2.4,
  ),
  _Model(
    'ecmwf0p1',
    'Wind',
    'ECMWF IFS 0.1°',
    '0.1°',
    10,
    'ECMWF IFS, CC BY 4.0',
    true,
    5.6,
  ),
  _Model(
    'smoc',
    'Currents',
    'Copernicus SMOC 1/12° (with tides)',
    '1/12°',
    10,
    'E.U. Copernicus Marine Service',
    true,
    4.1,
  ),
  _Model(
    'rtofs0p25',
    'Currents',
    'NOAA RTOFS 0.25°',
    '0.25°',
    8,
    'NOAA',
    true,
    0.8,
  ),
  _Model(
    'rtofs0p1',
    'Currents',
    'NOAA RTOFS 0.1°',
    '0.1°',
    8,
    'NOAA',
    true,
    4.8,
  ),
];

/// How the server answers a download (the HTML's "Server answer").
enum ServerAnswer {
  works('works'),
  tooLarge('grib.bosun.io: 400 "area too large"'),
  down('grib.bosun.io: no answer'),
  outdated('grib.bosun.io: model outdated'),
  slowDown('NOAA: 429 too many requests'),
  noRoom('storage full');

  const ServerAnswer(this.label);
  final String label;
}

/// Which file "Open GRIB file…" opens.
enum GribFile {
  good('good file'),
  mixed('file with bad messages');

  const GribFile(this.label);
  final String label;
}

class _Saved {
  _Saved(
    this.id,
    this.title,
    this.run,
    this.age,
    this.mb,
    this.area,
    this.shown,
  );
  final String id, title, run, age, area;
  final double mb;
  bool shown;
}

enum _Phase { idle, confirm, running }

class WeatherSim extends SimPlugin {
  WeatherSim({required this.boat, bool routeActive = true}) {
    reset(routeActive: routeActive);
  }

  final LatLonDto boat;

  @override
  String get id => 'org.dhruvanav.weather';
  @override
  String get name => 'Weather';
  @override
  List<String> get hosts => const ['grib.bosun.io', 'nomads.ncep.noaa.gov'];

  ServerAnswer server = ServerAnswer.works;
  GribFile file = GribFile.good;
  bool routeActive = true;

  late String _model;
  late int _days;
  late bool _more;
  late int _step;
  late Map<String, bool> _get;
  GeoBoxDto? _area;
  late bool _areaFromRoute;
  late _Phase _phase;
  UiNodeDto? Function()? _msg;
  late double _progress;
  late double _stoppedAt;
  String? _delAsk;
  late List<_Saved> _saved;
  int _job = 0;
  int _seq = 0;

  GeoBoxDto get _routeBox => GeoBoxDto(
    south: boat.lat - 0.6,
    west: boat.lon - 1.4,
    north: boat.lat + 0.9,
    east: boat.lon + 1.8,
  );

  /// Start again, with or without an active route.
  void reset({required bool routeActive}) {
    dispose();
    this.routeActive = routeActive;
    _model = 'gfs';
    _days = 3;
    _more = false;
    _step = 3;
    _get = {'gust': true, 'pressure': true, 'waves': true, 'rain': true};
    _area = routeActive ? _routeBox : null;
    _areaFromRoute = routeActive;
    _phase = _Phase.idle;
    _msg = null;
    _progress = 0;
    _stoppedAt = 0;
    _delAsk = null;
    _saved = [
      _Saved(
        'd1',
        'GFS 0.25° (NOAA)',
        '06Z',
        '3 h ago',
        8.4,
        'Around route',
        true,
      ),
      _Saved(
        'd2',
        'ECMWF IFS 0.25°',
        '00Z',
        '3 days ago',
        41.0,
        'Solent',
        false,
      ),
    ];
    changed();
  }

  _Model get _m => _models.firstWhere((x) => x.id == _model);
  bool get _busy => _phase == _Phase.running;
  String get _server => _m.bosun ? 'grib.bosun.io' : 'NOAA';
  double get _used => _saved.fold(0, (a, d) => a + d.mb);
  int get _steps => (_days * 24 / _step).round() + 1;

  double get _sizeMb {
    var mb = _m.mbDay * _days;
    if (!_m.bosun) {
      final parts = 1 + _get.values.where((v) => v).length;
      mb = mb * parts / 5 * (3 / _step);
    }
    return math.max(0.3, (mb * 10).round() / 10);
  }

  String _mbText(double mb) =>
      mb == mb.roundToDouble() ? '${mb.round()}' : mb.toStringAsFixed(1);

  @override
  UiNodeDto build() {
    final m = _m;
    final mb = _mbText(_sizeMb);
    return column([
      section('get', 'Get a forecast', [
        areaField(
          'area',
          _areaFromRoute && _area != null
              ? 'Area (around the active route)'
              : 'Area',
          _area,
        ),
        if (_area == null)
          caption('areaHint', 'Not set. Draw the area you will sail in.'),
        choice('model', 'Model', [
          for (final x in _models)
            x.group == 'Currents' ? '${x.name}, currents' : x.name,
        ], _models.indexOf(m)),
        caption(
          'modelCap',
          '${m.res}, up to ${m.days} days. ${m.lic}'
              '${m.bosun ? '. Via grib.bosun.io, community server, best effort.' : '.'}',
        ),
        slider('days', 'Length, days', _days.toDouble(), 1, m.days.toDouble()),
        if (!m.bosun) toggle('more', 'More choices', _more),
        if (!m.bosun && _more) ...[
          choice('step', 'Step', [
            'Every 1 h',
            'Every 3 h',
            'Every 6 h',
          ], [1, 3, 6].indexOf(_step)),
          caption('getCap', 'What to get. Wind always comes.'),
          toggle('gust', 'Gusts', _get['gust']!),
          toggle('pressure', 'Pressure', _get['pressure']!),
          toggle('waves', 'Waves', _get['waves']!),
          toggle('rain', 'Rain', _get['rain']!),
        ],
        heading('size', 'About $mb MB'),
        caption('privacy', '$_server will see the area you ask for.'),
        ..._action(mb),
      ]),
      section('savedSec', 'Saved forecasts', _savedNodes()),
    ]);
  }

  List<UiNodeDto?> _action(String mb) {
    switch (_phase) {
      case _Phase.confirm:
        return [
          status(
            'confirm',
            'This download is about $mb MB. Download anyway?',
            warn: true,
          ),
          row('confirmRow', [
            button('downloadBig', 'Download $mb MB', ButtonStyleDto.primary),
            button('notNow', 'Not now'),
          ]),
        ];
      case _Phase.running:
        final t = _m.bosun
            ? 'grib.bosun.io: ${(_progress * _sizeMb).toStringAsFixed(1)} of about $mb MB'
            : 'NOAA: ${(_progress * _steps).round()} of $_steps steps';
        return [progress('progress', t, _progress, _job)];
      case _Phase.idle:
        return [
          _msg?.call(),
          row('actions', [
            button('download', 'Download', ButtonStyleDto.primary),
            button('open', 'Open GRIB file…'),
          ]),
        ];
    }
  }

  List<UiNodeDto?> _savedNodes() {
    final out = <UiNodeDto?>[];
    if (_used > 200) {
      final old = _saved.where((d) => !d.shown).toList()
        ..sort((a, b) => b.mb.compareTo(a.mb));
      if (old.isNotEmpty) {
        final o = old.first;
        out.addAll([
          status(
            'over',
            'Saved forecasts use ${_used.round()} MB, over your 200 MB. '
                'Delete the oldest (${o.title}, run ${o.run}, ${o.age}, '
                '${_mbText(o.mb)} MB)?',
            warn: true,
          ),
          button('delOld:${o.id}', 'Delete it', ButtonStyleDto.danger),
        ]);
      }
    }
    if (_saved.isEmpty) {
      out.add(
        caption('none', 'None yet. Download a forecast or open a GRIB file.'),
      );
    }
    for (final d in _saved) {
      out.add(divider('div:${d.id}'));
      out.add(text('t:${d.id}', d.title));
      out.add(
        caption(
          'c:${d.id}',
          'run ${d.run}, ${d.age} · ${d.area} · ${_mbText(d.mb)} MB'
              '${d.shown ? ' · on the chart' : ''}',
        ),
      );
      if (_delAsk == d.id) {
        out.add(text('ask:${d.id}', 'Delete this forecast?'));
        out.add(
          row('askRow:${d.id}', [
            button('del:${d.id}', 'Delete', ButtonStyleDto.danger),
            button('keep:${d.id}', 'Keep'),
          ]),
        );
      } else {
        out.add(button('delAsk:${d.id}', 'Delete'));
      }
    }
    out.add(
      caption(
        'used',
        '${_used.round()} of 200 MB used. Change the limit in the plugin\'s settings.',
      ),
    );
    return out;
  }

  @override
  void act(String node, UiActionDto a) {
    // The plugin answers one thing at a time: while a download runs, only
    // Cancel (on the progress) does anything.
    if (_busy) return;
    final parts = node.split(':');
    switch (parts.first) {
      case 'area':
        _area = a.area;
        _areaFromRoute = false;
      case 'model':
        _model = _models[a.index ?? 0].id;
        _days = math.min(_days, _m.days);
        _msg = null;
      case 'days':
        _days = (a.number ?? _days).round().clamp(1, _m.days);
      case 'more':
        _more = a.on_ ?? false;
      case 'step':
        _step = [1, 3, 6][a.index ?? 1];
      case 'gust' || 'pressure' || 'waves' || 'rain':
        _get[node] = a.on_ ?? false;
      case 'download':
        if (_area == null) {
          _msg = () => status('msg', 'Draw an area first.', warn: true);
        } else if (_sizeMb > 10) {
          _phase = _Phase.confirm;
          _msg = null;
        } else {
          _start();
          return;
        }
      case 'downloadBig':
        _start();
        return;
      case 'notNow':
        _phase = _Phase.idle;
      case 'resume':
        _start();
        return;
      case 'gfs':
        _model = 'gfs';
        _msg = null;
      case 'open':
        _openFile();
      case 'delAsk':
        _delAsk = parts[1];
      case 'keep':
        _delAsk = null;
      case 'del' || 'delOld':
        _delete(parts[1]);
    }
    changed();
  }

  void _start() {
    _msg = null;
    _phase = _Phase.running;
    _progress = _stoppedAt;
    _job++;
    changed();
    final m = _m;
    every(const Duration(milliseconds: 250), (t) {
      _progress = math.min(1, _progress + (m.bosun ? 0.12 : 0.05));
      final s = server;
      if (m.bosun &&
          [
            ServerAnswer.tooLarge,
            ServerAnswer.down,
            ServerAnswer.outdated,
          ].contains(s) &&
          _progress > 0.1) {
        t.cancel();
        return _fail(s);
      }
      if (!m.bosun && s == ServerAnswer.slowDown && _progress > 0.3) {
        t.cancel();
        return _fail(s);
      }
      if (s == ServerAnswer.noRoom && _progress > 0.6) {
        t.cancel();
        return _fail(s);
      }
      if (_progress >= 1) {
        t.cancel();
        return _done();
      }
      changed();
    });
  }

  @override
  void cancel(int job) {
    if (job != _job || !_busy) return;
    dispose(); // stops the download's timer
    _phase = _Phase.idle;
    const kept = 'The forecast already on the chart stays.';
    if (!_m.bosun) {
      _stoppedAt = _progress;
      final steps = _steps;
      final keptSteps = (_stoppedAt * steps).round();
      _msg = () => column([
        status('msg', 'Stopped. $keptSteps of $steps steps kept. $kept'),
        button('resume', 'Resume', ButtonStyleDto.primary),
      ]);
    } else {
      _stoppedAt = 0;
      _msg = () => status('msg', 'Stopped. $kept');
    }
    changed();
  }

  void _fail(ServerAnswer kind) {
    _phase = _Phase.idle;
    const kept = 'The forecast already on the chart stays.';
    final currents = _m.group == 'Currents';
    final gfs = button(
      'gfs',
      'Get GFS from NOAA instead',
      ButtonStyleDto.primary,
    );
    final pct = (_progress * 100).round();
    _msg = switch (kind) {
      ServerAnswer.tooLarge => () => column([
        status(
          'msg',
          'grib.bosun.io said: "requested area is too large". $kept',
          warn: true,
        ),
        gfs,
      ]),
      ServerAnswer.down => () => column([
        status(
          'msg',
          'grib.bosun.io did not answer. $kept'
              '${currents ? ' Currents have no other source yet.' : ''}',
          warn: true,
        ),
        if (!currents) gfs,
      ]),
      ServerAnswer.outdated => () => column([
        status(
          'msg',
          'grib.bosun.io says this model is out of date. $kept',
          warn: true,
        ),
        gfs,
      ]),
      ServerAnswer.slowDown => () => status(
        'msg',
        'NOAA asked us to slow down (429). Download stopped; try again '
            'later. $pct% kept. $kept',
        warn: true,
      ),
      ServerAnswer.noRoom => () => status(
        'msg',
        'No room left for forecasts. Delete a saved forecast below, then '
            'try again. $kept',
        warn: true,
      ),
      ServerAnswer.works => null,
    };
    _stoppedAt = kind == ServerAnswer.slowDown && !_m.bosun ? _progress : 0;
    changed();
  }

  void _done() {
    final m = _m;
    _phase = _Phase.idle;
    _stoppedAt = 0;
    for (final d in _saved) {
      if (d.title == m.name) d.shown = false;
    }
    final run = m.bosun ? '00Z' : '12Z';
    _saved.insert(
      0,
      _Saved(
        'n${_seq++}',
        m.name,
        run,
        'just now',
        _sizeMb,
        _areaFromRoute ? 'Around route' : 'Drawn area',
        true,
      ),
    );
    _msg = () => status(
      'msg',
      'Done. ${m.name}, run $run, is on the chart. Use the time bar to step '
          'through it.',
    );
    changed();
  }

  void _openFile() {
    final good = file == GribFile.good;
    _saved.insert(
      0,
      _Saved(
        'f${_seq++}',
        good ? 'saildocs-gfs.grb' : 'club-forecast.grb2',
        '18Z',
        'just now',
        1.2,
        'From the file',
        true,
      ),
    );
    _msg = good
        ? () => status(
            'msg',
            'Opened saildocs-gfs.grb: wind, pressure, rain. It is on the chart.',
          )
        : () => status(
            'msg',
            'Opened club-forecast.grb2: wind and pressure are on the chart. '
                'In the file, not shown yet: air temperature, humidity. Could '
                'not read 2 messages: no. 14 (PNG packing, not supported), '
                'no. 15 (damaged).',
            warn: true,
          );
  }

  void _delete(String id) {
    _saved.removeWhere((d) => d.id == id);
    if (_saved.isNotEmpty && !_saved.any((d) => d.shown)) {
      _saved.first.shown = true;
    }
    _delAsk = null;
  }
}

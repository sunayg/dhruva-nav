// SPDX-License-Identifier: GPL-3.0-or-later

/// The weather routing plugin's panel, played in Dart. Follows the HTML
/// prototype (docs/superpowers/specs/2026-12-28-routing-panel-mocks.html,
/// routing part B): plan, run, result, Save as route (a draft), and the
/// problem cases.
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:dhruva/engine/engine_api.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show PlatformInt64Util;

import 'plugin_sim.dart';

/// The HTML's "Case" bar.
enum RouteCase {
  normal('Normal'),
  unknownDepth('Unknown depth'),
  forecastEnds('Forecast ends'),
  blocked('No way through'),
  noBoat('No boat yet'),
  noForecast('No forecast here'),
  leftApp('Left the app');

  const RouteCase(this.label);
  final String label;
}

enum _Phase { plan, run, done }

enum _How { ok, ended, cancelled, blocked, background }

class RoutingSim extends SimPlugin {
  RoutingSim({required this.boat}) {
    reset();
  }

  final LatLonDto boat;

  @override
  String get id => 'org.dhruvanav.routing';
  @override
  String get name => 'Weather routing';
  @override
  List<PermissionDto> get permissions => const [
    PermissionDto.position,
    PermissionDto.propose,
    PermissionDto.fieldsRead,
    PermissionDto.chartQuery,
    PermissionDto.files,
  ];

  RouteCase kase = RouteCase.normal;

  /// How long a run takes (the HTML's "Run takes").
  Duration runTakes = const Duration(seconds: 25);

  late _Phase _phase;
  LatLonDto? _to;
  late List<String> _stops;
  int? _leaveMs;
  late bool _boatAdded;
  _How? _how;
  late bool _drafted;
  DateTime? _t0;
  int _job = 0;
  UiNodeDto? _note;

  LatLonDto get _harbour =>
      LatLonDto(lat: boat.lat + 0.478, lon: boat.lon + 0.66);

  void reset() {
    dispose();
    _phase = _Phase.plan;
    _to = null;
    _stops = [];
    _leaveMs = null;
    _boatAdded = false;
    _how = null;
    _drafted = false;
    _note = null;
    changed();
  }

  bool get _noBoat => kase == RouteCase.noBoat && !_boatAdded;
  bool get _noWx => kase == RouteCase.noForecast;

  double get _el =>
      _t0 == null ? 0 : DateTime.now().difference(_t0!).inMilliseconds / 1000;
  double get _speed => runTakes.inMilliseconds / 1000;

  (String, double?) get _stage {
    final t = _el;
    if (t < 1.2) return ('Loading weather…', null);
    if (t < 2.6) return ('Checking charts…', null);
    return ('Building isochrones', math.min(1, (t - 2.6) / (_speed - 2.6)));
  }

  static String _hm(int min) =>
      '${(min ~/ 60).toString().padLeft(2, '0')}:'
      '${(min % 60).toString().padLeft(2, '0')}';
  String get _when =>
      'Wed ${_hm(6 * 60 + ((_stage.$2 ?? 0) * 7.5 * 60).round())}';
  int get _nmLeft => math.max(0, (38 * (1 - (_stage.$2 ?? 0))).round());
  String get _left {
    if (_speed <= 10 || _el < 4) return '';
    final left = math.max(0, _speed - _el);
    return left > 60
        ? 'about ${(left / 60).round()} min left'
        : left > 15
        ? 'about ${(left / 5).round() * 5} s left'
        : 'nearly done';
  }

  String _toText(LatLonDto to) {
    const r = 3440.065;
    final p1 = boat.lat * math.pi / 180, p2 = to.lat * math.pi / 180;
    final dl = (to.lon - boat.lon) * math.pi / 180;
    final d =
        r *
        math.acos(
          (math.sin(p1) * math.sin(p2) +
                  math.cos(p1) * math.cos(p2) * math.cos(dl))
              .clamp(-1.0, 1.0),
        );
    final b =
        (math.atan2(
                  math.sin(dl) * math.cos(p2),
                  math.cos(p1) * math.sin(p2) -
                      math.sin(p1) * math.cos(p2) * math.cos(dl),
                ) *
                180 /
                math.pi +
            360) %
        360;
    final named = to == _harbour ? 'Harbour Bay · ' : '';
    return '$named${d.round()} nm, bearing ${b.round().toString().padLeft(3, '0')}°';
  }

  @override
  UiNodeDto build() => switch (_phase) {
    _Phase.plan => _plan(),
    _Phase.run => _run(),
    _Phase.done => _done(),
  };

  UiNodeDto _plan() {
    final to = _to;
    final why = to == null
        ? 'Choose where to go'
        : _noBoat
        ? 'Add your boat first'
        : _noWx
        ? 'No wind forecast covers this area'
        : null;
    return column([
      positionField('from', 'From (the boat)', boat),
      positionField('to', 'To', to),
      if (to != null) caption('toCap', _toText(to)),
      for (final (i, s) in _stops.indexed)
        row('stop$i', [text('stopT$i', s), button('rm:$i', 'Remove')]),
      button('addStop', 'Add stop or via'),
      dateTimeField(
        'leave',
        'Leave',
        _leaveMs ?? DateTime.now().millisecondsSinceEpoch,
      ),
      if (_noBoat)
        fileField(
          'boat',
          'Boat: add a polar file, from your sailmaker or designer',
          null,
        )
      else
        fileField('boat', 'Boat', 'Cruiser 35 (polar file)'),
      if (_noWx)
        status(
          'wx',
          'Wind: no forecast here. Get one in Weather first.',
          warn: true,
        )
      else
        facts('wx', [
          ('Wind', 'GFS 0.25°'),
          ('Run', '06Z, 3 h old'),
          ('Until', 'Sat 18:00'),
        ]),
      button('compute', 'Compute', ButtonStyleDto.primary),
      if (why != null) caption('why', why),
      _note,
      button('settings', 'Route settings'),
    ]);
  }

  UiNodeDto _run() {
    final (s, f) = _stage;
    final lt = _left;
    final sub = f == null
        ? s
        : '$s · $_when · $_nmLeft nm to go${lt.isEmpty ? '' : ' · $lt'}';
    return column([
      heading('stage', 'Routing…'),
      progress('progress', sub, f, _job),
      caption(
        'hint',
        'You can keep using the chart. Close this panel; the run goes on.',
      ),
    ]);
  }

  UiNodeDto _done() {
    final how = _how!;
    final unknown = kase == RouteCase.unknownDepth;
    switch (how) {
      case _How.cancelled:
        return column([
          heading('h', 'Cancelled'),
          caption(
            'sub',
            'The isochrones so far stay on the chart until you clear them.',
          ),
          row('btns', [
            button('again', 'Compute again', ButtonStyleDto.primary),
            button('clear', 'Clear'),
          ]),
        ]);
      case _How.background:
        return column([
          status(
            'bg',
            'Routing stopped: Dhruva was in the background. Android pauses '
                'it about 10 s after you switch apps. Run again and keep '
                'Dhruva open.',
            warn: true,
          ),
          row('btns', [
            button('again', 'Run again', ButtonStyleDto.primary),
            button('clear', 'Clear'),
          ]),
        ]);
      case _How.blocked:
        return column([
          status(
            'blocked',
            'No way through. Land or water shallower than 3.0 m blocks every '
                'heading past the island. Try a smaller safety depth or '
                'clearance in Route settings, or another destination.',
            warn: true,
          ),
          row('btns', [
            button('edit', 'Change the route', ButtonStyleDto.primary),
            button('clear', 'Clear'),
          ]),
        ]);
      case _How.ok || _How.ended:
        final ended = how == _How.ended;
        final leave = _leaveMs == null ? 'now' : 'Wed 06:00';
        return column([
          heading(
            'big',
            ended ? 'Forecast ends Wed 12:00' : 'Arrive Wed 13:28',
          ),
          if (ended)
            facts('facts', [('Reached', '31 of 38 nm'), ('Left', 'Wed 06:00')])
          else
            facts('facts', [
              ('Time', '7 h 28 min'),
              ('Distance', '38.6 nm'),
              ('Average', '5.2 kn'),
              ('Leave', leave),
            ]),
          if (ended)
            status(
              'ends',
              'The wind forecast ends before arrival. The route stops where '
                  'the forecast stops. Load a longer forecast to route all '
                  'the way.',
              warn: true,
            ),
          if (unknown)
            status(
              'unknown',
              '6.1 nm with unknown depth (dashed). Only the world map covers '
                  'that water: check it on a proper chart before you go.',
              warn: true,
            ),
          row('btns', [
            button(
              'save',
              _drafted ? 'Sent to drafts' : 'Save as route',
              ButtonStyleDto.primary,
            ),
            button('edit', 'Change'),
          ]),
          if (_drafted)
            status(
              'sent',
              'Sent to drafts: approve it there to keep it. Nothing is '
                  'activated.',
            ),
          section('legs', 'Legs and weather', [
            table(
              'legsT',
              ['Time', 'Wind', 'TWA', 'Speed', 'Depth'],
              [
                ['06:00', '14 kn SW', '95°', '6.1 kn', 'ok'],
                ['08:00', '16 kn SW', '110°', '6.4 kn', 'ok'],
                [
                  '10:00',
                  '12 kn WSW',
                  '140°',
                  '4.8 kn',
                  unknown ? 'unknown' : 'ok',
                ],
                ['12:00', '9 kn W', '150°', '3.9 kn', 'ok'],
              ],
            ),
          ]),
          button('clear', 'Clear from chart'),
        ]);
    }
  }

  @override
  void act(String node, UiActionDto a) {
    if (_phase == _Phase.run) return;
    final parts = node.split(':');
    _note = null;
    switch (parts.first) {
      case 'to':
        // The chart's centre; a tap on Harbour Bay names it.
        _to = a.at == null ? _harbour : _near(a.at!, _harbour) ?? a.at;
      case 'from':
        _note = status(
          'note',
          'The route starts at the boat. A mark or a point on the chart '
              'would go here.',
        );
      case 'addStop':
        _stops.add(
          _stops.isEmpty
              ? 'Stop: Cowes, 12 h'
              : 'Via: Nab Tower, leave to port, 0.5 nm',
        );
      case 'rm':
        _stops.removeAt(int.parse(parts[1]));
      case 'leave':
        _leaveMs = a.utcMs?.toInt();
      case 'boat':
        // The file picker; the polar file is kept in the plugin.
        _boatAdded = true;
      case 'compute':
        if (_to == null || _noBoat || _noWx) {
          _note = status(
            'note',
            _to == null
                ? 'Choose where to go first.'
                : _noBoat
                ? 'Add your boat first.'
                : 'No wind forecast covers this area. Get one in Weather.',
            warn: true,
          );
        } else {
          _start();
          return;
        }
      case 'again':
        _start();
        return;
      case 'edit':
        _phase = _Phase.plan;
      case 'clear':
        reset();
        return;
      case 'save':
        if (!_drafted) _propose();
        _drafted = true;
      case 'settings':
        _note = status(
          'note',
          'Route settings (headings, penalties, depth, clearance) are on '
              'the plugin\'s settings page: Menu, Plugins, Weather routing.',
        );
    }
    changed();
  }

  static LatLonDto? _near(LatLonDto a, LatLonDto b) =>
      (a.lat - b.lat).abs() < 0.2 && (a.lon - b.lon).abs() < 0.3 ? b : null;

  void _start() {
    _phase = _Phase.run;
    _t0 = DateTime.now();
    _job++;
    _drafted = false;
    changed();
    every(const Duration(milliseconds: 250), (t) {
      if (kase == RouteCase.leftApp && _el > _speed * 0.45) {
        t.cancel();
        return _finish(_How.background);
      }
      final f = _stage.$2;
      if (f != null) {
        final stopAt = switch (kase) {
          RouteCase.blocked => 0.55,
          RouteCase.forecastEnds => 0.8,
          _ => 1.0,
        };
        if (f >= stopAt) {
          t.cancel();
          return _finish(switch (kase) {
            RouteCase.blocked => _How.blocked,
            RouteCase.forecastEnds => _How.ended,
            _ => _How.ok,
          });
        }
      }
      changed();
    });
  }

  @override
  void cancel(int job) {
    if (job != _job || _phase != _Phase.run) return;
    dispose();
    _finish(_How.cancelled);
  }

  void _finish(_How how) {
    _phase = _Phase.done;
    _how = how;
    changed();
  }

  void _propose() {
    final to = _to ?? _harbour;
    LatLonDto at(double f, double bend) => LatLonDto(
      lat: boat.lat + (to.lat - boat.lat) * f + bend,
      lon: boat.lon + (to.lon - boat.lon) * f - bend,
    );
    final pts = [
      ('Start', at(0, 0)),
      ('WR1', at(0.3, 0.05)),
      ('WR2', at(0.55, 0.08)),
      ('WR3', at(0.8, 0.03)),
      ('Harbour Bay', at(1, 0)),
    ];
    final now = DateTime.now().millisecondsSinceEpoch;
    api.propose(
      DraftDto(
        id: 'wr-$now',
        plugin: id,
        sourceName: name,
        kind: DraftKindDto.route,
        name: 'Weather route to Harbour Bay',
        points: [
          for (final (i, (n, p)) in pts.indexed)
            DraftPointDto(
              name: n,
              at: p,
              etaMs: PlatformInt64Util.from(now + i * 110 * 60000),
            ),
        ],
        pointCount: pts.length,
        summary: '38.6 nm, arrive Wed 13:28',
        note: kase == RouteCase.unknownDepth
            ? '6.1 nm with unknown depth'
            : null,
        createdMs: PlatformInt64Util.from(now),
        hash: Uint8List(32),
      ),
    );
  }
}

// SPDX-License-Identifier: GPL-3.0-or-later

/// Which colours the app shows: the choice, the files that keep it and the
/// questions to the engine. The engine decides ([EngineApi.coloursNow]);
/// this only asks, keeps the answer and shows it. Colours are not a safety
/// function: no alarm or route logic reads them.
library;

import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';

import '../engine/engine_api.dart';
import 'colour_mode_store.dart';

/// Said once on the chart, at the first automatic change after an update.
const coloursFollowSunText = 'Colours now follow the sun';

/// How long after an engine error the colours are asked for again.
const coloursRetry = Duration(minutes: 1);

/// What is kept of the colours across launches.
@immutable
class ColoursState {
  const ColoursState({
    this.auto = true,
    this.mode = ColourModeDto.day,
    this.hand,
    this.place,
    this.message = false,
  });

  final bool auto;

  /// The colours on screen.
  final ColourModeDto mode;

  /// The colour picked by hand, while it holds (Auto on only).
  final HandColourDto? hand;

  /// Where the sun was last worked out for.
  final LatLonDto? place;

  /// [coloursFollowSunText] is still to be said.
  final bool message;
}

/// Keeps a [ColoursState].
abstract class ColoursStore {
  /// The state as loaded, or as last saved.
  ColoursState get state;

  /// Write what changed. Never throws.
  Future<void> save(ColoursState state);
}

/// Auto off: the colours last [initial], and only the mode is saved.
class ModeColoursStore implements ColoursStore {
  ModeColoursStore(ColourModeDto initial, [this.modeStore])
    : state = ColoursState(auto: false, mode: initial);

  final ColourModeStore? modeStore;

  @override
  ColoursState state;

  @override
  Future<void> save(ColoursState state) async {
    final changed = state.mode != this.state.mode;
    this.state = state;
    if (!changed) return;
    try {
      await modeStore?.save(state.mode);
    } catch (e) {
      debugPrint('Colour mode not saved: $e');
    }
  }
}

/// Small files in the app's data folder. `colour_mode` holds the colours
/// shown, as before, so an older Dhruva still opens in them.
class FileColoursStore implements ColoursStore {
  FileColoursStore._(this.dir, this.state, this._onDisk);

  final Directory dir;

  @override
  ColoursState state;

  /// What each file holds, so only a change is written.
  final Map<String, String> _onDisk;

  /// Writes go one after another.
  Future<void> _writing = Future.value();

  // `colour_auto` before `colour_mode`: a saved mode without it is taken
  // for an older Dhruva's.
  static const _names = [
    'colour_hand',
    'colour_place',
    'colour_note',
    'colour_auto',
    'colour_mode',
  ];

  /// Never throws: a file that cannot be read or makes no sense counts as
  /// its default.
  static Future<FileColoursStore> load(Directory dir) async {
    final files = <String, String>{};
    for (final name in _names) {
      try {
        final file = File('${dir.path}/$name');
        if (await file.exists()) {
          files[name] = (await file.readAsString()).trim();
        }
      } catch (e) {
        debugPrint('$name not read: $e');
      }
    }
    final mode = _mode(files['colour_mode']);
    // A saved mode but no Auto file: an update from an older Dhruva. The
    // saved mode counts as one picked by hand.
    final update = !files.containsKey('colour_auto') && mode != null;
    final auto = files['colour_auto'] != 'off';
    return FileColoursStore._(
      dir,
      ColoursState(
        auto: auto,
        mode: mode ?? ColourModeDto.day,
        hand: update
            ? HandColourDto(mode: mode)
            : auto
            ? _hand(files['colour_hand'])
            : null,
        place: _place(files['colour_place']),
        message: update || files['colour_note'] == 'pending',
      ),
      files,
    );
  }

  static ColourModeDto? _mode(String? name) {
    for (final m in ColourModeDto.values) {
      if (m.name == name) return m;
    }
    return null;
  }

  /// `night`, or `night <end in ms>`.
  static HandColourDto? _hand(String? text) {
    final parts = (text ?? '').split(' ');
    final mode = _mode(parts.first);
    if (mode == null || parts.length > 2) return null;
    if (parts.length == 1) return HandColourDto(mode: mode);
    final ends = int.tryParse(parts[1]);
    return ends == null ? null : HandColourDto(mode: mode, endsMs: ends);
  }

  /// `lat lon`.
  static LatLonDto? _place(String? text) {
    final parts = (text ?? '').split(' ');
    if (parts.length != 2) return null;
    final lat = double.tryParse(parts[0]);
    final lon = double.tryParse(parts[1]);
    if (lat == null || lon == null || !lat.isFinite || !lon.isFinite) {
      return null;
    }
    return LatLonDto(lat: lat, lon: lon);
  }

  @override
  Future<void> save(ColoursState state) {
    this.state = state;
    final hand = state.hand;
    final place = state.place;
    final texts = {
      'colour_hand': hand == null
          ? ''
          : [hand.mode.name, ?hand.endsMs].join(' '),
      'colour_place': place == null ? '' : '${place.lat} ${place.lon}',
      'colour_note': state.message ? 'pending' : '',
      'colour_auto': state.auto ? 'on' : 'off',
      'colour_mode': state.mode.name,
    };
    return _writing = _writing.then((_) => _write(texts));
  }

  Future<void> _write(Map<String, String> texts) async {
    for (final name in _names) {
      final text = texts[name]!;
      // Nothing to say and nothing there: no file needed.
      if (text == (_onDisk[name] ?? '')) continue;
      try {
        // To a temporary file first, so a crash never leaves half of one.
        final tmp = File('${dir.path}/$name.tmp');
        await tmp.writeAsString(text, flush: true);
        await tmp.rename('${dir.path}/$name');
        _onDisk[name] = text;
      } catch (e) {
        // The next save tries again.
        debugPrint('$name not saved: $e');
      }
    }
  }
}

/// Owns the colour choice and asks the engine which colours to show: when
/// made, when an alarm screen opens or closes, on a fix after there was no
/// current position, and when the engine says to ask again. The app also
/// calls [check] when it comes back.
class ColoursController extends ChangeNotifier {
  ColoursController({
    required this.api,
    required this.store,
    required this.alarmUp,
    this.alarms,
  }) {
    final s = store.state;
    _auto = s.auto;
    _mode = s.mode;
    _hand = s.hand;
    _place = s.place;
    _message = s.message;
    _alarmWas = alarmUp();
    alarms?.addListener(_onAlarms);
    try {
      _events = api.events().listen(_onEvent);
    } catch (e) {
      debugPrint('Colours: no engine events: $e');
    }
    // At once, so the first frame is right.
    check();
  }

  final EngineApi api;
  final ColoursStore store;

  /// An anchor alarm or MOB alarm screen is up, or the MOB alarm sounds.
  final bool Function() alarmUp;

  /// Tells when [alarmUp] may have changed.
  final Listenable? alarms;

  late bool _auto;
  late ColourModeDto _mode;
  HandColourDto? _hand;
  LatLonDto? _place;
  late bool _message;
  bool _messageDue = false;

  /// The engine's last answer; null after an error.
  ColoursNowDto? _answer;
  bool _noPosition = true;
  bool _alarmWas = false;
  bool _disposed = false;
  Timer? _timer;
  StreamSubscription<EngineEventDto>? _events;

  bool get auto => _auto;

  /// The colours to show.
  ColourModeDto get mode => _mode;

  /// The colour picked by hand while Auto is on; null when Auto decides.
  ColourModeDto? get hand => _auto ? _hand?.mode : null;

  /// [coloursFollowSunText] should be said now; [messageSaid] once it was.
  bool get messageDue => _message && _messageDue;

  /// The line under the menu's choice, or null for none.
  String? get line {
    final a = _answer;
    if (!_auto || a == null) return null;
    final name = switch (_mode) {
      ColourModeDto.day => 'Day',
      ColourModeDto.dusk => 'Dusk',
      ColourModeDto.night => 'Night',
    };
    final hand = _hand;
    if (hand != null && hand.endsMs == null) return '$name until you change it';
    if (hand == null && a.place == ColourPlaceDto.none) return 'Auto needs GPS';
    // The sun has moved on; the colours wait for the alarm screen.
    if (a.waiting) return '$name until the alarm is over';
    final next = a.nextMs;
    if (next == null) return name;
    final t = DateTime.fromMillisecondsSinceEpoch(next);
    String two(int v) => v.toString().padLeft(2, '0');
    final event = switch (a.next) {
      SunEventDto.firstLight => 'first light, ',
      SunEventDto.sunrise => 'sunrise, ',
      SunEventDto.sunset => 'sunset, ',
      SunEventDto.dark => 'dark, ',
      null => '',
    };
    final last = a.place == ColourPlaceDto.last ? ', by last position' : '';
    return '$name until $event${two(t.hour)}:${two(t.minute)}$last';
  }

  /// A colour picked by hand. With Auto on the engine says how long it
  /// holds; with Auto off it lasts.
  void pick(ColourModeDto mode) {
    _mode = mode;
    _hand = _auto ? HandColourDto(mode: mode) : null;
    _ask(byItself: false);
  }

  /// Back from a picked colour to Auto.
  void followSun() {
    _hand = null;
    _ask(byItself: false);
  }

  /// Off, the colours shown stay as a fixed choice.
  void setAuto(bool on) {
    _auto = on;
    _hand = null;
    _ask(byItself: false);
  }

  /// Ask the engine again.
  void check() => _ask(byItself: true);

  void messageSaid() {
    _message = false;
    _commit();
  }

  /// [byItself]: nobody just chose, so a change here is an automatic one.
  void _ask({required bool byItself}) {
    if (_disposed) return;
    _timer?.cancel();
    var wait = coloursRetry;
    try {
      _alarmWas = alarmUp();
      final got = api.coloursNow(
        ColoursAskDto(
          auto: _auto,
          hand: _hand,
          shown: _mode,
          savedPlace: _place,
          alarmUp: _alarmWas,
        ),
      );
      if (byItself && _auto && got.mode != _mode) _messageDue = true;
      _answer = got;
      _mode = got.mode;
      _hand = got.hand;
      _place = got.savePlace ?? _place;
      _noPosition = got.place != ColourPlaceDto.current;
      wait = Duration(milliseconds: got.checkInMs);
    } catch (e) {
      debugPrint('Colours not read: $e');
      _answer = null;
    }
    _timer = Timer(wait, check);
    _commit();
  }

  void _commit() {
    unawaited(
      store.save(
        ColoursState(
          auto: _auto,
          mode: _mode,
          hand: _hand,
          place: _place,
          message: _message,
        ),
      ),
    );
    notifyListeners();
  }

  void _onAlarms() {
    if (alarmUp() != _alarmWas) check();
  }

  void _onEvent(EngineEventDto e) {
    if (e.kind == EngineEventKind.positionOld) {
      _noPosition = true;
    } else if (e.kind == EngineEventKind.fix && _auto && _noPosition) {
      check();
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _timer?.cancel();
    _events?.cancel();
    alarms?.removeListener(_onAlarms);
    super.dispose();
  }
}

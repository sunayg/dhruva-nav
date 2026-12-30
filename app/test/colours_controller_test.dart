// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:io';

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/colours.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'helpers/colour_answer.dart';

const day = ColourModeDto.day;
const dusk = ColourModeDto.dusk;
const night = ColourModeDto.night;

class MemoryStore implements ColoursStore {
  MemoryStore([this.state = const ColoursState()]);

  @override
  ColoursState state;
  int saves = 0;

  @override
  Future<void> save(ColoursState s) async {
    state = s;
    saves++;
  }
}

PositionFixDto fixAt(double lat) => PositionFixDto(
  pos: LatLonDto(lat: lat, lon: 0),
  timeMs: 0,
  source: FixSourceDto.device,
);

void main() {
  late FakeEngineApi api;
  final alarms = ValueNotifier(false);

  setUp(() {
    api = FakeEngineApi();
    alarms.value = false;
  });
  tearDown(() => api.close());

  ColoursController make([ColoursStore? store]) {
    final c = ColoursController(
      api: api,
      store: store ?? MemoryStore(),
      alarmUp: () => alarms.value,
      alarms: alarms,
    );
    addTearDown(c.dispose);
    return c;
  }

  Future<Directory> tempDir() async {
    final dir = await Directory.systemTemp.createTemp('dhruva-colours');
    addTearDown(() => dir.delete(recursive: true));
    return dir;
  }

  Future<String> read(Directory dir, String name) =>
      File('${dir.path}/$name').readAsString();

  /// Waits for every write asked for so far.
  Future<void> written(FileColoursStore s) => s.save(s.state);

  test('it_asks_at_once', () {
    api.coloursAnswer = answering(night);
    final c = make();
    expect(c.mode, night);
    expect(api.coloursAsks.single.auto, isTrue);
    expect(api.coloursAsks.single.hand, isNull);
    expect(api.coloursAsks.single.shown, day);
  });

  test('after_an_update_the_saved_colour_counts_as_picked_by_hand', () async {
    final dir = await tempDir();
    await File('${dir.path}/colour_mode').writeAsString('dusk');
    final store = await FileColoursStore.load(dir);
    expect(store.state.auto, isTrue);
    expect(store.state.mode, dusk);
    expect(store.state.hand, const HandColourDto(mode: dusk));
    expect(store.state.message, isTrue);
    api.coloursAnswer = answering(night, nextMs: 5000);
    final c = make(store);
    expect(c.mode, dusk, reason: 'nothing changes at once');
    expect(c.messageDue, isFalse);
    await written(store);
    expect(await read(dir, 'colour_auto'), 'on');
    expect(await read(dir, 'colour_hand'), 'dusk 5000');
    expect(await read(dir, 'colour_note'), 'pending');
    // The end comes: the first automatic change.
    api.coloursAnswer = (_) => const ColoursNowDto(
      mode: night,
      place: ColourPlaceDto.current,
      waiting: false,
      checkInMs: 60000,
    );
    c.check();
    expect((c.mode, c.hand), (night, null));
    expect(c.messageDue, isTrue);
    c.messageSaid();
    expect(c.messageDue, isFalse);
    await written(store);
    expect((await FileColoursStore.load(dir)).state.message, isFalse);
  });

  test('a_new_installation_is_on_auto_and_day', () async {
    final store = await FileColoursStore.load(await tempDir());
    expect(store.state.auto, isTrue);
    expect(store.state.mode, day);
    expect(store.state.hand, isNull);
    expect(store.state.message, isFalse);
    final c = make(store);
    api.coloursAnswer = answering(night);
    c.check();
    expect(c.mode, night);
    expect(c.messageDue, isFalse);
  });

  test('a_restart_restores_hand_auto_and_place', () async {
    final dir = await tempDir();
    var store = await FileColoursStore.load(dir);
    api.coloursAnswer = answering(
      day,
      nextMs: 9000,
      savePlace: const LatLonDto(lat: 51.5, lon: -0.1),
    );
    make(store).pick(night);
    await written(store);
    store = await FileColoursStore.load(dir);
    expect(store.state.mode, night);
    expect(store.state.hand, const HandColourDto(mode: night, endsMs: 9000));
    expect(store.state.place, const LatLonDto(lat: 51.5, lon: -0.1));
    // No new place in the answer: the old one is kept and given again.
    api.coloursAnswer = answering(day, nextMs: 9000);
    final c = make(store);
    expect((c.mode, c.hand), (night, night));
    expect(
      api.coloursAsks.last.savedPlace,
      const LatLonDto(lat: 51.5, lon: -0.1),
    );
    api.coloursAnswer = null;
    c.setAuto(false);
    await written(store);
    store = await FileColoursStore.load(dir);
    expect((store.state.auto, store.state.mode), (false, night));
    expect(store.state.hand, isNull);
  });

  test('a_pick_is_sent_with_no_end_and_the_engines_end_is_kept', () {
    final store = MemoryStore();
    api.coloursAnswer = answering(day);
    final c = make(store);
    api.coloursAnswer = answering(day, nextMs: 7000, next: SunEventDto.sunset);
    c.pick(night);
    expect(api.coloursAsks.last.hand, const HandColourDto(mode: night));
    expect((c.mode, c.hand), (night, night));
    expect(store.state.hand, const HandColourDto(mode: night, endsMs: 7000));
    expect(c.messageDue, isFalse);
    // The engine says the choice is over.
    api.coloursAnswer = (_) => const ColoursNowDto(
      mode: dusk,
      place: ColourPlaceDto.current,
      waiting: false,
      checkInMs: 60000,
    );
    c.check();
    expect((c.mode, c.hand), (dusk, null));
    expect(store.state.hand, isNull);
  });

  test('follow_sun_drops_the_hand_choice', () {
    api.coloursAnswer = answering(day);
    final c = make();
    c.pick(night);
    c.followSun();
    expect(api.coloursAsks.last.hand, isNull);
    expect((c.mode, c.hand), (day, null));
  });

  test('auto_off_keeps_the_colours_shown_and_a_pick_lasts', () {
    final store = MemoryStore();
    api.coloursAnswer = answering(night);
    final c = make(store);
    // The fake's own answer keeps what is shown, as the engine does.
    api.coloursAnswer = null;
    c.setAuto(false);
    expect((c.auto, c.mode, c.line), (false, night, null));
    c.pick(dusk);
    expect(api.coloursAsks.last.auto, isFalse);
    expect(api.coloursAsks.last.hand, isNull);
    expect((c.mode, store.state.mode, store.state.hand), (dusk, dusk, null));
    api.coloursAnswer = answering(day);
    c.setAuto(true);
    expect(api.coloursAsks.last.auto, isTrue);
    expect(api.coloursAsks.last.hand, isNull);
    expect(c.mode, day);
  });

  test('an_alarm_opening_and_closing_asks_again', () {
    // Brighter waits while the alarm is up, as the engine does.
    api.coloursAnswer = (ask) => ColoursNowDto(
      mode: ask.alarmUp ? ask.shown : day,
      place: ColourPlaceDto.current,
      waiting: ask.alarmUp,
      checkInMs: 60000,
    );
    alarms.value = true;
    final c = make(MemoryStore(const ColoursState(mode: night)));
    expect(api.coloursAsks.single.alarmUp, isTrue);
    expect(c.mode, night);
    alarms.value = false;
    expect(api.coloursAsks.length, 2);
    expect(c.mode, day);
    alarms.value = true;
    expect(api.coloursAsks.last.alarmUp, isTrue);
  });

  testWidgets('an_engine_error_keeps_the_colours_and_tries_in_a_minute', (
    tester,
  ) async {
    var fail = true;
    var asks = 0;
    api.coloursAnswer = (ask) {
      asks++;
      if (fail) throw StateError('engine');
      return answering(day)(ask);
    };
    final c = make(MemoryStore(const ColoursState(mode: night)));
    expect((c.mode, c.line), (night, null));
    await tester.pump(const Duration(seconds: 59));
    expect(asks, 1);
    fail = false;
    await tester.pump(const Duration(seconds: 1));
    expect((asks, c.mode), (2, day));
  });

  testWidgets('it_asks_again_when_the_engine_says', (tester) async {
    api.coloursAnswer = answering(day, checkInMs: 5000);
    final c = make();
    api.coloursAnswer = answering(dusk, checkInMs: 5000);
    await tester.pump(const Duration(milliseconds: 4999));
    expect(c.mode, day);
    await tester.pump(const Duration(milliseconds: 1));
    expect(c.mode, dusk);
  });

  test('a_fix_after_no_current_position_asks_again', () async {
    api.coloursAnswer = answering(day, place: ColourPlaceDto.last);
    make();
    api.coloursAnswer = answering(night);
    api.emitFix(fixAt(1));
    await Future<void>.delayed(Duration.zero);
    expect(api.coloursAsks.length, 2);
    // Now there is a position: further fixes ask nothing.
    api.emitFix(fixAt(2));
    await Future<void>.delayed(Duration.zero);
    expect(api.coloursAsks.length, 2);
    api.emitPositionOld();
    api.emitFix(fixAt(3));
    await Future<void>.delayed(Duration.zero);
    expect(api.coloursAsks.length, 3);
  });

  test('corrupt_files_count_as_their_defaults', () async {
    final dir = await tempDir();
    Future<void> put(String name, String text) =>
        File('${dir.path}/$name').writeAsString(text);
    await put('colour_mode', 'purple');
    await put('colour_auto', 'maybe');
    await put('colour_hand', 'night soon');
    await put('colour_place', 'NaN 3');
    await File('${dir.path}/colour_note').writeAsBytes([0xff, 0xfe, 0x00]);
    final s = (await FileColoursStore.load(dir)).state;
    expect(
      (s.auto, s.mode, s.hand, s.place, s.message),
      (true, day, null, null, false),
    );
  });

  test('nothing_is_written_when_nothing_changed', () async {
    final dir = await tempDir();
    final store = await FileColoursStore.load(dir);
    api.coloursAnswer = answering(night);
    final c = make(store);
    await written(store);
    expect(await read(dir, 'colour_mode'), 'night');
    for (final f in dir.listSync()) {
      await f.delete();
    }
    c.check();
    await written(store);
    expect(dir.listSync(), isEmpty);
  });
}

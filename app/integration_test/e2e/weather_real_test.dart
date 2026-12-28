// SPDX-License-Identifier: GPL-3.0-or-later

// e2e: weather-real
// By-hand check of the weather plugin with real forecasts (task C5); needs E2E_PUSH.
//
// Not like the other tests: it uses the real network (NOAA NOMADS and
// grib.bosun.io), as a sailor's download does, so run it rarely and by hand.
// It needs two files in the folder E2E_PUSH names:
// - test.weather.dhruvaplugin: the weather plugin (dhruva-weather) packed
//   under the test id `test.weather`, name "Weather test" (the real id and
//   name are kept for the project's signed package);
// - one small GRIB file (*.grib2), for Open file….
//
//   E2E_PUSH=<folder> app/tool/e2e.sh weather-real
//   E2E_PUSH=<folder> E2E_KEEP_APP=1 app/tool/e2e.sh weather-real
//
// The second run finds the plugin installed and checks that the saved
// forecasts come back after the restart. Screenshots go to the run's shots
// folder (device--weather-real--*.png); judge them by eye.

import 'dart:io';

import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/plugins/plugin_file_pick.dart';
import 'package:dhruva/src/rust/api.dart';
import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';

import 'helpers.dart';

const _id = 'test.weather';
const _panelMenu = 'menuExtra_$_id/weather';

// A small box over the Bay of Biscay: wind, waves, pressure and rain in
// winter. 7° × 6°: a few hundred kB a day from NOAA.
const _south = 43.0, _north = 49.0, _west = -10.0, _east = -3.0;
const _centre = LatLng(46.0, -6.5);

/// One request to grib.bosun.io a run. Set false to rerun without it.
const _bosun = true;

void _say(String m) {
  // ignore: avoid_print
  print('E2E note: $m');
}

Future<Directory> _inbox() async {
  final dir = await getApplicationSupportDirectory();
  return Directory('${dir.path}/e2e-in');
}

Future<void> _closeSheet(E2e s) async {
  await s.tester.tapAt(const Offset(12, 60));
  await s.pause(const Duration(milliseconds: 600));
}

Finder get _panelList => find.descendant(
  of: find.byType(PluginPanelView),
  matching: find.byType(Scrollable),
);

Finder _node(String id) => find.byKey(Key('panelNode_$id'));

/// Scrolls the open panel until [f] shows.
Future<void> _panelShow(E2e s, Finder f) async {
  await s.until('the panel', _panelList);
  if (f.evaluate().isEmpty) {
    // The list is lazy: from the top, a step at a time, until it is built.
    final pos = s.tester.state<ScrollableState>(_panelList.first).position;
    pos.jumpTo(0);
    await s.pause(const Duration(milliseconds: 200));
    while (f.evaluate().isEmpty && pos.pixels < pos.maxScrollExtent) {
      pos.jumpTo(
        (pos.pixels + pos.viewportDimension * 0.5).clamp(
          0.0,
          pos.maxScrollExtent,
        ),
      );
      await s.pause(const Duration(milliseconds: 200));
    }
  }
  await s.until('panel item', f, timeout: const Duration(seconds: 5));
  await s.tester.ensureVisible(f.first);
  await s.pause(const Duration(milliseconds: 300));
}

Future<void> _panelTap(E2e s, String id) async {
  await _panelShow(s, _node(id));
  await s.tap(_node(id), what: 'panel $id');
}

Future<void> _openPanel(E2e s) async {
  await s.tapKey('menuButton');
  await s.tapKey(_panelMenu);
  await s.until('the weather panel', find.byType(PluginPanelView));
  await s.pause(const Duration(seconds: 1));
}

Future<void> _closePanel(E2e s) async {
  if (find.byKey(const Key('pluginPanelClose')).evaluate().isNotEmpty) {
    await s.tapKey('pluginPanelClose');
  } else {
    await _closeSheet(s);
  }
  await s.until('the panel closed', find.byType(PluginPanelView), gone: true);
}

Future<void> _typeArea(
  E2e s,
  double south,
  double north,
  double west,
  double east,
) async {
  await _panelShow(s, find.byKey(const Key('areaTypeButton_area')));
  await s.tapKey('areaTypeButton_area');
  for (final (k, v) in [
    ('South', south),
    ('North', north),
    ('West', west),
    ('East', east),
  ]) {
    final f = find.byKey(Key('area${k}_area'));
    await _panelShow(s, f);
    await s.tester.enterText(f, '$v');
    await s.pause(const Duration(milliseconds: 200));
  }
  await s.tester.testTextInput.receiveAction(TextInputAction.done);
  await _panelShow(s, find.byKey(const Key('areaApply_area')));
  await s.tapKey('areaApply_area');
  await s.pause(const Duration(seconds: 1));
}

/// The texts of the panel's status lines (msg-0, msg-1 …), as shown.
List<String> _messages() {
  final out = <String>[];
  for (var i = 0; i < 6; i++) {
    final f = _node('msg-$i');
    if (f.evaluate().isEmpty) break;
    final texts = find.descendant(of: f.first, matching: find.byType(Text));
    out.add(
      texts
          .evaluate()
          .map((e) => (e.widget as Text).data)
          .whereType<String>()
          .where((t) => t.isNotEmpty)
          .join(' '),
    );
  }
  return out;
}

Future<List<FieldLayerDto>> _layers(E2e s) async =>
    (await s.api.fieldLayers()).where((l) => l.plugin == _id).toList();

Future<void> _logLayers(E2e s) async {
  for (final l in await _layers(s)) {
    final t = l.validTimes;
    _say(
      'layer ${l.id} ${l.quantity.name} "${l.source}" run '
      '${DateTime.fromMillisecondsSinceEpoch(l.runMs.toInt(), isUtc: true)} '
      'steps ${t.length} '
      '${t.isEmpty ? '' : DateTime.fromMillisecondsSinceEpoch(t.first.toInt(), isUtc: true)}'
      '…${t.isEmpty ? '' : DateTime.fromMillisecondsSinceEpoch(t.last.toInt(), isUtc: true)} '
      'on ${l.on_} inRange ${l.inRangeAtChartTime}',
    );
  }
}

/// Waits for the job the panel shows to end (no progress bar).
Future<void> _waitJob(E2e s, String what, {int minutes = 6}) async {
  await s.waitFor(
    what,
    () async => _node('progress').evaluate().isEmpty,
    timeout: Duration(minutes: minutes),
  );
  await s.pause(const Duration(seconds: 1));
  try {
    await _panelShow(s, _node('msg-0'));
  } catch (_) {
    // No message: said below as [].
  }
  _say('$what: ${_messages()}');
}

Future<void> _setSize(E2e s, String key) async {
  await s.openSettingsPage('display');
  await s.tapKey(key);
  await s.back();
  await s.back();
  await s.until('the chart', find.byKey(const Key('menuButton')));
  await s.pause(const Duration(seconds: 1));
}

Future<void> _setMode(E2e s, String key) async {
  await s.tapKey('menuButton');
  await s.tapKey(key);
  await s.pause(const Duration(milliseconds: 600));
  if (find.byKey(Key(key)).evaluate().isNotEmpty) await _closeSheet(s);
  await s.pause(const Duration(seconds: 1));
}

Future<void> _now(E2e s) async {
  if (find.byKey(const Key('timeBarNow')).evaluate().isNotEmpty) {
    await s.tapKey('timeBarNow');
  }
}

String _textOf(Finder f) => f.evaluate().isEmpty
    ? ''
    : find
          .descendant(of: f.first, matching: find.byType(Text), matchRoot: true)
          .evaluate()
          .map((e) => (e.widget as Text).data)
          .whereType<String>()
          .where((t) => t.isNotEmpty)
          .join(' | ');

/// Scrolls [list] (lazy) from the top until [f] is built, then shows it.
Future<void> _showIn(E2e s, Finder list, Finder f) async {
  if (f.evaluate().isEmpty) {
    final pos = s.tester.state<ScrollableState>(list.first).position;
    pos.jumpTo(0);
    await s.pause(const Duration(milliseconds: 200));
    while (f.evaluate().isEmpty && pos.pixels < pos.maxScrollExtent) {
      pos.jumpTo(
        (pos.pixels + pos.viewportDimension * 0.5).clamp(
          0.0,
          pos.maxScrollExtent,
        ),
      );
      await s.pause(const Duration(milliseconds: 200));
    }
  }
  await s.until('item', f, timeout: const Duration(seconds: 5));
  await s.tester.ensureVisible(f.first);
  await s.pause(const Duration(milliseconds: 300));
}

/// Exactly the layers [ids] on, through the switches in the chart sheet, as
/// a person does (the chart follows the sheet, not the engine alone).
Future<void> _setOn(E2e s, Set<String> ids) async {
  final ls = await _layers(s);
  if (ls.every((x) => x.on_ == ids.contains(x.id))) return;
  await s.tapKey('groupButton');
  await s.until('the chart sheet', find.byKey(const Key('groupSheet')));
  final list = find.descendant(
    of: find.byKey(const Key('groupSheet')),
    matching: find.byType(Scrollable),
  );
  for (final x in ls) {
    if (x.on_ == ids.contains(x.id)) continue;
    final f = find.byKey(Key('fieldSwitch_${x.id}'));
    await _showIn(s, list, f);
    await s.tester.tap(f.first);
    await s.pause(const Duration(milliseconds: 500));
  }
  await _closeSheet(s);
  await s.pause(const Duration(seconds: 4));
}

/// Only [l] on (or none).
Future<void> _only(E2e s, FieldLayerDto? l) => _setOn(s, {if (l != null) l.id});

Future<String> _weatherHere(E2e s, String tag) async {
  await _now(s);
  final r = s.tester.getRect(s.chartMap.first);
  await s.tester.tapAt(r.center + const Offset(40, -60));
  await s.waitForText('Weather here');
  await s.pause(const Duration(seconds: 1));
  final t = _textOf(find.byKey(const Key('weatherHere')));
  _say('Weather here ($tag): $t');
  await s.screenshot('$tag-weather-here');
  await _closeSheet(s);
  return t;
}

Set<String> _ids(List<FieldLayerDto> ls) => {for (final l in ls) l.id};

FieldLayerDto? _pick(List<FieldLayerDto> ls, FieldQuantityDto q) {
  for (final l in ls) {
    if (l.quantity == q) return l;
  }
  return null;
}

const _shown = [
  FieldQuantityDto.wind,
  FieldQuantityDto.gust,
  FieldQuantityDto.pressure,
  FieldQuantityDto.waveHeight,
  FieldQuantityDto.rain,
];

void main() {
  e2eTest('weather-real', (s) async {
    final inbox = await _inbox();
    final restart = (await s.api.plugins()).any((p) => p.id == _id);
    _say(restart ? 'restart run: the plugin is there' : 'first run');

    if (!restart) {
      await s.step('install the weather plugin (test id)', () async {
        expect(s.api.pluginsOffReason(), isNull, reason: 'plugins are off');
        final pkg = File('${inbox.path}/test.weather.dhruvaplugin');
        expect(pkg.existsSync(), isTrue, reason: 'no package in ${inbox.path}');
        final offer = await s.api.pluginInspect(await pkg.readAsBytes());
        _say(
          'offer: ${offer.manifest.id} signed ${offer.signed} '
          'trust ${offer.trust.name} hosts ${offer.newHosts}',
        );
        await s.api.pluginInstall(offer.token, turnOn: true);
        await s.waitFor('the plugin running', () async {
          final p = (await s.api.plugins()).where((p) => p.id == _id);
          return p.isNotEmpty && p.first.state == PluginStateDto.running;
        }, timeout: const Duration(minutes: 2));
        _say('internet for plugins was ${await s.api.pluginsInternetOn()}');
        await s.api.pluginsSetInternet(true);
      });
    }

    await s.step('chart over the area, simulator on', () async {
      await s.moveMap(_centre, 6);
      await s.simulatorOn();
      await s.moveMap(_centre, 6);
    });

    if (restart) {
      await s.step('restart: forecasts back on the chart', () async {
        await s.waitFor('the fields', () async {
          return (await _layers(s)).isNotEmpty;
        }, timeout: const Duration(minutes: 2));
        await _logLayers(s);
        final ls = await _layers(s);
        final on = ls.where((l) => l.on_).toList();
        _say('layers on after restart: ${on.map((l) => l.id).toList()}');
        await s.screenshot('restart-chart-as-left');
        if (on.isEmpty) {
          await _only(s, _pick(ls, FieldQuantityDto.wind));
          await s.screenshot('restart-chart-wind');
        }
        await _weatherHere(s, 'restart');
      });
      await s.step('restart: Saved list', () async {
        await _openPanel(s);
        await _panelShow(s, _node('footer'));
        _say('restart Saved: ${_textOf(_node('saved'))}');
        await s.screenshot('restart-saved');
        await _closePanel(s);
      });
      return;
    }

    var gfsIds = <String>{}, ecmwfIds = <String>{}, fileIds = <String>{};

    await s.step('panel: the ask above 10 MB', () async {
      await _openPanel(s);
      await s.screenshot('panel-open');
      // A big area for 16 days: well over 10 MB. Nothing is downloaded.
      await _typeArea(s, 20, 60, -60, 0);
      final slider = find.byKey(const Key('panelSlider_length'));
      await _panelShow(s, slider);
      await s.tester.drag(slider, const Offset(2000, 0));
      await s.pause(const Duration(seconds: 1));
      await _panelShow(s, _node('size'));
      _say('big request: ${_textOf(_node('size'))}');
      // Over the plugin's 48 MB file cap: Download is off, with the reason,
      // and no job starts.
      expect(
        find.text('Too big: smaller area'),
        findsWidgets,
        reason: 'Download is off: too big',
      );
      expect(_node('progress'), findsNothing, reason: 'no job started');
      await s.screenshot('too-big');
      // 4 days of the same area: between 10 and 48 MB, so it asks.
      await s.api.pluginUi(
        _id,
        'weather',
        'length',
        UiActionDto(kind: UiActionKind.setNumber, number: 4),
      );
      await s.pause(const Duration(seconds: 1));
      await _panelShow(s, _node('size'));
      _say('4-day request: ${_textOf(_node('size'))}');
      await _panelTap(s, 'download');
      await _panelShow(s, _node('ask'));
      _say('ask: ${_textOf(_node('ask'))}');
      await s.screenshot('ask-big');
      await _panelTap(s, 'ask-no');
      expect(_node('progress'), findsNothing, reason: 'Cancel started nothing');
      await s.screenshot('ask-cancelled');
    });

    await s.step('panel: small area, 1 day, More', () async {
      await _typeArea(s, _south, _north, _west, _east);
      final slider = find.byKey(const Key('panelSlider_length'));
      await _panelShow(s, slider);
      await s.tester.drag(slider, const Offset(-2000, 0));
      await s.pause(const Duration(seconds: 1));
      await _panelShow(s, find.byKey(const Key('panelSwitch_more')));
      await s.tapKey('panelSwitch_more');
      await _panelShow(s, _node('size'));
      _say('small request: ${_textOf(_node('size'))}');
      await s.screenshot('panel-more');
    });

    await s.step('GFS: download, cancel part-way', () async {
      final before = _ids(await _layers(s));
      await _panelTap(s, 'download');
      await s.until('progress', _node('progress'));
      await s.waitFor(
        'two steps done',
        () async =>
            RegExp(r'\b([2-8]) of').hasMatch(_textOf(_node('progress'))),
        timeout: const Duration(minutes: 3),
      );
      _say('progress: ${_textOf(_node('progress'))}');
      await s.screenshot('gfs-progress');
      final cancel = find.descendant(
        of: _node('progress'),
        matching: find.text('Cancel'),
      );
      await s.tap(cancel, what: 'Cancel');
      await _waitJob(s, 'GFS cancelled');
      await s.screenshot('gfs-stopped');
      expect(_node('resume'), findsOneWidget, reason: 'Resume offered');
      _say(
        'layers after the cut: ${_ids(await _layers(s)).difference(before)}',
      );
      await _panelTap(s, 'resume');
      await s.until('progress', _node('progress'));
      await _waitJob(s, 'GFS resumed');
      await s.screenshot('gfs-done');
      gfsIds = _ids(await _layers(s)).difference(before);
    });

    if (_bosun) {
      await s.step('ECMWF from grib.bosun.io', () async {
        final before = _ids(await _layers(s));
        await _panelShow(s, find.byKey(const Key('panelChoice_model')));
        await s.tapKey('panelChoice_model');
        await s.tap(find.text('ECMWF IFS 0.25°').last, what: 'ECMWF IFS');
        await s.pause(const Duration(seconds: 1));
        _say('model note: ${_textOf(_node('model-note'))}');
        await _panelShow(s, _node('size'));
        _say('ECMWF request: ${_textOf(_node('size'))}');
        await s.screenshot('ecmwf-chosen');
        await _panelTap(s, 'download');
        await s.pause(const Duration(seconds: 2));
        await _waitJob(s, 'ECMWF download');
        await s.screenshot('ecmwf-done');
        if (_node('use-gfs').evaluate().isNotEmpty) {
          _say('Use NOAA GFS offered');
          await _panelTap(s, 'use-gfs');
          _say('after Use NOAA GFS: ${_textOf(_node('model-note'))}');
          await s.screenshot('use-gfs');
        }
        ecmwfIds = _ids(await _layers(s)).difference(before);
      });
    }

    await s.step('Open file…', () async {
      final before = _ids(await _layers(s));
      final grib = inbox.listSync().whereType<File>().firstWhere(
        (f) => f.path.endsWith('.grib2'),
      );
      await _panelTap(s, 'open-file');
      await s.until('the file strip', find.byType(FilePickStrip));
      await s.screenshot('file-strip');
      // The system picker cannot be driven from here: answer as it would.
      final req = s.tester
          .widget<FilePickStrip>(find.byType(FilePickStrip))
          .request
          .req;
      await s.api.pluginFilePicked(req, grib.path);
      // The strip sits under the sheet's barrier: close the panel to reach it.
      await _closePanel(s);
      await s.tapKey('filePickDismiss');
      await s.until('the strip gone', find.byType(FilePickStrip), gone: true);
      await _openPanel(s);
      await s.pause(const Duration(seconds: 2));
      await _waitJob(s, 'Open file');
      await _panelShow(s, _node('actions'));
      await s.screenshot('file-opened');
      fileIds = _ids(await _layers(s)).difference(before);
      await _closePanel(s);
      await _setOn(s, {});
    });

    await s.step('the layers', () async {
      await _logLayers(s);
      _say('GFS $gfsIds');
      _say('ECMWF $ecmwfIds');
      _say('file $fileIds');
    });

    for (final (size, skey) in [
      ('comfortable', 'size_comfortable'),
      ('compact', 'size_compact'),
    ]) {
      await s.step('size $size', () => _setSize(s, skey));
      for (final (mode, mkey) in [
        ('day', 'colourChoice_day'),
        ('dusk', 'colourChoice_dusk'),
        ('night', 'colourChoice_night'),
      ]) {
        final tag = '$size-$mode';
        await s.step('$tag: mode', () => _setMode(s, mkey));
        for (final (set, ids) in [('gfs', gfsIds), ('ecmwf', ecmwfIds)]) {
          final ls = (await _layers(s)).where((l) => ids.contains(l.id));
          for (final q in _shown) {
            final l = _pick(ls.toList(), q);
            if (l == null) {
              if (mode == 'day' && size == 'comfortable') {
                _say('$set has no ${q.name}');
              }
              continue;
            }
            await s.step('$tag: $set ${q.name}', () async {
              await _only(s, l);
              await _now(s);
              await s.screenshot('$tag-$set-${q.name}');
              if (mode == 'night') {
                _say(
                  '$tag $set ${q.name}: white pixels ${await s.whitePixels()}',
                );
              }
            });
          }
        }
        for (final q in const [
          FieldQuantityDto.wind,
          FieldQuantityDto.pressure,
        ]) {
          await s.step('$tag: ${q.name} shading and legend', () async {
            final l = _pick(
              (await _layers(s)).where((l) => gfsIds.contains(l.id)).toList(),
              q,
            )!;
            await _only(s, l);
            await s.tapKey('groupButton');
            await s.until(
              'the chart sheet',
              find.byKey(const Key('groupSheet')),
            );
            final list = find.descendant(
              of: find.byKey(const Key('groupSheet')),
              matching: find.byType(Scrollable),
            );
            final top = s.tester
                .getRect(find.byKey(const Key('groupSheet')))
                .top;
            await s.tester.dragFrom(
              Offset(200, top + 14),
              Offset(0, -top + 90),
            );
            await s.pause(const Duration(milliseconds: 700));
            final open = find.byKey(Key('fieldOpen_${l.id}'));
            await _showIn(s, list, open);
            await s.tester.tap(open.first);
            await s.pause(const Duration(milliseconds: 700));
            final shading = find.byKey(Key('fieldLook_${l.id}_shading'));
            _say('${q.name} looks: ${l.looks.map((x) => x.name).toList()}');
            if (l.look != FieldLookDto.shading &&
                shading.evaluate().isNotEmpty) {
              await s.tester.tap(shading.first);
              await s.pause(const Duration(seconds: 1));
            }
            final legend = find.byKey(Key('fieldLegend_${l.id}'));
            if (legend.evaluate().isEmpty) {
              try {
                await _showIn(s, list, legend);
              } catch (_) {
                _say('$tag ${q.name}: no legend shown');
              }
            }
            _say('$tag ${q.name} legend: ${_textOf(legend)}');
            await s.screenshot('$tag-${q.name}-legend');
            await _closeSheet(s);
            await s.pause(const Duration(seconds: 4));
            await s.screenshot('$tag-gfs-${q.name}-shading');
            if (mode == 'night') {
              _say(
                '$tag ${q.name} shading: white pixels ${await s.whitePixels()}',
              );
            }
          });
        }
        await s.step('$tag: Weather here', () async {
          final ls = (await _layers(s)).where((l) => gfsIds.contains(l.id));
          // Wind and pressure and waves on together.
          await _setOn(s, {
            for (final l in ls)
              if (const {
                FieldQuantityDto.wind,
                FieldQuantityDto.pressure,
                FieldQuantityDto.waveHeight,
              }.contains(l.quantity))
                l.id,
          });
          await _weatherHere(s, tag);
        });
        if (mode == 'day') {
          await s.step('$tag: time bar through the run', () async {
            await _only(
              s,
              _pick(
                (await _layers(s)).where((l) => gfsIds.contains(l.id)).toList(),
                FieldQuantityDto.wind,
              ),
            );
            await _now(s);
            for (var i = 0; i < 6; i++) {
              _say(
                '$tag time bar $i: ${_textOf(find.byKey(const Key('timeBar')))}',
              );
              if (i == 0 || i == 3 || i == 5) {
                await s.screenshot('$tag-time-$i');
              }
              await s.tapKey('timeBarNext');
              await s.pause(const Duration(seconds: 2));
            }
            await _now(s);
          });
        }
      }
    }

    await s.step('back to Comfortable, Day', () async {
      await _setSize(s, 'size_comfortable');
      await _setMode(s, 'colourChoice_day');
    });

    if (fileIds.isNotEmpty) {
      await s.step('the opened file on the chart', () async {
        await _only(
          s,
          _pick(
            (await _layers(s)).where((l) => fileIds.contains(l.id)).toList(),
            FieldQuantityDto.wind,
          ),
        );
        await s.screenshot('file-wind');
      });
    }

    await s.step('Saved: delete the opened file in place', () async {
      await _openPanel(s);
      await _panelShow(s, _node('footer'));
      _say('Saved before: ${_textOf(_node('saved'))}');
      await s.screenshot('saved-before');
      final dels = find.byWidgetPredicate((w) {
        final k = w.key;
        return k is ValueKey<String> &&
            k.value.startsWith('panelNode_del-') &&
            !k.value.startsWith('panelNode_del-yes-') &&
            !k.value.startsWith('panelNode_del-no-');
      });
      final keys = dels
          .evaluate()
          .map((e) => (e.widget.key! as ValueKey<String>).value)
          .toList();
      _say('delete buttons: $keys');
      // The opened file is the newest: the first row.
      final ds = keys.first.substring('panelNode_del-'.length);
      _say('deleting ${_textOf(_node('ds-$ds-title'))}');
      await _panelTap(s, 'del-$ds');
      await s.screenshot('saved-delete-ask');
      await _panelTap(s, 'del-yes-$ds');
      await s.waitFor(
        'the row gone',
        () async => _node('ds-$ds').evaluate().isEmpty,
        timeout: const Duration(minutes: 1),
      );
      await _panelShow(s, _node('footer'));
      _say('Saved after: ${_textOf(_node('saved'))}');
      await s.screenshot('saved-after');
      await _closePanel(s);
      _say('layers left: ${_ids(await _layers(s))}');
    });

    await s.step('leave GFS wind on for the restart run', () async {
      await _only(
        s,
        _pick(
          (await _layers(s)).where((l) => gfsIds.contains(l.id)).toList(),
          FieldQuantityDto.wind,
        ),
      );
      await s.screenshot('end');
    });
  });
}

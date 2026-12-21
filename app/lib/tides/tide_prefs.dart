// SPDX-License-Identifier: GPL-3.0-or-later

/// Tide preferences: whether the markers show on the chart, the height
/// unit and the time zone of the times. Kept in small files beside the
/// Size choice, like `UiPrefs`.
library;

import 'dart:io';

import 'package:flutter/foundation.dart';

/// Which time zone the tide times are shown in.
enum TideTimeZone { device, station, utc }

enum HeightUnit { metres, feet }

@immutable
class TidePrefs {
  const TidePrefs({
    this.layerOn = true,
    this.unit = HeightUnit.metres,
    this.zone = TideTimeZone.device,
  });

  final bool layerOn;
  final HeightUnit unit;
  final TideTimeZone zone;

  TidePrefs copyWith({bool? layerOn, HeightUnit? unit, TideTimeZone? zone}) =>
      TidePrefs(
        layerOn: layerOn ?? this.layerOn,
        unit: unit ?? this.unit,
        zone: zone ?? this.zone,
      );

  @override
  bool operator ==(Object other) =>
      other is TidePrefs &&
      other.layerOn == layerOn &&
      other.unit == unit &&
      other.zone == zone;

  @override
  int get hashCode => Object.hash(layerOn, unit, zone);
}

abstract class TidePrefsStore {
  Future<void> save(TidePrefs prefs);
}

/// Each value in a small file of its own in the app's data folder.
class FileTidePrefsStore implements TidePrefsStore {
  FileTidePrefsStore(this.dataDir);

  final Directory dataDir;

  static File _layer(Directory d) => File('${d.path}/tides_layer');
  static File _unit(Directory d) => File('${d.path}/tide_height_unit');
  static File _zone(Directory d) => File('${d.path}/tide_time_zone');

  /// The saved values; the defaults (on, metres, device) for any missing,
  /// unreadable or unknown value. Never throws.
  static Future<TidePrefs> load(Directory dataDir) async {
    final layer = await _read(_layer(dataDir));
    final unit = await _read(_unit(dataDir));
    final zone = await _read(_zone(dataDir));
    return TidePrefs(
      layerOn: layer != 'false',
      unit:
          HeightUnit.values.where((u) => u.name == unit).firstOrNull ??
          HeightUnit.metres,
      zone:
          TideTimeZone.values.where((z) => z.name == zone).firstOrNull ??
          TideTimeZone.device,
    );
  }

  static Future<String?> _read(File file) async {
    try {
      if (!await file.exists()) return null;
      return (await file.readAsString()).trim();
    } catch (e) {
      debugPrint('Tide setting not read: $e');
      return null;
    }
  }

  @override
  Future<void> save(TidePrefs prefs) async {
    await _write(_layer(dataDir), '${prefs.layerOn}');
    await _write(_unit(dataDir), prefs.unit.name);
    await _write(_zone(dataDir), prefs.zone.name);
  }

  /// Temporary file first, so a crash never leaves half a value.
  static Future<void> _write(File file, String value) async {
    final tmp = File('${file.path}.tmp');
    await tmp.writeAsString(value, flush: true);
    await tmp.rename(file.path);
  }
}

/// The live preferences. Setting [value] notifies and saves; a failed
/// save is logged, not thrown.
class TidePrefsController extends ValueNotifier<TidePrefs> {
  TidePrefsController({TidePrefs initial = const TidePrefs(), this.store})
    : super(initial);

  final TidePrefsStore? store;

  @override
  set value(TidePrefs next) {
    if (next == super.value) return;
    super.value = next;
    final saving = store?.save(next);
    if (saving != null) {
      saving.catchError((Object e) => debugPrint('Tide setting not saved: $e'));
    }
  }
}

// SPDX-License-Identifier: GPL-3.0-or-later

// The draft sheet for a route with named points, notes and ETAs (plugin
// stage 4, Task 26): each point's name, note and time in the user's zone,
// a list that scrolls for a long trip, and nothing white in Night.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/draft_sheet.dart';
import 'package:dhruva/plugins/panel_units.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'plugin_ui_support.dart';

Uint8List _hash() => Uint8List.fromList(List.filled(32, 7));

/// 2027-01-15 08:00:00 UTC.
const _start = 1800000000000;
const _day = 86400000;

DraftDto _trip({int extra = 0, int? lastEta}) => DraftDto(
  fromAi: false,
  id: 'd1',
  plugin: ringsId,
  sourceName: 'Weather routing',
  kind: DraftKindDto.route,
  name: 'Atlantic',
  points: [
    const DraftPointDto(
      name: 'Start',
      at: LatLonDto(lat: 40, lon: -20),
      etaMs: _start,
    ),
    const DraftPointDto(name: '002', at: LatLonDto(lat: 41, lon: -21)),
    const DraftPointDto(
      name: 'Horta',
      at: LatLonDto(lat: 42, lon: -22),
      note: 'Horta, stop 12 h, leave Wed 07:00',
      etaMs: _start + _day,
    ),
    for (var i = 0; i < extra; i++)
      DraftPointDto(
        name: 'V${i + 1}',
        at: LatLonDto(lat: 43 + i * 0.01, lon: -23),
        etaMs: _start + _day + i * 3600000,
      ),
    DraftPointDto(
      name: 'Finish',
      at: const LatLonDto(lat: 50, lon: -30),
      etaMs: lastEta ?? _start + 2 * _day,
    ),
  ],
  pointCount: 4 + extra,
  summary: 'New route "Atlantic", 3 legs, 900.0 nm',
  note: '2 days, 1 stop',
  createdMs: 1766000000000,
  hash: _hash(),
);

/// The sheet body with the user's zone: +05:30, or UTC.
Widget _body(DraftDto d, {bool utc = false}) => Scaffold(
  body: SingleChildScrollView(
    child: DraftSheetBody(
      draft: d,
      busy: false,
      error: null,
      onApprove: () {},
      onDismiss: () {},
      units: PanelUnits(
        zone: utc ? TideTimeZone.utc : TideTimeZone.device,
        deviceOffset: (_) => const Duration(hours: 5, minutes: 30),
      ),
    ),
  ),
);

void main() {
  eachVariant('draft_sheet_shows_point_etas_in_local_time', (tester, v) async {
    await pumpPage(tester, v, _body(_trip()));
    // Name, note and time of every point, in the user's zone (+05:30).
    expect(find.textContaining('Start'), findsWidgets);
    expect(find.textContaining('2027-01-15 13:30'), findsOneWidget);
    expect(find.textContaining('Horta'), findsWidgets);
    // A point's note is plugin text, so it is quoted like the draft's note.
    expect(find.text('“Horta, stop 12 h, leave Wed 07:00”'), findsOneWidget);
    // Positions are in the app's format (degrees and minutes).
    expect(find.text('40°00.00′ N 020°00.00′ W'), findsOneWidget);
    expect(find.textContaining('2027-01-16 13:30'), findsOneWidget);
    expect(find.textContaining('Finish'), findsWidgets);
    expect(find.textContaining('2027-01-17 13:30'), findsOneWidget);
    // A via point has no time: nothing is made up for it.
    expect(find.textContaining('002'), findsWidgets);
    // The draft's own note is still quoted.
    expect(find.textContaining('2 days, 1 stop'), findsOneWidget);
    // Approve and Dismiss are still the person's, full size.
    expect(find.byKey(const Key('draftApprove')), findsOneWidget);
    expectFloor(tester, v.floor, 'draft ${v.name}');
    await expectNoWhite(tester, v);
  });

  eachVariant('draft_sheet_etas_follow_the_utc_setting', (tester, v) async {
    await pumpPage(tester, v, _body(_trip(), utc: true));
    expect(find.textContaining('2027-01-15 08:00 UTC'), findsOneWidget);
    expect(find.textContaining('13:30'), findsNothing);
    await expectNoWhite(tester, v);
  });

  eachVariant('draft_sheet_shows_a_dash_for_a_time_out_of_range', (
    tester,
    v,
  ) async {
    await pumpPage(tester, v, _body(_trip(lastEta: 9000000000000000)));
    expect(find.textContaining('Finish'), findsWidgets);
    expect(find.text(PanelUnits.noTime), findsOneWidget);
  });

  eachVariant('draft_sheet_scrolls_a_long_trip_and_keeps_its_buttons', (
    tester,
    v,
  ) async {
    await pumpPage(tester, v, _body(_trip(extra: 300)));
    // The buttons are on screen at once, not 300 rows down.
    final view = tester.view.physicalSize / tester.view.devicePixelRatio;
    final screen = Offset.zero & view;
    for (final key in ['draftApprove', 'draftDismiss']) {
      final r = tester.getRect(find.byKey(Key(key)));
      expect(screen.contains(r.center), isTrue, reason: '$key $r');
    }
    // The last point is reached by scrolling the list, and the list is lazy.
    expect(find.textContaining('Finish'), findsNothing);
    await tester.scrollUntilVisible(
      find.textContaining('Finish'),
      400,
      scrollable: find.descendant(
        of: find.byKey(const Key('draftPoints')),
        matching: find.byType(Scrollable),
      ),
    );
    expect(find.textContaining('Finish'), findsWidgets);
    await expectNoWhite(tester, v);
  });
}

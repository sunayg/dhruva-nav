// SPDX-License-Identifier: GPL-3.0-or-later

/// A draft a plugin makes right after a person's press opens at once. It is
/// still only a draft, and it never comes over an alarm, man overboard, a
/// pick or a route edit: then it waits in the strip.
library;

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/routes/routes_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_notice_sound.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import '../plugin_ui_support.dart';

const _panel = 'main';
const _size = Size(500, 900);
const _wide = Size(1400, 800);
const _sheet = Key('draftSheet');
const _strip = Key('draftsStrip');
const _pick = Key('panelPosition_to');

/// The chart screen's two sizes; each also with its own platform's density.
const _sizes = [
  Variant(UiDensity.compact, true, ColourModeDto.day),
  Variant(UiDensity.comfortable, false, ColourModeDto.day),
];

DraftDto _draft({String id = 'd1', DraftKindDto kind = DraftKindDto.route}) =>
    DraftDto(
      id: id,
      plugin: ringsId,
      sourceName: 'Range rings',
      kind: kind,
      name: 'To Goa',
      points: const [
        DraftPointDto(name: 'Start', at: LatLonDto(lat: 15.4, lon: 73.8)),
        DraftPointDto(name: 'End', at: LatLonDto(lat: 15.0, lon: 73.2)),
      ],
      pointCount: 2,
      summary: 'a route of 2 points, $id',
      createdMs: 1766000000000,
      hash: Uint8List.fromList(List.filled(32, 7)),
    );

UiNodeDto _node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  List<UiHintDto> hints = const [],
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: hints,
  pickRows: const [],
);

void main() {
  late FakeEngineApi api;

  setUp(() async {
    api = FakeEngineApi();
    await installInto(api, offerOf());
    api.pluginPanelList = const [
      PluginPanelInfoDto(
        menu: true,
        plugin: ringsId,
        panel: _panel,
        title: 'Rings panel',
      ),
    ];
    api.panels[(ringsId, _panel)] = _node(
      'root',
      UiKindDto.column,
      children: [_node('to', UiKindDto.position, label: 'To')],
    );
  });
  tearDown(() => api.close());

  Future<void> start(
    WidgetTester tester,
    Variant v, {
    Size size = _size,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
        noticeSound: FakeNoticeSound(),
        initialMode: v.mode,
        initialSize: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> settle(WidgetTester tester) async {
    // Not pumpAndSettle: the alarm and MOB screens keep moving.
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> emit(
    WidgetTester tester,
    PluginEventKind kind, {
    String? draft,
  }) async {
    api.emitPluginEvent(
      PluginEventDto(
        kind: kind,
        draft: draft,
        extensions: const [],
        names: const [],
      ),
    );
    await settle(tester);
  }

  /// What the engine sends for a draft made right after a press.
  Future<void> fromPress(WidgetTester tester, [DraftDto? draft]) async {
    final d = draft ?? _draft();
    api.draftList = [d, ...api.draftList];
    await emit(tester, PluginEventKind.draftsChanged);
    await emit(tester, PluginEventKind.draftFromPress, draft: d.id);
  }

  Future<void> openPanel(WidgetTester tester) async {
    final menu = find.byKey(const Key('menuButton')).hitTestable();
    if (menu.evaluate().isNotEmpty) {
      await tester.tap(menu);
      await tester.pumpAndSettle();
    }
    final row = find.byKey(const Key('menuExtra_$ringsId/$_panel'));
    await tester.ensureVisible(row);
    await tester.pumpAndSettle();
    await tester.tap(row);
    await tester.pumpAndSettle();
  }

  for (final v in _sizes) {
    group(v.density.name, () {
      void both(String name, Future<void> Function(WidgetTester) body) {
        testWidgets(name, (tester) async {
          if (v.linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          }
          try {
            await body(tester);
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }

      both('a draft from a press opens its sheet', (tester) async {
        await start(tester, v);
        await fromPress(tester);
        expect(find.byKey(_sheet), findsOneWidget);
        expect(find.byKey(const Key('draftOnChart')), findsOneWidget);
        // Only opened: nothing is approved.
        expect(api.approvedDrafts, isEmpty);
      });

      both('a draft that no press made waits in the strip', (tester) async {
        await start(tester, v);
        api.draftList = [_draft()];
        await emit(tester, PluginEventKind.draftsChanged);
        expect(find.byKey(_strip), findsOneWidget);
        expect(find.byKey(_sheet), findsNothing);
      });

      both('a second one does not stack on the first', (tester) async {
        await start(tester, v);
        await fromPress(tester);
        await fromPress(tester, _draft(id: 'd2'));
        expect(find.byKey(_sheet), findsOneWidget);
        await tester.tap(find.byKey(const Key('draftDismiss')));
        await tester.pumpAndSettle();
        expect(find.byKey(_sheet), findsNothing);
        expect(find.textContaining('d2'), findsOneWidget);
        // The next press opens again.
        await fromPress(tester, _draft(id: 'd3'));
        expect(find.byKey(_sheet), findsOneWidget);
      });

      group('not over', () {
        Future<void> waits(WidgetTester tester) async {
          await fromPress(tester);
          expect(find.byKey(_sheet), findsNothing);
          expect(find.byKey(const Key('draftOnChart')), findsNothing);
          expect(api.draftPointRequests, isEmpty);
        }

        /// The chart is free again: it stays in the strip.
        Future<void> still(WidgetTester tester) async {
          await settle(tester);
          expect(find.byKey(_sheet), findsNothing);
          expect(find.byKey(_strip), findsOneWidget);
        }

        both('an alarm', (tester) async {
          api.boat = true;
          const boat = LatLonDto(lat: 15.4, lon: 73.8);
          api.config = const AnchorConfigDto(anchor: boat, radiusM: 40);
          await start(tester, v);
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.dragging,
              isAlarm: true,
              distanceM: 87,
            ),
          );
          await settle(tester);
          expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
          await waits(tester);
          expect(find.byKey(const Key('alarmScreen')), findsOneWidget);
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.disarmed,
              isAlarm: false,
            ),
          );
          await still(tester);
        });

        both('man overboard', (tester) async {
          await start(tester, v);
          api.markMob();
          await settle(tester);
          await waits(tester);
          expect(find.byKey(const Key('mobScreen')), findsOneWidget);
          api.emitMob(
            const MobStateDto(
              active: false,
              marks: [],
              causes: [],
              sounding: false,
              elapsedS: 0,
              tickSeq: 9,
              restored: false,
              simulatorNote: false,
            ),
          );
          await still(tester);
        });

        both('a pick', (tester) async {
          await start(tester, v);
          await openPanel(tester);
          await tester.tap(find.byKey(_pick));
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('placePickBar')), findsOneWidget);
          await waits(tester);
          await tester.tap(find.byKey(const Key('placePickCancel')));
          await still(tester);
        });

        both('another page', (tester) async {
          await start(tester, v);
          await tester.tap(find.byKey(const Key('menuButton')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('menuPlace_settings')));
          await tester.pumpAndSettle();
          await waits(tester);
          await tester.pageBack();
          await tester.pumpAndSettle();
          await still(tester);
        });

        both('a route edit', (tester) async {
          await start(tester, v);
          await tester.tap(find.byKey(const Key('menuButton')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('menuNewRoute')));
          await tester.pumpAndSettle();
          await waits(tester);
          await tester.tap(find.byKey(const Key('cancelEditButton')));
          await still(tester);
        });
      });

      both('MOB pressed while the sheet opens stays on top', (tester) async {
        await start(tester, v);
        final gate = api.draftPointsGate = Completer<void>();
        await fromPress(tester);
        expect(api.draftPointRequests, ['d1']);
        api.markMob();
        await settle(tester);
        gate.complete();
        await settle(tester);
        expect(find.byKey(_sheet), findsNothing);
        expect(find.byKey(const Key('draftOnChart')), findsNothing);
        expect(
          find.byKey(const Key('mobScreen')).hitTestable(),
          findsOneWidget,
        );
        expect(find.byKey(_strip), findsOneWidget);
      });

      for (final size in [_size, _wide]) {
        both('Approve says Route saved, Open shows Routes '
            '(${size.width.round()} wide)', (tester) async {
          await start(tester, v, size: size);
          // The press was in the plugin's panel, which is still open.
          await openPanel(tester);
          await fromPress(tester);
          await tester.tap(find.byKey(const Key('draftApprove')));
          await tester.pumpAndSettle();
          expect(api.approvedDrafts, ['d1']);
          expect(find.text('Route saved'), findsOneWidget);
          final open = find.widgetWithText(TextButton, 'Open');
          expect(open.hitTestable(), findsOneWidget);
          final floor = v.floor;
          expect(tester.getSize(open).height, greaterThanOrEqualTo(floor));
          await tester.tap(open);
          await tester.pumpAndSettle();
          expect(find.byType(RoutesScreen), findsOneWidget);
          // Saved, not followed.
          expect(api.activeId, isNull);
        });
      }

      for (final mode in ColourModeDto.values) {
        both('360 px and text at 200 %: Open is in reach (${mode.name})', (
          tester,
        ) async {
          tester.platformDispatcher.textScaleFactorTestValue = 2;
          addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
          await start(
            tester,
            Variant(v.density, v.linux, mode),
            size: const Size(360, 700),
          );
          // The chart itself overflows at this width and text size before
          // any draft comes: not this flow's, so it is set aside here.
          tester.takeException();
          await fromPress(tester);
          await tester.ensureVisible(find.byKey(const Key('draftApprove')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('draftApprove')));
          await tester.pumpAndSettle();
          final open = find.widgetWithText(TextButton, 'Open');
          expect(open.hitTestable(), findsOneWidget);
          final r = tester.getRect(open);
          expect(r.height, greaterThanOrEqualTo(v.floor));
          expect(r.left, greaterThanOrEqualTo(0));
          expect(r.right, lessThanOrEqualTo(360));
          expect(
            find.byKey(const Key('mobButton')).hitTestable(),
            findsOneWidget,
          );
          expect(tester.takeException(), isNull);
        });
      }

      group('a route saved by one press', () {
        /// The plugin's panel with one button.
        void button({required bool saves}) {
          api.panels[(ringsId, _panel)] = _node(
            'root',
            UiKindDto.column,
            children: [
              _node(
                'save',
                UiKindDto.button,
                label: 'Save as route',
                hints: [
                  if (saves) const UiHintDto(name: 'saves', value: 'route'),
                ],
              ),
            ],
          );
        }

        /// What the engine sends for a route its save press made.
        Future<void> toSave(WidgetTester tester) async {
          api.draftList = [_draft(), ...api.draftList];
          await emit(tester, PluginEventKind.draftToSave, draft: 'd1');
        }

        final undo = find.widgetWithText(TextButton, 'Undo');

        both('a button with the hint sends the label shown', (tester) async {
          button(saves: true);
          await start(tester, v);
          await openPanel(tester);
          await tester.tap(find.byKey(const Key('panelButton_save')));
          await tester.pumpAndSettle();
          expect(api.saveActions, [
            (
              plugin: ringsId,
              panel: _panel,
              node: 'save',
              label: 'Save as route',
            ),
          ]);
          expect(api.uiActions, isEmpty);
        });

        both('a button without it is an ordinary press', (tester) async {
          button(saves: false);
          await start(tester, v);
          await openPanel(tester);
          await tester.tap(find.byKey(const Key('panelButton_save')));
          await tester.pumpAndSettle();
          expect(api.saveActions, isEmpty);
          expect(api.uiActions.single.action.kind, UiActionKind.press);
        });

        for (final size in [_size, _wide]) {
          both('saves at once, says so, and Undo takes it back '
              '(${size.width.round()} wide)', (tester) async {
            button(saves: true);
            await start(tester, v, size: size);
            await openPanel(tester);
            await toSave(tester);
            expect(api.savedDrafts, ['d1']);
            expect(find.byKey(_sheet), findsNothing);
            expect(find.byKey(_strip), findsNothing);
            expect(find.text('Route saved'), findsOneWidget);
            expect(find.text('Open'), findsNothing);
            expect(undo.hitTestable(), findsOneWidget);
            expect(tester.getSize(undo).height, greaterThanOrEqualTo(v.floor));
            await tester.tap(undo);
            await tester.pumpAndSettle();
            expect(api.undoneDrafts, ['d1']);
          });
        }

        both('saves from another page too', (tester) async {
          await start(tester, v);
          await tester.tap(find.byKey(const Key('menuButton')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('menuPlace_settings')));
          await tester.pumpAndSettle();
          await toSave(tester);
          expect(api.savedDrafts, ['d1']);
          expect(find.text('Route saved'), findsOneWidget);
        });

        both('saves during man overboard, clear of its button', (tester) async {
          await start(tester, v);
          api.markMob();
          await settle(tester);
          await toSave(tester);
          expect(api.savedDrafts, ['d1']);
          expect(
            find.byKey(const Key('mobScreen')).hitTestable(),
            findsOneWidget,
          );
          expect(tester.takeException(), isNull);
        });

        both('the message goes after 8 seconds', (tester) async {
          await start(tester, v);
          await toSave(tester);
          await tester.pump(const Duration(seconds: 6));
          expect(find.text('Route saved'), findsOneWidget);
          await tester.pump(const Duration(seconds: 3));
          await tester.pumpAndSettle();
          expect(find.text('Route saved'), findsNothing);
        });

        both('a refused Undo says why', (tester) async {
          await start(tester, v);
          await toSave(tester);
          api.undoSavedError = const BridgeError(
            kind: BridgeErrorKind.invalidInput,
            message: 'This route is being followed.',
          );
          await tester.tap(undo);
          await tester.pumpAndSettle();
          expect(find.text('This route is being followed.'), findsOneWidget);
          expect(api.undoneDrafts, isEmpty);
        });

        both('a failed save says why and leaves it in the strip', (
          tester,
        ) async {
          button(saves: true);
          await start(tester, v);
          await openPanel(tester);
          api.savePressedError = const BridgeError(
            kind: BridgeErrorKind.invalidInput,
            message: 'The disk is full',
          );
          await toSave(tester);
          // Not under the panel's sheet.
          expect(find.text('The disk is full').hitTestable(), findsOneWidget);
          expect(find.text('Route saved'), findsNothing);
          expect(find.byKey(_strip).hitTestable(), findsOneWidget);
          expect(find.byKey(_sheet), findsNothing);
        });
      });

      both('marks say Approved, with nothing to open', (tester) async {
        await start(tester, v);
        await fromPress(tester, _draft(kind: DraftKindDto.marks));
        await tester.tap(find.byKey(const Key('draftApprove')));
        await tester.pumpAndSettle();
        expect(find.text('Approved'), findsOneWidget);
        expect(find.text('Open'), findsNothing);
      });
    });
  }
}

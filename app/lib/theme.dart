// SPDX-License-Identifier: GPL-3.0-or-later

/// Colours for the three chart colour modes. Night is red on black with no
/// white anywhere, Material defaults included, to keep night vision.
library;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'engine/engine_api.dart';
import 'settings/ui_prefs.dart';

/// Night red, as in the brief.
const nightRed = Color(0xFFB00000);
const _black = Color(0xFF000000);

/// Chart-screen colours that Material has no slot for.
@immutable
class DhruvaColors extends ThemeExtension<DhruvaColors> {
  const DhruvaColors({
    required this.boat,
    required this.boatOutline,
    required this.panel,
    required this.stale,
    required this.bannerBackground,
    required this.bannerText,
    required this.warning,
    required this.mob,
    required this.onMob,
    required this.alarmBackground,
    required this.alarmText,
    required this.alarmButtonBackground,
    required this.alarmButtonText,
    required this.alarmSilenceBackground,
    required this.alarmSilenceText,
    required this.tideCurve,
    required this.tideFill,
    required this.tideNow,
    required this.tideMarker,
    required this.tideMarkerOutline,
    required this.tidePast,
    required this.currentMarker,
    this.filledButtons = true,
    this.shore = ShoreColours.day,
  });

  /// Boat icon fill and outline.
  final Color boat;
  final Color boatOutline;

  /// Background behind the instrument numbers.
  final Color panel;

  /// A value that is no longer current (the last position), on [panel].
  /// Quieter than the text, but still read easily. Night keeps the full
  /// red: a dimmer one would be too faint.
  final Color stale;

  /// SIMULATOR banner.
  final Color bannerBackground;
  final Color bannerText;

  /// Cautions that are not alarms (for example a compass that may be
  /// unreliable). Night uses a brighter red, never another hue.
  final Color warning;

  /// The man-overboard button: its disc, and the symbol and ring on it.
  final Color mob;
  final Color onMob;

  /// The full-screen MOB alarm: its ground and text, and its buttons. Day
  /// and dusk are light on red; Night is red on black, with no white.
  final Color alarmBackground;
  final Color alarmText;
  final Color alarmButtonBackground;
  final Color alarmButtonText;

  /// The filled Silence button on the MOB alarm block.
  final Color alarmSilenceBackground;
  final Color alarmSilenceText;

  /// Tides: the graph's curve, the area under it and the "now" line;
  /// the tide marker on the chart and its outline; the current arrow.
  final Color tideCurve;
  final Color tideFill;
  final Color tideNow;
  final Color tideMarker;
  final Color tideMarkerOutline;

  /// Events already past, in the tide sheet: greyed, still readable.
  final Color tidePast;
  final Color currentMarker;

  /// Main buttons are filled. False at Night, where filled red is for
  /// MOB only, so a main button is outlined instead.
  final bool filledButtons;

  /// Depths: the picture of the shore and its colour boxes.
  final ShoreColours shore;

  @override
  DhruvaColors copyWith() => this;

  @override
  DhruvaColors lerp(DhruvaColors? other, double t) {
    if (other == null) return this;
    return DhruvaColors(
      boat: Color.lerp(boat, other.boat, t)!,
      boatOutline: Color.lerp(boatOutline, other.boatOutline, t)!,
      panel: Color.lerp(panel, other.panel, t)!,
      stale: Color.lerp(stale, other.stale, t)!,
      bannerBackground: Color.lerp(
        bannerBackground,
        other.bannerBackground,
        t,
      )!,
      bannerText: Color.lerp(bannerText, other.bannerText, t)!,
      warning: Color.lerp(warning, other.warning, t)!,
      mob: Color.lerp(mob, other.mob, t)!,
      onMob: Color.lerp(onMob, other.onMob, t)!,
      alarmBackground: Color.lerp(alarmBackground, other.alarmBackground, t)!,
      alarmText: Color.lerp(alarmText, other.alarmText, t)!,
      alarmButtonBackground: Color.lerp(
        alarmButtonBackground,
        other.alarmButtonBackground,
        t,
      )!,
      alarmButtonText: Color.lerp(alarmButtonText, other.alarmButtonText, t)!,
      alarmSilenceBackground: Color.lerp(
        alarmSilenceBackground,
        other.alarmSilenceBackground,
        t,
      )!,
      alarmSilenceText: Color.lerp(
        alarmSilenceText,
        other.alarmSilenceText,
        t,
      )!,
      tideCurve: Color.lerp(tideCurve, other.tideCurve, t)!,
      tideFill: Color.lerp(tideFill, other.tideFill, t)!,
      tideNow: Color.lerp(tideNow, other.tideNow, t)!,
      tideMarker: Color.lerp(tideMarker, other.tideMarker, t)!,
      tidePast: Color.lerp(tidePast, other.tidePast, t)!,
      tideMarkerOutline: Color.lerp(
        tideMarkerOutline,
        other.tideMarkerOutline,
        t,
      )!,
      currentMarker: Color.lerp(currentMarker, other.currentMarker, t)!,
      filledButtons: t < 0.5 ? filledButtons : other.filledButtons,
      shore: t < 0.5 ? shore : other.shore,
    );
  }
}

/// The S-52 colours of land, the four water depths and the depth contour,
/// from crates/dhruva-s52/data/chartsymbols.xml (LANDA, DEPVS, DEPMS, DEPMD,
/// DEPDW, DEPSC). The bridge gives the colours only by number, so the app
/// keeps these by name.
@immutable
class ShoreColours {
  const ShoreColours({
    required this.land,
    required this.veryShallow,
    required this.mediumShallow,
    required this.mediumDeep,
    required this.deep,
    required this.contour,
  });

  static const day = ShoreColours(
    land: Color(0xFFC9B97A),
    veryShallow: Color(0xFF73B6EF),
    mediumShallow: Color(0xFF98C5F2),
    mediumDeep: Color(0xFFBAD5E1),
    deep: Color(0xFFD4EAEE),
    contour: Color(0xFF525A5C),
  );

  static const dusk = ShoreColours(
    land: Color(0xFF2C291B),
    veryShallow: Color(0xFF16232F),
    mediumShallow: Color(0xFF151B21),
    mediumDeep: Color(0xFF0C0E0F),
    deep: Color(0xFF070707),
    contour: Color(0xFF363C3D),
  );

  // The areas are Dhruva's own night colours (dhruva-s52, colours.rs), not
  // the file's, and the contour is as bright as the chart draws it.
  static const night = ShoreColours(
    land: Color(0xFF261D11),
    veryShallow: Color(0xFF0E2644),
    mediumShallow: Color(0xFF0A1B2F),
    mediumDeep: Color(0xFF07101A),
    deep: Color(0xFF040507),
    contour: Color(0xFF6C7878),
  );

  final Color land;
  final Color veryShallow;
  final Color mediumShallow;
  final Color mediumDeep;
  final Color deep;
  final Color contour;
}

/// Control sizes for the Size setting. Comfortable is the touch-first
/// size; Compact gives the chart more room on a laptop. No tap target in
/// either is under 40, and instrument numerals never go below 40.
@immutable
class DhruvaSizes extends ThemeExtension<DhruvaSizes> {
  const DhruvaSizes._({
    required this.density,
    required this.icon,
    required this.fab,
    required this.fabIcon,
    required this.tile,
    required this.button,
    required this.buttonMinWidth,
    required this.smallButton,
    required this.bigButton,
    required this.shortScreen,
    required this.lowFreeHeight,
    required this.stripMin,
    required this.bannerMin,
    required this.stripTextMax,
    required this.numeral,
    required this.instrumentLabel,
    required this.instrumentPadV,
    required this.instrumentSpacing,
    required this.treeRow,
    required this.treeIndent,
    required this.chartListItem,
    required this.sheetRow,
    required this.sheetWidth,
    required this.draftMarker,
    required this.mapButtonGap,
    required this.pickRadius,
    required this.sheetMaxScreenFraction,
    required this.chartCardMaxWidth,
    required this.chartCardRowWidth,
    required this.chartCardMinWidth,
    required this.chartCardRadius,
    required this.chartCardBorder,
    required this.placeMenuWidth,
    required this.chartButtonWidth,
    required this.chartButtonsFloor,
    required this.offsetLabelWidth,
    required this.offsetFieldWidth,
    required this.outlineWidth,
    required this.gapSmall,
    required this.gap,
    required this.gapLarge,
    required this.noteBorder,
    required this.mobButton,
    required this.dialogRadius,
    required this.dialogMaxWidth,
    required this.dialogComfortWidth,
    required this.dialogLeastWidth,
    required this.dialogLeastHeight,
    required this.sidebarWidth,
    required this.sidebarFoldedWidth,
    required this.alarmButton,
    required this.mobNumeral,
    required this.mobArrow,
    required this.mobArrowSounding,
    required this.mobArrowLarge,
    required this.mobFigure,
    required this.mobDrawingFloor,
    required this.mobFiguresWidth,
    required this.mobStripMaxHeight,
    required this.tideMarker,
    required this.tideGraphHeight,
    required this.tideGraphMin,
    required this.tideGraphShare,
    required this.tideEventText,
    required this.tideNowText,
    required this.tideNowUnit,
    required this.tidePanelWidth,
    required this.tideColumnsMin,
    required this.pagePad,
    required this.sectionGap,
    required this.noticePad,
    required this.noticeBorder,
    required this.noticeRadius,
    required this.rowPadV,
    required this.squeezedButton,
    required this.tapFloor,
    required this.timeBarHeight,
    required this.timeBarButton,
    required this.shortGap,
    required this.pageHeaderPad,
    required this.textButtonPadH,
    required this.shortPad,
    required this.creditText,
    required this.shortErrorPad,
    required this.shortNotesMax,
    required this.squeezedGap,
    required this.clusterBadge,
    required this.clusterCellPx,
    required this.sideStripWidth,
    required this.sideStripMin,
    required this.sideMobMax,
    required this.sideStripsBelow,
    required this.sideChartMin,
    required this.sideChartFloor,
    required this.sidebarShortBelow,
    required this.instrumentFloor,
    required this.followLineWidth,
    required this.followColumnWidth,
    required this.panelWidth,
    required this.messageMaxWidth,
    required this.jobChipWidth,
    required this.draftStripMin,
    required this.noticeMin,
    required this.packOutline,
    required this.mapPreviewHeight,
    required this.dashOn,
    required this.dashOff,
    required this.editCancelWidth,
    required this.editDoneWidth,
    required this.editSideWidth,
    required this.editTextMaxScreenFraction,
    required this.legendSwatchGap,
    required this.legendBarWidth,
    required this.markStaff,
    required this.markBarb,
    required this.markGap,
    required this.markPennant,
    required this.markCalm,
    required this.markLine,
    required this.markSpacing,
    required this.sliderTrackWidth,
    required this.sliderNowWidth,
    required this.sliderTickWidth,
    required this.sliderLabelInset,
    required this.sliderDotGap,
    required this.depthPictureWidth,
    required this.depthFieldWidth,
    required this.packStillMapHeight,
    required this.anchorDrawing,
    required this.anchorDrawingMin,
    required this.anchorColumnsMin,
    required this.anchorPickBeside,
    required this.choiceColumn,
    required this.anchorText,
    required this.anchorSmallText,
    required this.soundStripMin,
    required this.sliderThumbRadius,
    required this.chartPanelMinWidth,
    required this.chartPanelTopGap,
    required this.chartPanelGrip,
    required this.stripBesideMin,
    required this.chartLeastHeight,
  });

  static const comfortable = DhruvaSizes._(
    density: UiDensity.comfortable,
    icon: 32,
    fab: 64,
    fabIcon: 34,
    tile: 64,
    button: 56,
    buttonMinWidth: 96,
    smallButton: 48,
    bigButton: 64,
    shortScreen: 480,
    lowFreeHeight: 320,
    stripMin: 56,
    bannerMin: 48,
    stripTextMax: 220,
    numeral: 44,
    instrumentLabel: 18,
    instrumentPadV: 6,
    instrumentSpacing: 24,
    treeRow: 56,
    treeIndent: 24,
    chartListItem: 96,
    sheetRow: 56,
    sheetWidth: 640,
    draftMarker: 16,
    mapButtonGap: 16,
    pickRadius: 24,
    sheetMaxScreenFraction: 0.6,
    chartCardMaxWidth: 440,
    chartCardRowWidth: 360,
    chartCardMinWidth: 160,
    chartCardRadius: 14,
    chartCardBorder: 2,
    placeMenuWidth: 264,
    chartButtonWidth: 176,
    chartButtonsFloor: 420,
    offsetLabelWidth: 72,
    offsetFieldWidth: 120,
    outlineWidth: 4,
    gapSmall: 8,
    gap: 12,
    gapLarge: 16,
    noteBorder: 3,
    mobButton: 64,
    dialogRadius: 28,
    dialogMaxWidth: 560,
    dialogComfortWidth: 400,
    dialogLeastWidth: 240,
    dialogLeastHeight: 240,
    sidebarWidth: 360,
    sidebarFoldedWidth: 96,
    alarmButton: 56,
    mobNumeral: 64,
    mobArrow: 140,
    mobArrowSounding: 112,
    mobArrowLarge: 320,
    mobFigure: 48,
    mobDrawingFloor: 64,
    mobFiguresWidth: 300,
    mobStripMaxHeight: 280,
    tideMarker: 48,
    tideGraphHeight: 220,
    tideGraphMin: 120,
    tideGraphShare: 0.22,
    tideEventText: 22,
    tideNowText: 46,
    tideNowUnit: 20,
    tidePanelWidth: 420,
    tideColumnsMin: 480,
    pagePad: 16,
    sectionGap: 24,
    noticePad: 16,
    noticeBorder: 3,
    noticeRadius: 8,
    rowPadV: 4,
    squeezedButton: 48,
    tapFloor: 48,
    timeBarHeight: 92,
    timeBarButton: 48,
    shortGap: 2,
    pageHeaderPad: 8,
    textButtonPadH: 12,
    shortPad: 6,
    creditText: 10,
    shortErrorPad: 4,
    shortNotesMax: 24,
    squeezedGap: 8,
    clusterBadge: 56,
    clusterCellPx: 64,
    sideStripWidth: 240,
    sideStripMin: 200,
    sideMobMax: 360,
    sideStripsBelow: 560,
    sideChartMin: 280,
    sideChartFloor: 160,
    sidebarShortBelow: 360,
    instrumentFloor: 80,
    followLineWidth: 360,
    followColumnWidth: 358,
    panelWidth: 420,
    messageMaxWidth: 560,
    jobChipWidth: 340,
    draftStripMin: 56,
    noticeMin: 48,
    packOutline: 2,
    mapPreviewHeight: 280,
    dashOn: 12,
    dashOff: 8,
    editCancelWidth: 110,
    editDoneWidth: 140,
    editSideWidth: 144,
    editTextMaxScreenFraction: 0.13,
    legendSwatchGap: 4,
    legendBarWidth: 190,
    markStaff: 26,
    markBarb: 10.5,
    markGap: 4.2,
    markPennant: 5,
    markCalm: 4,
    markLine: 1.7,
    markSpacing: 54,
    sliderTrackWidth: 3,
    sliderNowWidth: 2,
    sliderTickWidth: 1,
    sliderLabelInset: 1,
    sliderDotGap: 9,
    depthPictureWidth: 480,
    depthFieldWidth: 80,
    packStillMapHeight: 160,
    anchorDrawing: 360,
    anchorDrawingMin: 96,
    anchorColumnsMin: 600,
    anchorPickBeside: 300,
    choiceColumn: 480,
    anchorText: 20,
    anchorSmallText: 16,
    soundStripMin: 72,
    sliderThumbRadius: 10,
    chartPanelMinWidth: 320,
    chartPanelTopGap: 44,
    chartPanelGrip: 24,
    stripBesideMin: 240,
    chartLeastHeight: 96,
  );

  static const compact = DhruvaSizes._(
    density: UiDensity.compact,
    icon: 24,
    fab: 40,
    fabIcon: 24,
    tile: 48,
    button: 40,
    buttonMinWidth: 64,
    smallButton: 40,
    bigButton: 48,
    shortScreen: 480,
    lowFreeHeight: 320,
    stripMin: 40,
    bannerMin: 40,
    stripTextMax: 200,
    numeral: 40,
    instrumentLabel: 14,
    instrumentPadV: 2,
    instrumentSpacing: 16,
    treeRow: 44,
    treeIndent: 16,
    chartListItem: 72,
    sheetRow: 44,
    sheetWidth: 640,
    draftMarker: 12,
    mapButtonGap: 8,
    pickRadius: 20,
    sheetMaxScreenFraction: 0.6,
    chartCardMaxWidth: 400,
    chartCardRowWidth: 320,
    chartCardMinWidth: 140,
    chartCardRadius: 10,
    chartCardBorder: 2,
    placeMenuWidth: 232,
    chartButtonWidth: 148,
    chartButtonsFloor: 360,
    offsetLabelWidth: 64,
    offsetFieldWidth: 104,
    outlineWidth: 3,
    gapSmall: 4,
    gap: 8,
    gapLarge: 12,
    noteBorder: 2,
    mobButton: 48,
    dialogRadius: 28,
    dialogMaxWidth: 560,
    dialogComfortWidth: 400,
    dialogLeastWidth: 240,
    dialogLeastHeight: 240,
    sidebarWidth: 300,
    sidebarFoldedWidth: 76,
    alarmButton: 56,
    mobNumeral: 48,
    mobArrow: 140,
    mobArrowSounding: 96,
    mobArrowLarge: 280,
    mobFigure: 40,
    mobDrawingFloor: 56,
    mobFiguresWidth: 260,
    mobStripMaxHeight: 200,
    tideMarker: 40,
    tideGraphHeight: 160,
    tideGraphMin: 120,
    tideGraphShare: 0.22,
    tideEventText: 16,
    tideNowText: 40,
    tideNowUnit: 18,
    tidePanelWidth: 360,
    tideColumnsMin: 480,
    pagePad: 12,
    sectionGap: 16,
    noticePad: 12,
    noticeBorder: 2,
    noticeRadius: 6,
    rowPadV: 2,
    squeezedButton: 40,
    tapFloor: 40,
    timeBarHeight: 74,
    timeBarButton: 40,
    shortGap: 2,
    pageHeaderPad: 8,
    textButtonPadH: 12,
    shortPad: 6,
    creditText: 10,
    shortErrorPad: 4,
    shortNotesMax: 24,
    squeezedGap: 6,
    clusterBadge: 44,
    clusterCellPx: 52,
    sideStripWidth: 240,
    sideStripMin: 200,
    sideMobMax: 360,
    sideStripsBelow: 480,
    sideChartMin: 240,
    sideChartFloor: 128,
    sidebarShortBelow: 300,
    instrumentFloor: 72,
    followLineWidth: 300,
    followColumnWidth: 300,
    panelWidth: 360,
    messageMaxWidth: 480,
    jobChipWidth: 300,
    draftStripMin: 40,
    noticeMin: 40,
    packOutline: 1.5,
    mapPreviewHeight: 220,
    dashOn: 9,
    dashOff: 6,
    editCancelWidth: 110,
    editDoneWidth: 140,
    editSideWidth: 128,
    editTextMaxScreenFraction: 0.13,
    legendSwatchGap: 4,
    legendBarWidth: 190,
    markStaff: 24,
    markBarb: 9.5,
    markGap: 3.8,
    markPennant: 4.6,
    markCalm: 3.5,
    markLine: 1.5,
    markSpacing: 56,
    sliderTrackWidth: 3,
    sliderNowWidth: 2,
    sliderTickWidth: 1,
    sliderLabelInset: 1,
    sliderDotGap: 8,
    depthPictureWidth: 420,
    depthFieldWidth: 64,
    packStillMapHeight: 130,
    anchorDrawing: 320,
    anchorDrawingMin: 96,
    anchorColumnsMin: 600,
    anchorPickBeside: 300,
    choiceColumn: 480,
    anchorText: 18,
    anchorSmallText: 14,
    soundStripMin: 72,
    sliderThumbRadius: 10,
    chartPanelMinWidth: 300,
    chartPanelTopGap: 32,
    chartPanelGrip: 20,
    stripBesideMin: 240,
    chartLeastHeight: 96,
  );

  static DhruvaSizes forDensity(UiDensity d) => switch (d) {
    UiDensity.comfortable => comfortable,
    UiDensity.compact => compact,
  };

  /// The sizes in [context]'s theme; Comfortable if the theme has none.
  static DhruvaSizes of(BuildContext context) =>
      Theme.of(context).extension<DhruvaSizes>() ?? comfortable;

  final UiDensity density;
  final double icon;
  final double fab;
  final double fabIcon;

  /// List rows and settings rows.
  final double tile;

  /// Buttons and the Back button: height, and a dialog button's width.
  final double button;
  final double buttonMinWidth;

  /// Buttons inside list rows (routes, tracks).
  final double smallButton;

  /// The main button of a bar (route editing Done).
  final double bigButton;

  /// A screen shorter than this (a phone held sideways) is short: the menu
  /// puts the place rows first, so they are in view.
  final double shortScreen;

  /// Less height than this left above the keyboard is low (see
  /// `isLowFree`): a phone on its side, typing.
  final double lowFreeHeight;

  /// Minimum heights of the anchor strip and the GPS-off banner.
  final double stripMin;
  final double bannerMin;

  /// The widest a strip's words go beside its button; the button goes under
  /// them where both do not fit.
  final double stripTextMax;

  /// Instrument strip.
  final double numeral;
  final double instrumentLabel;
  final double instrumentPadV;
  final double instrumentSpacing;

  /// A row of the chart group's folder tree, and the indent per level.
  final double treeRow;
  final double treeIndent;

  /// One chart in the chart list (Settings, Charts): name, kind and scale,
  /// folder.
  final double chartListItem;

  /// A row of a choice sheet (the chart sheet).
  final double sheetRow;

  /// The widest a bottom sheet grows, as Material's own.
  final double sheetWidth;

  /// The circle that marks a point of a plugin's draft on the chart.
  final double draftMarker;

  /// Space between the map buttons, and between their columns.
  final double mapButtonGap;

  /// How far from a tap on the chart (logical px) an object still counts
  /// as tapped.
  final double pickRadius;

  /// The tallest a list sheet over the chart grows, as a fraction of the
  /// screen height, so the strips and the SIMULATOR banner above it stay
  /// in view; a longer list scrolls inside it.
  final double sheetMaxScreenFraction;

  /// The "No charts yet" card on the chart: its widest, the width from which
  /// its words and buttons share a row (grows with the text size), the
  /// narrowest it is shown at, and its corner and outline.
  final double chartCardMaxWidth;
  final double chartCardRowWidth;
  final double chartCardMinWidth;
  final double chartCardRadius;
  final double chartCardBorder;

  /// The menu at the pointer on the chart.
  final double placeMenuWidth;

  /// A button on the chart is this wide.
  final double chartButtonWidth;

  /// A chart lower than this has no buttons: they are the first to go.
  final double chartButtonsFloor;

  /// The CM93 offset sheet: the East/North label and number field widths,
  /// and the line width of the area outline on the chart.
  final double offsetLabelWidth;
  final double offsetFieldWidth;
  final double outlineWidth;

  /// Spacing between and around controls: small, normal, large.
  final double gapSmall;
  final double gap;
  final double gapLarge;

  /// The width of the border round a note or caution box.
  final double noteBorder;

  /// The man-overboard button: round, and its whole area is the hold target.
  final double mobButton;

  /// A dialog's corner, as Flutter's own.
  final double dialogRadius;

  /// Dialogs (see `showClearDialog`): the widest one; the room beside the
  /// MOB button that is comfortable for one; and the least width and height
  /// that still do. Widths and heights include the space round the dialog.
  final double dialogMaxWidth;
  final double dialogComfortWidth;
  final double dialogLeastWidth;
  final double dialogLeastHeight;

  /// Width of the sidebar on a wide window, and folded to icons.
  final double sidebarWidth;
  final double sidebarFoldedWidth;

  /// The main button of an alarm screen (MOB Silence): 56 in both sizes.
  final double alarmButton;

  /// The bearing, distance and elapsed numbers on the MOB screen.
  final double mobNumeral;

  /// The MOB screen's arrow to the target: its width and height.
  final double mobArrow;

  /// The smaller arrow while the alarm sounds, so the figures and the
  /// alarm block fit on a phone.
  final double mobArrowSounding;

  /// The MOB screen's arrow ring in a large window.
  final double mobArrowLarge;

  /// The bearing and distance numbers on the MOB screen.
  final double mobFigure;

  /// The MOB screen's drawing shrinks to make room for the figures; below
  /// this it is left out and only its words stay. Grows with the text.
  final double mobDrawingFloor;

  /// The room the MOB figures need to stand beside the drawing, at text 100 %.
  final double mobFiguresWidth;

  /// The tallest the MOB strip grows; more lines scroll inside it, so the
  /// strip never pushes the chart or the MOB button off a short screen.
  final double mobStripMaxHeight;

  /// Tides: a station marker's tap box, the graph's height, the event
  /// list's text and the side panel's width.
  final double tideMarker;
  final double tideGraphHeight;

  /// In the panel over the chart the curve takes no more of the screen's
  /// height than this share, so that some chart stays; never under the least.
  final double tideGraphMin;
  final double tideGraphShare;
  final double tideEventText;

  /// The height or speed now, large, and its unit, in the tide sheet.
  final double tideNowText;
  final double tideNowUnit;
  final double tidePanelWidth;

  /// The least width of a low tide panel with the value and the curve side
  /// by side.
  final double tideColumnsMin;

  /// Settings-style pages (Tide data): the page's padding, the gap between
  /// sections, and a notice box's padding, border and corner radius; the
  /// vertical padding of a list row. Items are spaced by [gap].
  final double pagePad;
  final double sectionGap;
  final double noticePad;
  final double noticeBorder;
  final double noticeRadius;
  final double rowPadV;

  /// The map buttons when the screen is too short for one column: the
  /// button size and the gap between them.
  final double squeezedButton;

  /// The smallest height of anything tappable, whatever the type size.
  final double tapFloor;

  /// The chart time bar: its height (the line of text and the row of
  /// buttons) and the side of its buttons.
  final double timeBarHeight;
  final double timeBarButton;

  /// Short screens (see [isShortScreen]): the gap between lines, the side
  /// padding of the MOB strip, the padding of its error line and the height
  /// of its scrolling notes.
  final double shortGap;

  /// A page header's padding (top and sides) and the gap after its Back
  /// button.
  final double pageHeaderPad;

  /// The side padding of a text button in a page header.
  final double textButtonPadH;
  final double shortPad;

  /// The chart credit: as small as stays readable.
  final double creditText;
  final double shortErrorPad;
  final double shortNotesMax;
  final double squeezedGap;

  /// A cluster of marks on the chart: the badge's diameter (also its tap
  /// target) and the cell, in px, the engine groups marks in.
  final double clusterBadge;
  final double clusterCellPx;

  /// Short, wide screens (a phone on its side, see [stripsBeside]): the
  /// safety strips and the SIMULATOR banner go in a column of this width
  /// beside the chart, instead of across its top. They go there when the
  /// screen is under [sideStripsBelow] tall and leaves the chart at least
  /// [sideChartMin] wide. Each column widens until its strips fit the
  /// height: the chart page's while the chart keeps [sideChartFloor] (room
  /// for the map buttons), the MOB strip's (which holds the most lines) up
  /// to [sideMobMax].
  final double sideStripWidth;

  /// The narrowest the chart page's strip column goes, when the window is
  /// so narrow that the chart would otherwise leave no room for the MOB
  /// button (with the system's insets). The strips get taller, never cut.
  final double sideStripMin;
  final double sideMobMax;
  final double sideStripsBelow;
  final double sideChartMin;
  final double sideChartFloor;

  /// A sidebar shorter than this has no room for Fold at the bottom under
  /// the place: it goes beside MOB and Centre.
  final double sidebarShortBelow;

  /// The least height the instrument strip keeps (its first row of
  /// numbers, whole, with no cue over it) when the safety strips want more room than the screen has.
  /// The strips come first: the instruments then scroll in what is left.
  final double instrumentFloor;

  /// The follow line's width, left of the numbers on a wide window.
  final double followLineWidth;

  /// The column at the right of a phone on its side while a route is
  /// followed: the time, the route and the figures.
  final double followColumnWidth;

  /// Plugins: the width of a plugin panel beside the chart, the least
  /// height of the drafts strip and of a plugin notice.
  final double panelWidth;

  /// A message on a wide window is as wide as its words need, up to this.
  final double messageMaxWidth;
  final double draftStripMin;
  final double noticeMin;

  /// Plugins: the width of a job's chip on the chart, at most.
  final double jobChipWidth;

  /// Get charts: the line width of a pack's outline on the map, and of the
  /// selected one; the map's height above the list (it never takes more
  /// than about half the screen).
  final double packOutline;
  final double mapPreviewHeight;

  /// Dashed lines drawn on the chart (the anchor radius preview, the outline
  /// of a pack not downloaded): the dash and the gap.
  final double dashOn;
  final double dashOff;

  /// The route edit bar on the chart's foot: its Cancel and Done buttons'
  /// minimum widths.
  final double editCancelWidth;
  final double editDoneWidth;

  /// The least width of the route edit bar down the side of a phone on its
  /// side; longer labels widen it.
  final double editSideWidth;

  /// The most of the screen's height the edit bar's text above those
  /// buttons takes, but never under [bigButton] and [gap]; more (large text) scrolls,
  /// so the chart keeps its room.
  final double editTextMaxScreenFraction;

  /// A field legend: the gap between a colour box and its number.
  final double legendSwatchGap;

  /// The key of a wash: how long its bar is.
  final double legendBarWidth;

  /// Wind barbs and arrows (the wind look design §3): the staff, a full
  /// barb, the gap between barbs, a pennant, the ring of a calm, the line
  /// and how far apart they are at a whole zoom.
  final double markStaff;
  final double markBarb;
  final double markGap;
  final double markPennant;
  final double markCalm;
  final double markLine;
  final double markSpacing;

  /// The time bar's slider: the widths of its track, of the "now" mark and
  /// of the ticks, how far the names sit above its foot, and from one dot to
  /// the next where the forecast has ended.
  final double sliderTrackWidth;
  final double sliderNowWidth;
  final double sliderTickWidth;
  final double sliderLabelInset;
  final double sliderDotGap;

  /// Depths: the widest the picture of the shore grows, and the width of a
  /// depth's box.
  final double depthPictureWidth;
  final double depthFieldWidth;

  /// The map on a Download page that only shows the pack's box.
  final double packStillMapHeight;

  /// The anchor alarm screen: the largest and least side of its drawing,
  /// the width at which the figures go beside it, and the least width (at
  /// normal text) for a choice's words beside its button.
  final double anchorDrawing;
  final double anchorDrawingMin;
  final double anchorColumnsMin;
  final double anchorPickBeside;

  /// The widest the column of choices after an anchor alarm grows in a wide
  /// window.
  final double choiceColumn;

  /// The least height of the "sound may still be on" strip: its Stop is
  /// full size in every size.
  final double soundStripMin;

  /// That screen's lines and buttons, and its smaller words.
  final double anchorText;
  final double anchorSmallText;

  /// A slider's knob, from its middle to its edge: the padding that puts
  /// the knob on the page's margin at the ends.
  final double sliderThumbRadius;

  /// The panel over the chart on a narrow window: its least width beside the
  /// chart, and the chart left above it at its tallest.
  final double chartPanelMinWidth;
  final double chartPanelTopGap;

  /// The height of the handle's own strip on an upright phone. A tap or a
  /// drag on the header under it does the same, so the target is larger.
  final double chartPanelGrip;

  /// The least width the figures are laid out in beside a side panel. In
  /// less than this (a very wide panel on a small phone) they keep the whole
  /// width, and the panel lies over part of them.
  final double stripBesideMin;

  /// The height of chart that stays in view, where there is room for it,
  /// under the safety strips on a phone on its side with a panel open. The
  /// time bar goes first, then all but the first row of the figures.
  final double chartLeastHeight;

  /// The least a panel beside the chart is wide: its handle, and the fullest
  /// header's buttons (a plugin page's: Back, ⋯, MOB and Close) with their
  /// gaps.
  double get chartPanelHeaderWidth =>
      4 * tapFloor + pageHeaderPad + 2 * gap + gapSmall + mobButton;

  /// A dialog button's minimum size.
  Size get dialogButton => Size(buttonMinWidth, button);

  /// A list-row button's minimum size.
  Size get rowButton => Size(buttonMinWidth, smallButton);

  bool get isCompact => density == UiDensity.compact;

  TextStyle? pageTitle(TextTheme t) =>
      isCompact ? t.titleLarge : t.headlineMedium;

  /// The heading over a part of a page: bold, between the page's title and
  /// a row, the same on every page.
  TextStyle? sectionTitle(TextTheme t) =>
      (isCompact ? t.titleMedium?.copyWith(fontSize: 18) : t.headlineSmall)
          ?.copyWith(fontWeight: FontWeight.w800);

  /// The main line of a list row (a chart group, a chart).
  TextStyle? rowTitle(TextTheme t) => isCompact ? t.titleMedium : t.titleLarge;

  /// A large figure in a panel (an arrival, a distance).
  TextStyle? figure(TextTheme t) => (isCompact ? t.titleLarge : t.headlineSmall)
      ?.copyWith(fontWeight: FontWeight.w600);

  /// The second line of a list row.
  TextStyle? rowDetail(TextTheme t) => isCompact ? t.bodyMedium : t.bodyLarge;

  @override
  DhruvaSizes copyWith() => this;

  /// No animation between sizes.
  @override
  DhruvaSizes lerp(DhruvaSizes? other, double t) =>
      other == null || t < 0.5 ? this : other;
}

abstract final class DhruvaTheme {
  static ThemeData of(
    ColourModeDto mode, {
    UiDensity density = UiDensity.comfortable,
  }) => switch (mode) {
    ColourModeDto.day => _build(
      brightness: Brightness.light,
      background: const Color(0xFFF4F4F0),
      text: const Color(0xFF101010),
      accent: const Color(0xFF0B3D91),
      onAccent: const Color(0xFFFFFFFF),
      container: const Color(0xFFE2E2DC),
      sizes: DhruvaSizes.forDensity(density),
      colors: const DhruvaColors(
        boat: Color(0xFFC00060),
        boatOutline: Color(0xFF000000),
        panel: Color(0xE6F4F4F0),
        stale: Color(0xFF55554F),
        bannerBackground: Color(0xFFFFD600),
        bannerText: Color(0xFF000000),
        warning: Color(0xFF8A5300),
        mob: Color(0xFFC62828),
        onMob: Color(0xFFFFFFFF),
        alarmBackground: Color(0xFFB00000),
        alarmText: Color(0xFFFFFFFF),
        alarmButtonBackground: Color(0xFFFFFFFF),
        alarmButtonText: Color(0xFFB00000),
        alarmSilenceBackground: Color(0xFFFFFFFF),
        alarmSilenceText: Color(0xFFB00000),
        tideCurve: Color(0xFF0B3D91),
        tideFill: Color(0x330B3D91),
        tideNow: Color(0xFFC00060),
        tideMarker: Color(0xFF0B6E8A),
        tideMarkerOutline: Color(0xFF000000),
        tidePast: Color(0xFF55564F),
        currentMarker: Color(0xFF8A3B00),
      ),
    ),
    ColourModeDto.dusk => _build(
      brightness: Brightness.dark,
      background: const Color(0xFF1A2226),
      text: const Color(0xFFE0C48A),
      accent: const Color(0xFFE0C48A),
      onAccent: const Color(0xFF1A2226),
      container: const Color(0xFF2A3439),
      sizes: DhruvaSizes.forDensity(density),
      colors: const DhruvaColors(
        boat: Color(0xFFE07030),
        boatOutline: Color(0xFF000000),
        panel: Color(0xE61A2226),
        stale: Color(0xFFAD9871),
        bannerBackground: Color(0xFFFFD600),
        bannerText: Color(0xFF000000),
        warning: Color(0xFFFFB300),
        mob: Color(0xFFB71C1C),
        onMob: Color(0xFFE0C48A),
        alarmBackground: Color(0xFF8E1010),
        alarmText: Color(0xFFE0C48A),
        alarmButtonBackground: Color(0xFFE0C48A),
        alarmButtonText: Color(0xFF8E1010),
        alarmSilenceBackground: Color(0xFFE0C48A),
        alarmSilenceText: Color(0xFF8E1010),
        tideCurve: Color(0xFFE0C48A),
        tideFill: Color(0x33E0C48A),
        tideNow: Color(0xFFE07030),
        tideMarker: Color(0xFF7FB0A0),
        tideMarkerOutline: Color(0xFF000000),
        tidePast: Color(0xFFAD9871),
        currentMarker: Color(0xFFE0A050),
        shore: ShoreColours.dusk,
      ),
    ),
    ColourModeDto.night => _build(
      brightness: Brightness.dark,
      background: _black,
      text: nightRed,
      accent: nightRed,
      onAccent: _black,
      container: const Color(0xFF200000),
      sizes: DhruvaSizes.forDensity(density),
      colors: const DhruvaColors(
        boat: nightRed,
        boatOutline: _black,
        panel: Color(0xE6000000),
        stale: nightRed,
        bannerBackground: _black,
        bannerText: nightRed,
        warning: Color(0xFFFF0000),
        mob: nightRed,
        onMob: _black,
        alarmBackground: _black,
        alarmText: Color(0xFFFF2020),
        alarmButtonBackground: _black,
        alarmButtonText: Color(0xFFFF2020),
        alarmSilenceBackground: Color(0xFFFF2020),
        alarmSilenceText: _black,
        tideCurve: nightRed,
        tideFill: Color(0x33B00000),
        tideNow: nightRed,
        tideMarker: nightRed,
        tideMarkerOutline: _black,
        tidePast: Color(0xFF900000),
        currentMarker: nightRed,
        filledButtons: false,
        shore: ShoreColours.night,
      ),
    ),
  };

  /// Status and navigation bar colours for [mode].
  static SystemUiOverlayStyle overlay(ColourModeDto mode) => switch (mode) {
    ColourModeDto.day => SystemUiOverlayStyle.dark.copyWith(
      statusBarColor: const Color(0x00000000),
      systemNavigationBarColor: const Color(0xFFF4F4F0),
    ),
    ColourModeDto.dusk => SystemUiOverlayStyle.light.copyWith(
      statusBarColor: const Color(0x00000000),
      systemNavigationBarColor: const Color(0xFF1A2226),
    ),
    // Night hides the system bars (see ChartScreen); if they show anyway
    // they are black with dark icons.
    ColourModeDto.night => SystemUiOverlayStyle.dark.copyWith(
      statusBarColor: _black,
      systemNavigationBarColor: _black,
      systemNavigationBarDividerColor: _black,
    ),
  };

  static ThemeData _build({
    required Brightness brightness,
    required Color background,
    required Color text,
    required Color accent,
    required Color onAccent,
    required Color container,
    required DhruvaColors colors,
    required DhruvaSizes sizes,
  }) {
    final scheme = ColorScheme(
      brightness: brightness,
      primary: accent,
      onPrimary: onAccent,
      primaryContainer: container,
      onPrimaryContainer: text,
      secondary: accent,
      onSecondary: onAccent,
      secondaryContainer: container,
      onSecondaryContainer: text,
      tertiary: accent,
      onTertiary: onAccent,
      error: accent,
      onError: onAccent,
      surface: background,
      onSurface: text,
      onSurfaceVariant: text,
      surfaceDim: background,
      surfaceBright: background,
      surfaceContainerLowest: background,
      surfaceContainerLow: background,
      surfaceContainer: background,
      surfaceContainerHigh: container,
      surfaceContainerHighest: container,
      surfaceTint: const Color(0x00000000),
      outline: text,
      outlineVariant: text.withAlpha(0x80),
      shadow: _black,
      scrim: _black,
      inverseSurface: container,
      onInverseSurface: text,
      inversePrimary: accent,
    );
    final base = ThemeData(
      useMaterial3: true,
      colorScheme: scheme,
      brightness: brightness,
    );
    final textTheme = base.textTheme.apply(bodyColor: text, displayColor: text);
    // [textTheme] has no sizes: Flutter adds them for Theme.of(context)
    // only. Component themes keep a style as given, so theirs come from
    // here, or their text falls back to 14.
    final sized = base.typography.englishLike.merge(textTheme);
    final fabShape = RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(18),
      side: BorderSide(color: text, width: 2),
    );
    return base.copyWith(
      scaffoldBackgroundColor: background,
      canvasColor: background,
      cardColor: background,
      dividerColor: text.withAlpha(0x60),
      disabledColor: text.withAlpha(0x60),
      hintColor: text.withAlpha(0xA0),
      splashColor: text.withAlpha(0x40),
      highlightColor: text.withAlpha(0x20),
      hoverColor: text.withAlpha(0x20),
      focusColor: text.withAlpha(0x30),
      shadowColor: _black,
      textTheme: textTheme,
      primaryTextTheme: textTheme,
      iconTheme: IconThemeData(color: text, size: sizes.icon),
      extensions: [colors, sizes],
      // Compact buttons are their own size, not padded out to 48; the
      // smallest is still 40. Comfortable is the touch-first size: its tap
      // targets are padded out to 48 on every platform (desktops would
      // shrink-wrap them).
      materialTapTargetSize: sizes.isCompact
          ? MaterialTapTargetSize.shrinkWrap
          : MaterialTapTargetSize.padded,
      // Desktops default to VisualDensity.compact, which takes 8 px off
      // every button: 40 would become 32 in Compact, 48 become 40 in
      // Comfortable. Both sizes set their own sizes instead.
      visualDensity: VisualDensity.standard,
      floatingActionButtonTheme: FloatingActionButtonThemeData(
        backgroundColor: background,
        foregroundColor: text,
        splashColor: text.withAlpha(0x40),
        focusColor: text.withAlpha(0x30),
        hoverColor: text.withAlpha(0x20),
        shape: fabShape,
        iconSize: sizes.fabIcon,
        sizeConstraints: BoxConstraints.tightFor(
          width: sizes.fab,
          height: sizes.fab,
        ),
        // The chart group button: as tall as the round map buttons.
        extendedSizeConstraints: BoxConstraints.tightFor(height: sizes.fab),
      ),
      bottomSheetTheme: BottomSheetThemeData(
        backgroundColor: background,
        modalBackgroundColor: background,
        surfaceTintColor: const Color(0x00000000),
        dragHandleColor: text,
        modalBarrierColor: _black.withAlpha(0x99),
      ),
      dialogTheme: DialogThemeData(
        backgroundColor: background,
        surfaceTintColor: const Color(0x00000000),
        // At Dusk and Night the barrier cannot set a dialog apart from the
        // page it covers, whose ground it shares: a thin edge does. The
        // corners are Flutter's own.
        shape: brightness == Brightness.dark
            ? RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(sizes.dialogRadius),
                side: BorderSide(color: accent, width: sizes.noteBorder),
              )
            : null,
        titleTextStyle: sized.titleLarge,
        contentTextStyle: sized.bodyLarge,
        barrierColor: _black.withAlpha(0x99),
      ),
      snackBarTheme: SnackBarThemeData(
        backgroundColor: container,
        contentTextStyle: sized.titleMedium,
        actionTextColor: text,
        behavior: SnackBarBehavior.floating,
      ),
      popupMenuTheme: PopupMenuThemeData(
        color: background,
        surfaceTintColor: const Color(0x00000000),
        textStyle: sized.titleMedium,
        // Material 3 menus read this one, not textStyle.
        labelTextStyle: WidgetStateProperty.resolveWith(
          (states) => states.contains(WidgetState.disabled)
              ? sized.titleMedium!.copyWith(color: text.withAlpha(0x60))
              : sized.titleMedium,
        ),
      ),
      listTileTheme: ListTileThemeData(
        iconColor: text,
        textColor: text,
        minTileHeight: sizes.tile,
        titleTextStyle: sizes.rowTitle(sized),
      ),
      scrollbarTheme: ScrollbarThemeData(
        thumbColor: WidgetStatePropertyAll(text.withAlpha(0xA0)),
        trackColor: WidgetStatePropertyAll(background),
      ),
      textSelectionTheme: TextSelectionThemeData(
        cursorColor: text,
        selectionColor: text.withAlpha(0x60),
        selectionHandleColor: text,
      ),
      progressIndicatorTheme: ProgressIndicatorThemeData(color: text),
      tooltipTheme: TooltipThemeData(
        decoration: BoxDecoration(
          color: container,
          borderRadius: BorderRadius.circular(6),
        ),
        textStyle: sized.bodyLarge,
      ),
    );
  }
}

/// From this size on, the MOB screen puts its arrow at the left and its
/// figures at the right, both large.
const double mobLargeMinWidth = 700;
const double mobLargeMinHeight = 600;

/// The most the MOB screen's "Hold 1 s" grows with the text on a phone on
/// its side, where the foot has little height.
const double mobSideHintMaxScale = 1.2;

/// The alarm and MOB screens' drawing and figures grow with a large window
/// (see [alarmScale]): they are at their normal size in a window of this
/// size, and at most this many times it.
const double alarmScaleWidth = 850;
const double alarmScaleHeight = 540;
const double alarmScaleMost = 2.2;

/// The share of the window's height the grown drawing or arrow may take.
const double alarmDrawingShare = 0.45;

/// Text scaled beyond this is large: list rows give a name a second line.
const largeTextScale = 1.3;

/// Below this screen height every safety strip uses compact type and gaps,
/// so they all fit with room left for the chart.
const double shortScreenBelow = 720;

/// Whether the screen is short (see [shortScreenBelow]).
bool isShortScreen(BuildContext context) =>
    MediaQuery.sizeOf(context).height < shortScreenBelow;

/// Whether the safety strips and the SIMULATOR banner go in a column
/// beside the chart rather than across its top: a short, wide screen, so
/// they do not eat the chart's height. See [DhruvaSizes.sideStripWidth].
bool stripsBeside(BuildContext context) {
  final size = MediaQuery.sizeOf(context);
  final s = DhruvaSizes.of(context);
  return size.height < s.sideStripsBelow &&
      size.width >= s.sideStripWidth + s.sideChartMin;
}

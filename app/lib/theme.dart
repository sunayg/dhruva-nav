// SPDX-License-Identifier: GPL-3.0-or-later

/// Colours for the three chart colour modes. Night is red on black with no
/// white anywhere, Material defaults included, to keep night vision.
library;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'engine/engine_api.dart';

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
    required this.bannerBackground,
    required this.bannerText,
  });

  /// Boat icon fill and outline.
  final Color boat;
  final Color boatOutline;

  /// Background behind the instrument numbers.
  final Color panel;

  /// SIMULATOR banner.
  final Color bannerBackground;
  final Color bannerText;

  @override
  DhruvaColors copyWith() => this;

  @override
  DhruvaColors lerp(DhruvaColors? other, double t) {
    if (other == null) return this;
    return DhruvaColors(
      boat: Color.lerp(boat, other.boat, t)!,
      boatOutline: Color.lerp(boatOutline, other.boatOutline, t)!,
      panel: Color.lerp(panel, other.panel, t)!,
      bannerBackground: Color.lerp(
        bannerBackground,
        other.bannerBackground,
        t,
      )!,
      bannerText: Color.lerp(bannerText, other.bannerText, t)!,
    );
  }
}

abstract final class DhruvaTheme {
  static ThemeData of(ColourModeDto mode) => switch (mode) {
    ColourModeDto.day => _build(
      brightness: Brightness.light,
      background: const Color(0xFFF4F4F0),
      text: const Color(0xFF101010),
      accent: const Color(0xFF0B3D91),
      onAccent: const Color(0xFFFFFFFF),
      container: const Color(0xFFE2E2DC),
      colors: const DhruvaColors(
        boat: Color(0xFFC00060),
        boatOutline: Color(0xFF000000),
        panel: Color(0xE6F4F4F0),
        bannerBackground: Color(0xFFFFD600),
        bannerText: Color(0xFF000000),
      ),
    ),
    ColourModeDto.dusk => _build(
      brightness: Brightness.dark,
      background: const Color(0xFF1A2226),
      text: const Color(0xFFE0C48A),
      accent: const Color(0xFFE0C48A),
      onAccent: const Color(0xFF1A2226),
      container: const Color(0xFF2A3439),
      colors: const DhruvaColors(
        boat: Color(0xFFE07030),
        boatOutline: Color(0xFF000000),
        panel: Color(0xE61A2226),
        bannerBackground: Color(0xFFFFD600),
        bannerText: Color(0xFF000000),
      ),
    ),
    ColourModeDto.night => _build(
      brightness: Brightness.dark,
      background: _black,
      text: nightRed,
      accent: nightRed,
      onAccent: _black,
      container: const Color(0xFF200000),
      colors: const DhruvaColors(
        boat: nightRed,
        boatOutline: _black,
        panel: Color(0xE6000000),
        bannerBackground: _black,
        bannerText: nightRed,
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
      iconTheme: IconThemeData(color: text, size: 32),
      extensions: [colors],
      floatingActionButtonTheme: FloatingActionButtonThemeData(
        backgroundColor: background,
        foregroundColor: text,
        splashColor: text.withAlpha(0x40),
        focusColor: text.withAlpha(0x30),
        hoverColor: text.withAlpha(0x20),
        shape: fabShape,
        iconSize: 34,
        sizeConstraints: const BoxConstraints.tightFor(width: 64, height: 64),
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
        titleTextStyle: textTheme.titleLarge,
        contentTextStyle: textTheme.bodyLarge,
        barrierColor: _black.withAlpha(0x99),
      ),
      snackBarTheme: SnackBarThemeData(
        backgroundColor: container,
        contentTextStyle: textTheme.titleMedium,
        actionTextColor: text,
        behavior: SnackBarBehavior.floating,
      ),
      popupMenuTheme: PopupMenuThemeData(
        color: background,
        surfaceTintColor: const Color(0x00000000),
        textStyle: textTheme.titleMedium,
      ),
      listTileTheme: ListTileThemeData(
        iconColor: text,
        textColor: text,
        minTileHeight: 64,
        titleTextStyle: textTheme.titleLarge,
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
        textStyle: textTheme.bodyLarge,
      ),
    );
  }
}

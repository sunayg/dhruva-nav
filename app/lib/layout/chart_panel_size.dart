// SPDX-License-Identifier: GPL-3.0-or-later

/// The sizes of the panel over the chart on a narrow window. Pure, so that
/// everything that must stay clear of the panel reads the same figures.
library;

import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../theme.dart';

enum PanelHeight { low, half, full }

/// A drag let go faster than this goes on to the next height.
const panelFlingVelocity = 300.0;

/// The panel's share of the width when it is beside the chart, and the most
/// it takes so that some chart is always left.
const _sideShare = 0.46;
const _sideMostShare = 0.6;

/// A height is how far the panel's top edge is above the foot of the page.
@immutable
class ChartPanelSize {
  const ChartPanelSize({
    required this.side,
    required this.width,
    required this.low,
    required this.half,
    required this.full,
    required this.page,
    required this.safe,
    this.rider = 0,
    this.chrome = 0,
  });

  /// [page]: the chart page without the strips. [safe]: system bars and
  /// cut-outs. [bars]: the time bar and the figures. [chrome]: header, handle
  /// and pinned button. [content]: the body's natural height; null for a list
  /// that scrolls by itself. [side]: whether it goes beside the chart, when
  /// the page's shape does not say (a keyboard has taken part of it).
  /// [keepFree]: the share of the page even a full panel leaves to the chart.
  /// [sideWidth]: the least width beside the chart, for a body in columns.
  /// [leave]: the width it leaves at its left (see [besideWidth]).
  factory ChartPanelSize.of({
    required Size page,
    required EdgeInsets safe,
    required double bars,
    required double chrome,
    double? content,
    required DhruvaSizes sizes,
    bool? side,
    double rider = 0,
    double keep = 0,
    double keepFree = 0,
    double sideWidth = 0,
    double leave = 0,
  }) {
    side ??= page.width > page.height;
    // Beside the chart nothing rides on the panel.
    final over = side ? 0.0 : rider;
    final low = math.min(chrome + bars + safe.bottom, page.height);
    // What rides on the panel stays clear of the system's bar at the top.
    final ridden = over > 0 ? over + safe.top : 0.0;
    final natural = content == null
        ? double.infinity
        : chrome + content + safe.bottom;
    double upTo(double most, double least) =>
        math.max(least, math.min(natural, most));
    // Beside the chart there is no half: the chart has its own side.
    final half = side
        ? page.height
        : upTo(
            math.min(
              // More than half where [keep] of a list does not fit in it.
              math.max(page.height / 2, chrome + keep + safe.bottom),
              page.height -
                  math.max(ridden, keep > 0 ? sizes.chartPanelTopGap : 0),
            ),
            low,
          );
    final full = side
        ? page.height
        : upTo(
            page.height -
                math.max(
                  math.max(sizes.chartPanelTopGap, ridden),
                  over + keepFree * page.height,
                ),
            half,
          );
    final room = math.max(0.0, page.width - safe.left - safe.right);
    return ChartPanelSize(
      side: side,
      width: side
          ? besideWidth(
              page.width,
              safe,
              sizes,
              sideWidth: sideWidth,
              leave: leave,
            )
          : room,
      low: low,
      half: half,
      full: full,
      page: page,
      safe: safe,
      rider: rider,
      chrome: chrome,
    );
  }

  /// How wide the panel is beside the chart, on a page [width] wide. With
  /// [leave] a body in columns gets less than it asked, so that the safety
  /// strips over the chart have that much room.
  static double besideWidth(
    double width,
    EdgeInsets safe,
    DhruvaSizes sizes, {
    double sideWidth = 0,
    double leave = 0,
  }) {
    final room = math.max(0.0, width - safe.left - safe.right);
    final beside = width - safe.right;
    // The header's own width is a hard minimum: MOB is in it.
    final header = math.min(sizes.chartPanelHeaderWidth, room);
    final wanted = math.max(
      math.min(
        math.max(_sideShare * beside, sizes.chartPanelMinWidth),
        _sideMostShare * beside,
      ),
      math.min(math.max(sideWidth, header), room),
    );
    return leave > 0
        ? math.max(header, math.min(wanted, room - leave))
        : wanted;
  }

  /// The panel is beside the chart, not under it.
  final bool side;
  final double width;
  final double low;
  final double half;
  final double full;
  final Size page;
  final EdgeInsets safe;

  /// The height of what rides on the panel's top edge from half up: the
  /// time bar.
  final double rider;

  /// The header, handle and pinned button: what a low panel shows.
  final double chrome;

  double heightOf(PanelHeight h) => switch (h) {
    PanelHeight.low => low,
    PanelHeight.half => half,
    PanelHeight.full => full,
  };

  /// Where a drag let go at [height] ends up. [velocity] is in px/s, more
  /// than zero when the panel is growing.
  PanelHeight snap(double height, double velocity) {
    if (velocity > panelFlingVelocity) {
      return PanelHeight.values.firstWhere(
        (h) => heightOf(h) > height,
        orElse: () => PanelHeight.full,
      );
    }
    if (velocity < -panelFlingVelocity) {
      return PanelHeight.values.reversed.firstWhere(
        (h) => heightOf(h) < height,
        orElse: () => PanelHeight.low,
      );
    }
    double off(PanelHeight h) => (heightOf(h) - height).abs();
    return PanelHeight.values.reduce((a, b) => off(b) < off(a) ? b : a);
  }

  /// The part of the page the panel leaves, for the camera and the buttons.
  /// Beside the chart this is left of the panel at every height: the low
  /// card's corner is not worth a shape that is no rectangle.
  Rect free(PanelHeight h) => side
      ? Rect.fromLTRB(
          0,
          0,
          math.max(0.0, page.width - safe.right - width),
          page.height,
        )
      : Rect.fromLTRB(
          0,
          0,
          page.width,
          math.max(
            0.0,
            page.height - heightOf(h) - (h == PanelHeight.low ? 0 : rider),
          ),
        );

  @override
  bool operator ==(Object other) =>
      other is ChartPanelSize &&
      other.side == side &&
      other.width == width &&
      other.low == low &&
      other.half == half &&
      other.full == full &&
      other.page == page &&
      other.safe == safe &&
      other.rider == rider &&
      other.chrome == chrome;

  @override
  int get hashCode =>
      Object.hash(side, width, low, half, full, page, safe, rider, chrome);
}

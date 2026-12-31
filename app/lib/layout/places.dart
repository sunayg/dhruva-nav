// SPDX-License-Identifier: GPL-3.0-or-later

/// Places: the pages and sheets the app opens. On a wide window they open
/// in the sidebar's own Navigator, beside the chart; otherwise as a full
/// page (or bottom sheet) on the app's Navigator, as ever.
library;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import '../widgets/dhruva_sheet.dart';
import 'chart_panel.dart';
import 'sidebar.dart';
import 'wide.dart';

/// A place's route. Remembers what built it, so that when the window
/// crosses the width cut-off the same place can be opened on the other side.
class PlaceRoute<T> extends MaterialPageRoute<T> {
  PlaceRoute({
    required this.place,
    this.sheet = false,
    bool ownHeader = false,
    bool bodyScrolls = false,
    String? title,
    this.instant = false,
  }) : super(
         builder: sheet && ownHeader
             ? (c) => Material(color: Colors.transparent, child: place(c))
             : sheet
             ? (c) => SidebarSheetFrame(
                 title: title,
                 bodyScrolls: bodyScrolls,
                 child: place(c),
               )
             : place,
       );

  /// The place's own content.
  final WidgetBuilder place;

  /// A sheet in the sidebar (not a page): it closes on a crossing instead
  /// of moving.
  final bool sheet;

  /// A page that crossed the wide/narrow cut-off, or any full page on the
  /// app's Navigator, opens and closes without the slide, so its header's
  /// MOB is there in the first frame: the MOB that was on the chart goes
  /// away at once, and one must always be left.
  final bool instant;

  @override
  Duration get transitionDuration =>
      instant ? Duration.zero : super.transitionDuration;

  @override
  Duration get reverseTransitionDuration =>
      instant ? Duration.zero : super.reverseTransitionDuration;
}

/// Keeps the routes of a Navigator in order, so the places on it can be
/// listed without touching the Navigator.
class RouteStackObserver extends NavigatorObserver {
  final routes = <Route<dynamic>>[];

  @override
  void didPush(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      routes.add(route);

  @override
  void didPop(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      routes.remove(route);

  @override
  void didRemove(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      routes.remove(route);

  @override
  void didReplace({Route<dynamic>? newRoute, Route<dynamic>? oldRoute}) {
    final i = oldRoute == null ? -1 : routes.indexOf(oldRoute);
    if (i < 0) {
      if (newRoute != null) routes.add(newRoute);
    } else if (newRoute == null) {
      routes.removeAt(i);
    } else {
      routes[i] = newRoute;
    }
  }
}

/// The pages (not sheets) among [routes], bottom first.
List<PlaceRoute<dynamic>> placePages(List<Route<dynamic>> routes) => [
  for (final r in routes)
    if (r is PlaceRoute && !r.sheet) r,
];

/// What the chart screen and the sidebar tell each other about the
/// sidebar's Navigator.
class SidebarPlaces {
  /// Set by the [Sidebar] while it is on screen.
  RouteStackObserver? observer;

  /// The app's own Navigator's routes, bottom first.
  List<Route<dynamic>> Function()? rootRoutes;

  /// Whether the person has the sidebar folded.
  bool Function() foldedNow = () => false;

  /// The window is too short for the sidebar to open: it stays folded.
  bool tooNarrow = false;

  /// Opens a folded sidebar.
  VoidCallback? unfold;

  NavigatorState? get navigator => observer?.navigator;

  /// A route is being edited in the sidebar: its bar covers the places, so
  /// nothing opens there (sheets and pages open over the chart instead).
  bool editing = false;

  /// Places can open in the sidebar now.
  bool get usable => navigator != null && !tooNarrow && !editing;

  /// The pages open in the sidebar, bottom first (no sheets).
  List<PlaceRoute<dynamic>> pages() => placePages(observer?.routes ?? const []);

  /// The route on top of the sidebar is a sheet.
  bool get topIsSheet {
    final r = observer?.routes;
    if (r == null || r.isEmpty) return false;
    final t = r.last;
    return t is PlaceRoute && t.sheet;
  }

  /// Back to the menu.
  void popToMenu() => navigator?.popUntil((r) => r.isFirst);

  /// Puts [route] in the sidebar, opening it first if it is folded.
  Future<T?> push<T>(PlaceRoute<T> route) {
    if (foldedNow()) unfold?.call();
    return navigator!.push(route);
  }
}

/// The sidebar's Navigator for [context], when a place opened from there
/// should go in the sidebar: [context] is inside the sidebar, or it is the
/// chart page itself with the sidebar up and showing.
SidebarPlaces? _sidebarFor(BuildContext context) {
  final scope = SidebarScope.maybeOf(context);
  final places = SidebarMobLinkScope.maybeOf(context)?.places;
  if (places == null || !places.usable) return null;
  if (scope != null) return places;
  final route = ModalRoute.of(context);
  if (route == null || !route.isFirst || !route.isCurrent) return null;
  return places;
}

/// Whether a place opened from [context] goes in the sidebar.
bool opensInSidebar(BuildContext context) => _sidebarFor(context) != null;

/// Opens a place: a page. In the sidebar (wide window) it is pushed on its
/// navigator; else as a full page on the app's. The result is whatever the
/// place pops with.
///
/// [instant] is for a page that crossed the wide/narrow cut-off: no slide.
/// A full page on the app's Navigator never slides either (#128): while it
/// slid in, its header's MOB was off screen or not drawn yet, and the MOB
/// under it already hidden, so for a moment there was none to press. In the
/// sidebar the MOB is the sidebar's own, outside the page, so pages there
/// still slide.
Future<T?> openPlace<T>(
  BuildContext context,
  WidgetBuilder builder, {
  bool instant = false,
}) {
  final side = _sidebarFor(context);
  if (side != null) {
    return side.push(PlaceRoute<T>(place: builder, instant: instant));
  }
  return Navigator.of(context)
      .push(PlaceRoute<T>(place: builder, instant: true));
}

/// The route for a page that takes the place of the page at [context] (the
/// next step of a flow). On the app's Navigator it comes without the slide,
/// as in [openPlace]; in the sidebar it slides.
PageRoute<T> nextStepRoute<T>(BuildContext context, WidgetBuilder builder) =>
    _StepRoute<T>(
      builder: builder,
      still: SidebarScope.maybeOf(context) == null,
    );

class _StepRoute<T> extends MaterialPageRoute<T> {
  _StepRoute({required super.builder, required this.still});

  final bool still;

  @override
  Duration get transitionDuration =>
      still ? Duration.zero : super.transitionDuration;

  @override
  Duration get reverseTransitionDuration =>
      still ? Duration.zero : super.reverseTransitionDuration;
}

/// Opens a sheet's content in the sidebar, under a ‹ header; null (and
/// nothing opened) when a sheet from [context] is not for the sidebar.
Future<T?>? openSheetInSidebar<T>(
  BuildContext context,
  WidgetBuilder builder, {
  String? title,
  bool bodyScrolls = false,
  bool ownHeader = false,
}) {
  final side = _sidebarFor(context);
  if (side == null) return null;
  return side.push(
    PlaceRoute<T>(
      place: builder,
      sheet: true,
      title: title,
      bodyScrolls: bodyScrolls,
      ownHeader: ownHeader,
    ),
  );
}

/// The panel over the live chart, for the chart page below it: sheets opened
/// from there on a narrow window go in it (see [openSheetInChartPanel]).
class ChartPanelHost extends InheritedWidget {
  const ChartPanelHost({
    super.key,
    required this.controller,
    required super.child,
  });

  final ChartPanelController controller;

  @override
  bool updateShouldNotify(ChartPanelHost old) => controller != old.controller;
}

/// Opens a sheet's content in the panel over the chart; null (and nothing
/// opened) when a sheet from [context] is not for it. From the chart page it
/// takes the panel; from a page of the panel it goes on top.
Future<T?>? openSheetInChartPanel<T>(
  BuildContext context,
  WidgetBuilder builder, {
  String? title,
  bool bodyScrolls = false,
  bool ownHeader = false,
  double sideWidth = 0,
}) {
  if (isWide(context)) return null;
  final entry = ChartPanelEntry<T>(
    builder: builder,
    title: title,
    bodyScrolls: bodyScrolls,
    ownHeader: ownHeader,
    sideWidth: sideWidth,
  );
  final inside = ChartPanelScope.maybeOf(context);
  if (inside != null) return inside.controller.open(entry, over: true);
  final host = context.getInheritedWidgetOfExactType<ChartPanelHost>();
  if (host == null) return null;
  final route = ModalRoute.of(context);
  if (route == null || !route.isFirst || !route.isCurrent) return null;
  return host.controller.open(entry);
}

/// The ‹ header over a sheet's content in the sidebar, with its title.
class SidebarSheetFrame extends StatelessWidget {
  const SidebarSheetFrame({
    super.key,
    required this.child,
    this.title,
    this.bodyScrolls = false,
  });

  final Widget child;
  final String? title;

  /// The content scrolls by itself (a list); else it is put in a scroll view.
  final bool bodyScrolls;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return Material(
      color: Colors.transparent,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: EdgeInsets.fromLTRB(
              sizes.pageHeaderPad,
              sizes.pageHeaderPad,
              sizes.pageHeaderPad,
              0,
            ),
            child: Row(
              children: [
                IconButton(
                  key: const Key('backButton'),
                  tooltip: 'Back',
                  constraints: BoxConstraints.tightFor(
                    width: sizes.button,
                    height: sizes.button,
                  ),
                  onPressed: () => Navigator.of(context).maybePop(),
                  icon: const Icon(Icons.chevron_left),
                ),
                if (title case final title?) ...[
                  SizedBox(width: sizes.gapSmall),
                  Expanded(child: SheetTitle(title)),
                ],
              ],
            ),
          ),
          Expanded(
            child: bodyScrolls ? child : SingleChildScrollView(child: child),
          ),
        ],
      ),
    );
  }
}

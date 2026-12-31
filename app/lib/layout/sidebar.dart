// SPDX-License-Identifier: GPL-3.0-or-later

/// The sidebar of the wide layout: MOB and Centre on top, the menu (or the
/// place opened from it) in its own Navigator, and Fold at the bottom. On a
/// narrow window none of this is used.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../downloads/pack_credit.dart';
import '../map/place_menu.dart';
import '../mob/mob_button.dart';
import '../theme.dart';
import '../widgets/side_strips.dart';
import 'places.dart';
import 'wide.dart';

/// Tells what is inside the sidebar's own Navigator. Pages and sheets that
/// open in the sidebar find their Navigator here; the sidebar's top MOB is
/// the one MOB, so [MobHeaderButton] draws nothing inside it.
class SidebarScope extends InheritedWidget {
  const SidebarScope({
    super.key,
    required this.navigatorOf,
    required super.child,
  });

  /// Finds the sidebar's Navigator.
  final NavigatorState Function() navigatorOf;

  /// The sidebar's Navigator. Only call it after the first frame.
  NavigatorState get navigator => navigatorOf();

  static SidebarScope? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<SidebarScope>();

  @override
  bool updateShouldNotify(SidebarScope old) => false;
}

/// Links the sidebar's MOB slot to the app, so that one MOB button stays
/// reachable over a dialog: a dialog's barrier covers the whole chart page,
/// the sidebar with it. The app draws a MOB button above everything at the
/// slot's place while a dialog is open ([DialogMob]).
class SidebarMobLink {
  /// The sidebar's MOB slot (the leader).
  final link = LayerLink();

  /// On the sidebar's MOB slot, to find where it is.
  final slot = GlobalKey();

  /// How places find the sidebar's Navigator.
  final places = SidebarPlaces();

  /// Something that puts a barrier over the MOB button is open over the app
  /// (a dialog, a pop-up menu, a sheet without its own MOB): the app then
  /// draws the one MOB, above it.
  final dialogOpen = ValueNotifier<bool>(false);

  /// The top route under what covers (the page or the chart whose MOB is
  /// hidden by the barrier); null when nothing covers.
  final under = ValueNotifier<Route<dynamic>?>(null);

  final _leaders = Expando<LayerLink>('MOB place of a route');
  final _marked = Expando<List<_MobPlaceState>>('MOB places marked in a route');

  /// Told when MOB places are marked or unmarked (after the frame), so the
  /// places can tell which of them the app's MOB follows.
  final marks = ValueNotifier<int>(0);

  /// The link to a route's MOB button (the leader [DialogMob] follows on a
  /// narrow window). The same one for as long as the route lives, so a MOB
  /// button that is rebuilt anew never leaves the follower unlinked.
  LayerLink leaderFor(Route<dynamic> route) => _leaders[route] ??= LayerLink();

  /// Places marked since the last frame ended. A place leads only once it
  /// has settled: two places built in one frame (a sheet's MOB and the
  /// chart's, in different build phases, in an order that changes) would
  /// both take the route's link and draw a second leader for it.
  final _settled = <_MobPlaceState>{};
  final _fresh = <_MobPlaceState>{};

  /// [place] is the one the route's link goes to: a header's MOB, else the
  /// last one marked. A sheet in the chart's route has its own MOB over the
  /// chart's. A place that is new this frame has its own link, until the
  /// frame ends.
  bool _leads(Route<dynamic> route, _MobPlaceState place) {
    final places = [
      for (final p in _marked[route] ?? const <_MobPlaceState>[])
        if (_settled.contains(p)) p,
    ];
    if (places.isEmpty) return false;
    var lead = places.first;
    for (final p in places) {
      if (p.widget.inHeader || !lead.widget.inHeader) lead = p;
    }
    return lead == place;
  }

  BuildContext? _placeContext(Route<dynamic> route) {
    for (final p in _marked[route] ?? const <_MobPlaceState>[]) {
      if (_leads(route, p)) return p.context;
    }
    return null;
  }

  void _mark(Route<dynamic> route, _MobPlaceState place) {
    (_marked[route] ??= []).add(place);
    _fresh.add(place);
    _tellMarks();
  }

  void _unmark(Route<dynamic> route, _MobPlaceState place) {
    _marked[route]?.remove(place);
    _fresh.remove(place);
    _settled.remove(place);
    _tellMarks();
  }

  /// Not while the tree is building or being taken apart.
  void _tellMarks() => WidgetsBinding.instance.addPostFrameCallback((_) {
    try {
      _settled.addAll(_fresh);
      _fresh.clear();
      marks.value++;
    } on FlutterError {
      // The app is gone.
    }
  });

  void dispose() {
    dialogOpen.dispose();
    under.dispose();
    marks.dispose();
  }
}

/// The name of the routes of sheets that draw their own MOB button in the
/// header. The app does not draw a second one over them.
const sheetWithMobRoute = 'dhruva:sheetWithMob';

/// Whether [route] puts a barrier over the MOB button below it, with no MOB
/// button of its own: a dialog, a pop-up menu, a sheet without a MOB header.
bool coversMob(Route<dynamic> route) =>
    route is PopupRoute && route.settings.name != sheetWithMobRoute;

/// Marks where a MOB button is, so [DialogMob] can draw the one working MOB
/// in the same place while a dialog covers it. Put it round the button.
class MobPlace extends StatefulWidget {
  const MobPlace({super.key, required this.child, this.inHeader = false});

  final Widget child;

  /// A MOB button in a page's or sheet's header. When it shares a route
  /// with the chart's own (a sheet in the chart's column), the header's is
  /// the one the app's MOB follows, whichever was built first: they are
  /// built in different phases, so the order is not the same each time.
  final bool inHeader;

  @override
  State<MobPlace> createState() => _MobPlaceState();
}

class _MobPlaceState extends State<MobPlace> {
  /// Used when another place in the same route has the route's link.
  final _own = LayerLink();
  SidebarMobLink? _mobLink;
  Route<dynamic>? _route;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final mobLink = SidebarMobLinkScope.maybeOf(context);
    final route = ModalRoute.of(context);
    if (mobLink == _mobLink && route == _route) return;
    _release();
    _mobLink = mobLink;
    _route = route;
    if (route != null) mobLink?._mark(route, this);
  }

  void _release() {
    final route = _route;
    if (route != null) _mobLink?._unmark(route, this);
  }

  @override
  void dispose() {
    _release();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final mobLink = _mobLink;
    final route = _route;
    if (mobLink == null || route == null) return widget.child;
    return ListenableBuilder(
      listenable: mobLink.marks,
      builder: (context, child) => CompositedTransformTarget(
        link: mobLink._leads(route, this) ? mobLink.leaderFor(route) : _own,
        child: child,
      ),
      child: widget.child,
    );
  }
}

class SidebarMobLinkScope extends InheritedWidget {
  const SidebarMobLinkScope({
    super.key,
    required this.link,
    required super.child,
  });

  final SidebarMobLink link;

  static SidebarMobLink? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<SidebarMobLinkScope>()?.link;

  @override
  bool updateShouldNotify(SidebarMobLinkScope old) => link != old.link;
}

/// Where (in global coordinates) the app's MOB will be while a list opened
/// from [context] covers its page: what that list must keep clear of. Null
/// without an app round it.
Rect? coveredMobRect(BuildContext context) {
  final link = SidebarMobLinkScope.maybeOf(context);
  if (link == null) return null;
  final route = ModalRoute.of(context);
  final BuildContext? at;
  if (SidebarScope.maybeOf(context) != null ||
      (isWide(context) && (route?.isFirst ?? true))) {
    at = link.slot.currentContext;
  } else {
    at = route == null ? null : link._placeContext(route);
  }
  final box = at?.findRenderObject();
  if (box is! RenderBox || !box.hasSize) return null;
  return box.localToGlobal(Offset.zero) & box.size;
}

/// Whether the app's MOB over a cover of [under] is at the sidebar's MOB
/// slot: the chart is the one under it on a wide window. Else it is at the
/// covered route's own MOB place.
bool _atSlot(BuildContext context, Route<dynamic>? under) =>
    under == null || (isWide(context) && under.isFirst);

/// Where (in global coordinates) [DialogMob] draws its button, for a dialog
/// that is open: what the dialog must keep clear of. It follows what the app
/// covers, not the dialog's opener, which may have no MOB button of its own.
/// [screen] is the app's Navigator. Null when nothing covers.
Rect? dialogMobRect(BuildContext context, BuildContext screen) {
  final link = SidebarMobLinkScope.maybeOf(context);
  if (link == null || !link.dialogOpen.value) return null;
  final under = link.under.value;
  final at = _atSlot(context, under)
      ? link.slot.currentContext
      : link._placeContext(under!);
  final sizes = DhruvaSizes.of(context);
  // DialogMob draws a full button from the place's top left corner, also
  // where the page has squeezed the place itself.
  final size = Size.square(sizes.mobButton);
  final box = at?.findRenderObject();
  if (box is RenderBox && box.attached && box.hasSize) {
    return box.localToGlobal(Offset.zero) & size;
  }
  // No place to follow: DialogMob's bottom right corner.
  final area = screen.findRenderObject();
  if (area is! RenderBox || !area.hasSize) return null;
  final pad =
      screen.getInheritedWidgetOfExactType<MediaQuery>()?.data.padding ??
      EdgeInsets.zero;
  final corner =
      area.localToGlobal(area.size.bottomRight(Offset.zero)) -
      Offset(pad.right + sizes.gapSmall, pad.bottom + sizes.gapSmall);
  return (corner - size.bottomRight(Offset.zero)) & size;
}

/// The MOB button the app draws over a dialog (or pop-up menu, or a sheet
/// without a MOB of its own). With a sidebar up it is at the sidebar's MOB
/// slot; on a narrow window it is where the covered MOB button is (the
/// chart's, a page header's). Nothing unless something covers.
class DialogMob extends StatelessWidget {
  const DialogMob({super.key, required this.link, required this.onMob});

  final SidebarMobLink link;
  final VoidCallback onMob;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([link.dialogOpen, link.under]),
    builder: (context, _) {
      if (!link.dialogOpen.value) return const SizedBox.shrink();
      final under = link.under.value;
      final leader = _atSlot(context, under)
          ? link.link
          : link.leaderFor(under!);
      final pad = MediaQuery.paddingOf(context);
      final gap = DhruvaSizes.of(context).gapSmall;
      return Stack(
        children: [
          Positioned(
            // Unlinked for a frame (the place is being rebuilt): the bottom
            // right corner, where no strip or banner is.
            right: pad.right + gap,
            bottom: pad.bottom + gap,
            child: CompositedTransformFollower(
              link: leader,
              showWhenUnlinked: true,
              // The app's Navigator (and its Overlay) is not above this.
              child: MobButton(onPressed: onMob, tooltip: false),
            ),
          ),
        ],
      );
    },
  );
}

/// The least height the sidebar keeps: its top row (MOB first) and a
/// little room under it. The chart page gives it this much even when big
/// text makes the safety strips above it tall.
double sidebarFloor(DhruvaSizes sizes) =>
    math.max(sizes.mobButton, sizes.bigButton) +
    2 * sizes.gapSmall +
    sizes.tapFloor;

/// The words and icon of the Centre button, here and over the chart. [old]:
/// there is only a last position, not the boat's place now. [noFix]: there
/// has never been one, and the button is off.
(String, IconData) centreLook({
  required bool following,
  required bool old,
  bool noFix = false,
}) {
  if (noFix) return ('No position', Icons.location_disabled);
  if (old) return ('Last position', Icons.gps_off);
  return following
      ? ('Centred on boat', Icons.my_location)
      : ('Centre on boat', Icons.location_searching);
}

class Sidebar extends StatefulWidget {
  const Sidebar({
    super.key,
    required this.onMob,
    required this.onCentre,
    required this.following,
    this.old = false,
    this.noFix = false,
    required this.menu,
    required this.folded,
    required this.onFolded,
    this.escapeTaken,
    this.credit,
    this.editing,
  });

  /// The MOB button was held long enough.
  final VoidCallback onMob;

  /// There has never been a position (see [centreLook]).
  final bool noFix;
  final VoidCallback onCentre;

  /// Whether the chart follows the boat.
  final bool following;

  /// The boat's position is old (see [centreLook]).
  final bool old;

  /// The first page of the sidebar's Navigator. It keeps itself up to date
  /// (the Navigator builds it once).
  final Widget menu;
  final bool folded;
  final ValueChanged<bool> onFolded;

  /// Whether the chart has used this Esc already.
  final bool Function(KeyEvent e)? escapeTaken;

  /// The charts' credit line, bottom of the sidebar; none when null.
  final String? credit;

  /// A route is being edited: its bar takes the place of the menu and the
  /// places (which stay as they are, out of sight), the sidebar cannot be
  /// folded, and Esc leaves it be. Cancel and Done end it.
  final Widget? editing;

  @override
  State<Sidebar> createState() => _SidebarState();
}

class _SidebarState extends State<Sidebar> {
  final _observer = RouteStackObserver();
  final _navigatorKey = GlobalKey();
  SidebarMobLink? _mobLink;

  @override
  void initState() {
    super.initState();
    HardwareKeyboard.instance.addHandler(_onKey);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final link = SidebarMobLinkScope.maybeOf(context);
    if (link != _mobLink) {
      _mobLink?.places.observer = null;
      _mobLink = link;
      link?.places.observer = _observer;
    }
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_onKey);
    final link = _mobLink;
    if (link != null) {
      if (link.places.observer == _observer) link.places.observer = null;
    }
    super.dispose();
  }

  /// Esc: back in the sidebar if it can go, else fold it. Not while a text
  /// field has focus, and not while something is over the chart (a dialog,
  /// sheet or page), which takes Esc itself.
  bool _onKey(KeyEvent e) {
    if (e is! KeyDownEvent || e.logicalKey != LogicalKeyboardKey.escape) {
      return false;
    }
    if (!mounted || widget.folded || widget.editing != null) return false;
    // It closed something on the chart: that is all it did.
    if (widget.escapeTaken?.call(e) ?? false) return false;
    final focus = FocusManager.instance.primaryFocus;
    if (focus?.context?.findAncestorWidgetOfExactType<EditableText>() != null) {
      return false;
    }
    if (ModalRoute.of(context)?.isCurrent == false) return false;
    final nav = _observer.navigator;
    if (nav != null && nav.canPop()) {
      // maybePop, as the ‹ does: the page's PopScope decides (a group
      // editor saves its ticks, an import in progress stays open).
      unawaited(nav.maybePop());
      return true;
    }
    widget.onFolded(true);
    return true;
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final colors = theme.extension<DhruvaColors>()!;
    // While a sheet, page or dialog is over the chart, the app's own MOB
    // above everything is the one to press: this one keeps its space but is
    // not drawn, so exactly one MOB button shows.
    final covered = ModalRoute.of(context)?.isCurrent == false;
    final width = widget.folded ? sizes.sidebarFoldedWidth : sizes.sidebarWidth;

    Widget mob() {
      final slot = Visibility(
        visible: !covered,
        maintainSize: true,
        maintainAnimation: true,
        maintainState: true,
        child: MobButton(onPressed: widget.onMob),
      );
      final link = _mobLink;
      return link == null
          ? slot
          : CompositedTransformTarget(
              link: link.link,
              child: KeyedSubtree(key: link.slot, child: slot),
            );
    }

    Widget foldButton(bool iconOnly) => iconOnly
        ? IconButton(
            key: const Key('sidebarFold'),
            tooltip: 'Fold the menu',
            onPressed: widget.editing == null
                ? () => widget.onFolded(true)
                : null,
            constraints: BoxConstraints.tightFor(
              width: sizes.tapFloor,
              height: sizes.tapFloor,
            ),
            icon: const Icon(Icons.keyboard_double_arrow_right),
          )
        : Tooltip(
            message: 'Fold the menu',
            child: TextButton.icon(
              key: const Key('sidebarFold'),
              onPressed: () => widget.onFolded(true),
              style: TextButton.styleFrom(
                minimumSize: Size(sizes.tapFloor, sizes.tapFloor),
              ),
              icon: const Icon(Icons.keyboard_double_arrow_right),
              // Not "Hide": pages use that word for what they show.
              label: const Text('Menu'),
            ),
          );

    final (centreLabel, centreIcon) = centreLook(
      following: widget.following,
      old: widget.old,
      noFix: widget.noFix,
    );

    // The same widget, under a global key, whether the sidebar is open or
    // folded, so the place that was open is still there when it opens
    // again.
    final navigator = KeyedSubtree(
      key: _navigatorKey,
      child: SidebarScope(
        navigatorOf: () => _observer.navigator!,
        child: Navigator(
          key: const Key('sidebarNavigator'),
          observers: [_observer],
          onGenerateRoute: (settings) => MaterialPageRoute<void>(
            settings: settings,
            // On a short window the menu scrolls, with a cue that there is
            // more below.
            builder: (_) => Material(
              color: Colors.transparent,
              child: ScrollWithCue(
                fade: true,
                background: colors.panel.withValues(alpha: 1),
                child: widget.menu,
              ),
            ),
          ),
        ),
      ),
    );

    final Widget column;
    if (widget.folded) {
      column = Stack(
        children: [
          // Hidden: only to keep the Navigator (and what it shows) alive.
          Offstage(
            child: ExcludeFocus(
              child: OverflowBox(
                minWidth: sizes.sidebarWidth,
                maxWidth: sizes.sidebarWidth,
                child: navigator,
              ),
            ),
          ),
          Positioned.fill(
            child: Padding(
              padding: EdgeInsets.symmetric(
                horizontal: (width - sizes.mobButton) / 2,
                vertical: sizes.gapSmall,
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.center,
                children: [
                  mob(),
                  SizedBox(height: sizes.gapSmall),
                  // On a very short window these scroll under MOB.
                  Expanded(
                    child: LayoutBuilder(
                      builder: (context, box) => SingleChildScrollView(
                        child: ConstrainedBox(
                          constraints: BoxConstraints(minHeight: box.maxHeight),
                          child: Column(
                            mainAxisAlignment: MainAxisAlignment.spaceBetween,
                            children: [
                              TapRegion(
                                groupId: PlaceMenuPopup.group,
                                child: IconButton(
                                  key: const Key('centreButton'),
                                  tooltip: centreLabel,
                                  constraints: BoxConstraints.tightFor(
                                    width: sizes.tapFloor,
                                    height: sizes.tapFloor,
                                  ),
                                  padding: EdgeInsets.zero,
                                  onPressed: widget.noFix
                                      ? null
                                      : widget.onCentre,
                                  icon: Icon(centreIcon),
                                ),
                              ),
                              IconButton(
                                key: const Key('sidebarOpen'),
                                tooltip: 'Open the menu',
                                constraints: BoxConstraints.tightFor(
                                  width: sizes.tapFloor,
                                  height: sizes.tapFloor,
                                ),
                                padding: EdgeInsets.zero,
                                onPressed: () => widget.onFolded(false),
                                icon: const Icon(
                                  Icons.keyboard_double_arrow_left,
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      );
    } else {
      column = LayoutBuilder(
        builder: (context, full) {
          // A short sidebar (a tablet on its side): Fold goes up beside
          // MOB and Centre, so the place gets the room it left.
          final short = full.maxHeight < sizes.sidebarShortBelow;
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Padding(
                padding: EdgeInsets.all(sizes.gapSmall),
                child: Row(
                  children: [
                    mob(),
                    SizedBox(width: sizes.gapSmall),
                    Expanded(
                      child: TapRegion(
                        groupId: PlaceMenuPopup.group,
                        child: OutlinedButton.icon(
                          key: const Key('centreButton'),
                          onPressed: widget.noFix ? null : widget.onCentre,
                          style: OutlinedButton.styleFrom(
                            minimumSize: Size(sizes.tapFloor, sizes.bigButton),
                          ),
                          icon: Icon(centreIcon),
                          label: FittedBox(
                            fit: BoxFit.scaleDown,
                            child: Text(centreLabel, maxLines: 1),
                          ),
                        ),
                      ),
                    ),
                    if (short && widget.editing == null) ...[
                      SizedBox(width: sizes.gapSmall),
                      foldButton(true),
                    ],
                  ],
                ),
              ),
              const Divider(height: 1),
              Expanded(
                child: LayoutBuilder(
                  builder: (context, box) => Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Expanded(
                        // The Navigator stays under its key, out of sight while
                        // a route is edited.
                        child: Stack(
                          fit: StackFit.expand,
                          children: [
                            Offstage(
                              offstage: widget.editing != null,
                              child: navigator,
                            ),
                            ?widget.editing,
                          ],
                        ),
                      ),
                      const Divider(height: 1),
                      // Fold and the credit: on a very short window they scroll
                      // in what the menu leaves, never off the end.
                      ConstrainedBox(
                        constraints: BoxConstraints(
                          maxHeight: box.maxHeight / 2,
                        ),
                        child: SingleChildScrollView(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [
                              if (widget.editing == null && !short)
                                Padding(
                                  padding: EdgeInsets.symmetric(
                                    horizontal: sizes.gapSmall,
                                  ),
                                  child: Align(
                                    alignment: Alignment.centerLeft,
                                    child: foldButton(false),
                                  ),
                                ),
                              if (widget.credit case final text?)
                                Padding(
                                  padding: EdgeInsets.fromLTRB(
                                    sizes.gapSmall,
                                    0,
                                    sizes.gapSmall,
                                    sizes.gapSmall,
                                  ),
                                  child: Align(
                                    alignment: Alignment.centerLeft,
                                    child: CreditLine(text: text),
                                  ),
                                ),
                            ],
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ],
          );
        },
      );
    }

    return SizedBox(
      key: const Key('sidebar'),
      width: width,
      child: Material(
        color: colors.panel.withValues(alpha: 1),
        shape: Border(left: BorderSide(color: theme.colorScheme.onSurface)),
        child: SafeArea(
          left: false,
          // Big text and every strip up above a wide window can leave the
          // sidebar only a sliver. It never breaks: it keeps the height of
          // its top row (MOB first) and the rest is cut at the bottom, so
          // MOB stays at the top in sight. No scrolling, which could take
          // MOB out of view.
          child: LayoutBuilder(
            builder: (context, box) {
              final floor = sidebarFloor(sizes);
              final height = box.maxHeight.isFinite
                  ? math.max(box.maxHeight, floor)
                  : null;
              return ClipRect(
                child: OverflowBox(
                  alignment: Alignment.topCenter,
                  minHeight: height,
                  maxHeight: height,
                  child: column,
                ),
              );
            },
          ),
        ),
      ),
    );
  }
}

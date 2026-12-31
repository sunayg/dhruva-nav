// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/sidebar.dart';
import '../mob/mob_scope.dart';
import '../theme.dart';
import 'clear_dialog.dart';
import 'icon_title.dart';
import 'simulator_banner.dart';
import 'wrong_text.dart';

/// A full screen other than the chart: the SIMULATOR banner on top while
/// simulating, then a big Back button with the [title], then [child].
class DhruvaPage extends StatelessWidget {
  const DhruvaPage({
    super.key,
    required this.api,
    required this.title,
    required this.child,
    this.actions = const [],
    this.icon,
    this.bare = false,
  });

  final EngineApi api;
  final String title;
  final Widget child;
  final List<Widget> actions;

  /// Decoration before the title, shown where the title has room for it.
  final IconData? icon;

  /// A full page without its header row, for a [child] that lays out the
  /// [PageBackButton] and the MOB button itself. They must stay in reach.
  final bool bare;

  @override
  Widget build(BuildContext context) {
    if (SidebarScope.maybeOf(context) != null) return _sidebarPage(context);
    return _fullPage(context);
  }

  /// Puts the Back button's sign on the page's margin.
  static double _backInset(DhruvaSizes sizes) =>
      math.max(0, sizes.pagePad - (sizes.button - sizes.icon) / 2);

  /// In the sidebar: ‹, the title and the actions, then the page. The
  /// SIMULATOR banner and the MOB button are the window's own, above the
  /// chart and at the top of the sidebar; no scaffold chrome.
  Widget _sidebarPage(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return Material(
      color: Colors.transparent,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: EdgeInsets.fromLTRB(
              _backInset(sizes),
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
                SizedBox(width: sizes.pageHeaderPad),
                Expanded(
                  child: IconTitle(
                    icon: icon,
                    title: title,
                    maxLines: 1,
                    style: sizes.pageTitle(Theme.of(context).textTheme),
                  ),
                ),
                ...actions,
              ],
            ),
          ),
          Expanded(child: child),
        ],
      ),
    );
  }

  Widget _fullPage(BuildContext context) => Scaffold(
    backgroundColor: Theme.of(context).scaffoldBackgroundColor,
    body: Column(
      children: [
        ValueListenableBuilder<bool>(
          valueListenable: api.simulating,
          builder: (context, on, _) =>
              on ? const SimulatorBanner() : const SizedBox.shrink(),
        ),
        Expanded(
          child: SafeArea(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (!bare)
                  Padding(
                    padding: EdgeInsets.fromLTRB(
                      _backInset(DhruvaSizes.of(context)),
                      DhruvaSizes.of(context).pageHeaderPad,
                      DhruvaSizes.of(context).pageHeaderPad,
                      0,
                    ),
                    child: Row(
                      children: [
                        const PageBackButton(),
                        SizedBox(width: DhruvaSizes.of(context).pageHeaderPad),
                        Expanded(
                          child: IconTitle(
                            icon: icon,
                            title: title,
                            style: DhruvaSizes.of(context)
                                .pageTitle(Theme.of(context).textTheme),
                          ),
                        ),
                        ...actions,
                        const MobHeaderButton(),
                      ],
                    ),
                  ),
                Expanded(child: child),
              ],
            ),
          ),
        ),
      ],
    ),
  );
}

/// The Back button of a full page.
class PageBackButton extends StatelessWidget {
  const PageBackButton({super.key});

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return IconButton(
      key: const Key('backButton'),
      tooltip: 'Back',
      constraints: BoxConstraints.tightFor(
        width: sizes.button,
        height: sizes.button,
      ),
      onPressed: () => Navigator.of(context).maybePop(),
      icon: const Icon(Icons.arrow_back),
    );
  }
}

/// A failed engine call in words (a BridgeError's message, or anything
/// else, e.g. a Rust panic).
String errorText(Object e) => switch (e) {
  BridgeError(message: '') => _noWords(e),
  BridgeError() => e.message,
  _ => '$e',
};

const _tryAgain = 'Try again.';

/// An engine error with no words of its own: the kind is for the log only.
String _noWords(BridgeError e) {
  debugPrint('Engine error: ${e.kind.name}');
  return somethingWentWrongText;
}

/// "[what]: why", or "[what]. Try again." when the engine gave no words.
String failedText(String what, Object e) {
  final why = errorText(e);
  return why == somethingWentWrongText ? '$what. $_tryAgain' : '$what: $why';
}

/// A save that was refused, with [why] from [errorText] or a field's check.
String notSavedText(String why) =>
    why == somethingWentWrongText ? 'Not saved. $_tryAgain' : 'Not saved: $why';

/// Said instead of the reason while the data file is down: the strip on top
/// has said why.
const notAvailable = 'Not available';

/// Whether the main data file (marks, routes, tracks) is down now.
bool isDataFileDown(EngineApi api) {
  try {
    return api.dataStoreError() != null;
  } catch (_) {
    return false;
  }
}

/// Whether [e] only says again that the data file is down: the engine's own
/// error for it, whole. Any other failure is told as it is.
bool isDataFileError(EngineApi api, Object e) {
  if (e is! BridgeError || e.kind != BridgeErrorKind.store) return false;
  try {
    return api.dataStoreError()?.message == e.message;
  } catch (_) {
    return false;
  }
}

/// [errorText], for an action the user took.
String actionErrorText(EngineApi api, Object e) =>
    isDataFileError(api, e) ? notAvailable : errorText(e);

/// Ask before deleting. True only if the user confirms.
///
/// With [changes] and [still] the question goes by itself, as a no, once
/// [still] says it is about nothing.
Future<bool> confirmDelete(
  BuildContext context, {
  required String title,
  required String body,
  String confirmLabel = 'Delete',
  String cancelLabel = 'Cancel',
  Listenable? changes,
  bool Function()? still,
}) async {
  Widget ask(BuildContext dialog) => AlertDialog(
    scrollable: true,
    title: Text(title),
    content: Text(body),
    actions: [
      TextButton(
        key: const Key('cancelButton'),
        style: TextButton.styleFrom(
          minimumSize: DhruvaSizes.of(dialog).dialogButton,
        ),
        onPressed: () => Navigator.of(dialog).pop(false),
        child: Text(cancelLabel),
      ),
      TextButton(
        key: const Key('confirmDeleteButton'),
        style: TextButton.styleFrom(
          minimumSize: DhruvaSizes.of(dialog).dialogButton,
        ),
        onPressed: () => Navigator.of(dialog).pop(true),
        child: Text(confirmLabel),
      ),
    ],
  );
  final ok = await showClearDialog<bool>(
    context: context,
    builder: changes == null || still == null
        ? ask
        : (dialog) => _WhileStill(
            changes: changes,
            still: still,
            child: Builder(builder: ask),
          ),
  );
  return ok ?? false;
}

/// A question about something that can end meanwhile: once [still] says so,
/// after a tick of [changes], its dialog is taken away with no answer.
class _WhileStill extends StatefulWidget {
  const _WhileStill({
    required this.changes,
    required this.still,
    required this.child,
  });

  final Listenable changes;
  final bool Function() still;
  final Widget child;

  @override
  State<_WhileStill> createState() => _WhileStillState();
}

class _WhileStillState extends State<_WhileStill> {
  @override
  void initState() {
    super.initState();
    widget.changes.addListener(_check);
  }

  @override
  void dispose() {
    widget.changes.removeListener(_check);
    super.dispose();
  }

  void _check() {
    if (!mounted || widget.still()) return;
    final route = ModalRoute.of(context);
    // This dialog, even with something above it.
    if (route != null && route.isActive) {
      Navigator.of(context).removeRoute(route);
    }
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

/// Ask for a new name, pre-filled with [initial]. Null if cancelled.
Future<String?> askText(
  BuildContext context, {
  required String title,
  required String initial,
}) => showClearDialog<String>(
  context: context,
  builder: (dialog) => _AskTextDialog(title: title, initial: initial),
);

/// Owns its text controller, so it is disposed with the dialog (after the
/// closing animation, which still shows the field).
class _AskTextDialog extends StatefulWidget {
  const _AskTextDialog({required this.title, required this.initial});

  final String title;
  final String initial;

  @override
  State<_AskTextDialog> createState() => _AskTextDialogState();
}

class _AskTextDialogState extends State<_AskTextDialog> {
  late final _controller = TextEditingController(text: widget.initial);

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  /// The field goes from the dialog's low shape to its tall one and back as
  /// the same element, keeping its text and cursor.
  final _fieldKey = GlobalKey();

  @override
  Widget build(BuildContext context) => LayoutBuilder(builder: _dialog);

  Widget _dialog(BuildContext context, BoxConstraints room) {
    final sizes = DhruvaSizes.of(context);
    // Too little height left (a phone on its side with the keyboard up) for
    // a title, a field and a row of buttons: they share one row.
    final low =
        room.maxHeight - MediaQuery.viewInsetsOf(context).vertical <
        sizes.dialogLeastHeight;
    final field = Semantics(
      key: _fieldKey,
      label: low ? widget.title : null,
      child: TextField(
        key: const Key('nameField'),
        controller: _controller,
        autofocus: true,
        style: Theme.of(context).textTheme.titleLarge,
        decoration: InputDecoration(
          isDense: low,
          constraints: low ? BoxConstraints(minHeight: sizes.button) : null,
        ),
        onSubmitted: (v) => Navigator.of(context).pop(v),
      ),
    );
    final buttons = [
      TextButton(
        style: TextButton.styleFrom(minimumSize: sizes.dialogButton),
        onPressed: () => Navigator.of(context).pop(),
        child: const Text('Cancel'),
      ),
      TextButton(
        key: const Key('okButton'),
        style: TextButton.styleFrom(minimumSize: sizes.dialogButton),
        onPressed: () => Navigator.of(context).pop(_controller.text),
        child: const Text('Save'),
      ),
    ];
    return AlertDialog(
      scrollable: true,
      title: low ? null : Text(widget.title),
      insetPadding: low ? EdgeInsets.all(sizes.gapSmall) : null,
      contentPadding: low ? EdgeInsets.all(sizes.gap) : null,
      content: low
          ? SizedBox(
              width: sizes.dialogMaxWidth,
              child: Row(
                children: [
                  Expanded(child: field),
                  SizedBox(width: sizes.gapSmall),
                  ...buttons,
                ],
              ),
            )
          : field,
      actions: low ? null : buttons,
    );
  }
}

/// A page body of a top part (buttons, search) over a list. In the sidebar
/// the top scrolls away with the list, so on a short window the list keeps
/// the room; elsewhere the top stays fixed above it, as ever.
class TopThenList extends StatelessWidget {
  const TopThenList({
    super.key,
    required this.top,
    required this.itemCount,
    required this.itemBuilder,
    required this.separatorBuilder,
    this.empty,
    this.controller,
    this.padding = EdgeInsets.zero,
  });

  /// The part over the list.
  final Widget top;
  final int itemCount;
  final IndexedWidgetBuilder itemBuilder;
  final IndexedWidgetBuilder separatorBuilder;
  final ScrollController? controller;
  final EdgeInsets padding;

  /// Shown under [top] when [itemCount] is 0. The tree keeps one shape
  /// either way, so a search field in [top] keeps its text and focus.
  final Widget? empty;

  @override
  Widget build(BuildContext context) {
    final showEmpty = itemCount == 0 && empty != null;
    if (SidebarScope.maybeOf(context) == null) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          top,
          Expanded(
            child: showEmpty
                ? Center(child: empty)
                : ListView.separated(
                    controller: controller,
                    padding: padding,
                    itemCount: itemCount,
                    itemBuilder: itemBuilder,
                    separatorBuilder: separatorBuilder,
                  ),
          ),
        ],
      );
    }
    return CustomScrollView(
      controller: controller,
      slivers: [
        SliverToBoxAdapter(child: top),
        if (showEmpty)
          SliverFillRemaining(hasScrollBody: false, child: Center(child: empty))
        else
          SliverPadding(
            padding: padding,
            sliver: SliverList.separated(
              itemCount: itemCount,
              itemBuilder: itemBuilder,
              separatorBuilder: separatorBuilder,
            ),
          ),
      ],
    );
  }
}

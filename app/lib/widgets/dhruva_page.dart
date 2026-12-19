// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import 'simulator_banner.dart';

/// A full screen other than the chart: the SIMULATOR banner on top while
/// simulating, then a big Back button with the [title], then [child].
class DhruvaPage extends StatelessWidget {
  const DhruvaPage({
    super.key,
    required this.api,
    required this.title,
    required this.child,
    this.actions = const [],
  });

  final EngineApi api;
  final String title;
  final Widget child;
  final List<Widget> actions;

  @override
  Widget build(BuildContext context) => Scaffold(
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
                Padding(
                  padding: const EdgeInsets.fromLTRB(8, 8, 8, 0),
                  child: Row(
                    children: [
                      IconButton(
                        key: const Key('backButton'),
                        tooltip: 'Back',
                        constraints: const BoxConstraints.tightFor(
                          width: 56,
                          height: 56,
                        ),
                        onPressed: () => Navigator.of(context).maybePop(),
                        icon: const Icon(Icons.arrow_back),
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          title,
                          style: Theme.of(context).textTheme.headlineMedium,
                        ),
                      ),
                      ...actions,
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

/// Ask before deleting. True only if the user confirms.
Future<bool> confirmDelete(
  BuildContext context, {
  required String title,
  required String body,
  String confirmLabel = 'Delete',
}) async {
  final ok = await showDialog<bool>(
    context: context,
    builder: (dialog) => AlertDialog(
      title: Text(title),
      content: Text(body),
      actions: [
        TextButton(
          key: const Key('cancelButton'),
          style: TextButton.styleFrom(minimumSize: const Size(96, 56)),
          onPressed: () => Navigator.of(dialog).pop(false),
          child: const Text('Cancel'),
        ),
        TextButton(
          key: const Key('confirmDeleteButton'),
          style: TextButton.styleFrom(minimumSize: const Size(96, 56)),
          onPressed: () => Navigator.of(dialog).pop(true),
          child: Text(confirmLabel),
        ),
      ],
    ),
  );
  return ok ?? false;
}

/// Ask for a text, pre-filled with [initial]. Null if cancelled.
Future<String?> askText(
  BuildContext context, {
  required String title,
  required String initial,
}) {
  final controller = TextEditingController(text: initial);
  return showDialog<String>(
    context: context,
    builder: (dialog) => AlertDialog(
      title: Text(title),
      content: TextField(
        key: const Key('nameField'),
        controller: controller,
        autofocus: true,
        style: Theme.of(dialog).textTheme.titleLarge,
        onSubmitted: (v) => Navigator.of(dialog).pop(v),
      ),
      actions: [
        TextButton(
          style: TextButton.styleFrom(minimumSize: const Size(96, 56)),
          onPressed: () => Navigator.of(dialog).pop(),
          child: const Text('Cancel'),
        ),
        TextButton(
          key: const Key('okButton'),
          style: TextButton.styleFrom(minimumSize: const Size(96, 56)),
          onPressed: () => Navigator.of(dialog).pop(controller.text),
          child: const Text('OK'),
        ),
      ],
    ),
  );
}

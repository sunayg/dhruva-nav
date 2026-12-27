// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// A row of choices as one control: the chosen one filled.
class Segments<T> extends StatelessWidget {
  const Segments({
    super.key,
    required this.value,
    required this.choices,
    required this.onChanged,
  });

  final T value;

  /// Each choice: its value, key name and label.
  final List<(T, String, String)> choices;
  final ValueChanged<T> onChanged;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final scheme = theme.colorScheme;
    return Container(
      decoration: BoxDecoration(
        border: Border.all(color: scheme.primary, width: sizes.noteBorder),
        borderRadius: BorderRadius.circular(sizes.noticeRadius),
      ),
      clipBehavior: Clip.antiAlias,
      child: Row(
        children: [
          for (final (v, name, label) in choices)
            Expanded(
              child: Material(
                key: Key(name),
                color: v == value ? scheme.primary : scheme.surface,
                child: InkWell(
                  onTap: () => onChanged(v),
                  child: ConstrainedBox(
                    constraints: BoxConstraints(minHeight: sizes.button),
                    child: Center(
                      child: Padding(
                        padding: EdgeInsets.symmetric(
                          horizontal: sizes.gapSmall,
                        ),
                        child: Text(
                          label,
                          textAlign: TextAlign.center,
                          style: theme.textTheme.titleMedium?.copyWith(
                            color: v == value
                                ? scheme.onPrimary
                                : scheme.primary,
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

// SPDX-License-Identifier: GPL-3.0-or-later

/// A plugin's settings page, built from the JSON Schema subset the plugin
/// described (spec §9.7): boolean, integer, number, string, enum and arrays
/// of those, with title, description, default, minimum, maximum, multipleOf
/// and a unit on numbers. The rows are Dhruva's own. The form checks the
/// values before it saves; the engine checks them again.
library;

import 'dart:convert';

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import '../widgets/dhruva_page.dart' show errorText;
import 'plugin_widgets.dart';

/// The units a number can have (`x-unit`), as shown.
const _unitLabels = {
  'nm': 'nm',
  'kn': 'kn',
  'deg_true': '° true',
  'm': 'm',
  'hPa': 'hPa',
  'degC': '°C',
  'h': 'h',
};

class _Field {
  _Field(this.name, Map<String, dynamic> o)
    : title = o['title'] is String ? o['title'] as String : name,
      description = o['description'] as String?,
      isArray = o['type'] == 'array',
      def = o['default'] {
    final items = isArray && o['items'] is Map
        ? Map<String, dynamic>.from(o['items'] as Map)
        : o;
    type = items['type'] as String? ?? _typeOfChoices(items['enum']);
    choices = items['enum'] is List ? List<dynamic>.from(items['enum']) : null;
    unit = _unitLabels[items['x-unit']];
    min = (items['minimum'] as num?)?.toDouble();
    max = (items['maximum'] as num?)?.toDouble();
    multiple = (items['multipleOf'] as num?)?.toDouble();
  }

  final String name;
  final String title;
  final String? description;
  final bool isArray;
  final dynamic def;
  late final String type;
  late final List<dynamic>? choices;
  late final String? unit;
  late final double? min;
  late final double? max;
  late final double? multiple;

  bool get isNumber => type == 'integer' || type == 'number';
  bool get isChoice => choices != null;

  static String _typeOfChoices(dynamic c) {
    if (c is List && c.isNotEmpty) {
      final f = c.first;
      if (f is bool) return 'boolean';
      if (f is int) return 'integer';
      if (f is num) return 'number';
    }
    return 'string';
  }
}

String _fmt(num n) => n is double && n == n.roundToDouble() && n.abs() < 1e15
    ? n.toInt().toString()
    : '$n';

class SchemaForm extends StatefulWidget {
  const SchemaForm({
    super.key,
    required this.schemaJson,
    required this.valuesJson,
    required this.onSave,
  });

  /// The page the plugin described.
  final String schemaJson;

  /// The saved values (defaults filled in by the engine).
  final String valuesJson;

  /// Save the values (a JSON object). Throws what the engine refuses.
  final Future<void> Function(String json) onSave;

  @override
  State<SchemaForm> createState() => _SchemaFormState();
}

class _SchemaFormState extends State<SchemaForm> {
  final _fields = <_Field>[];
  final _values = <String, dynamic>{};
  final _text = <String, TextEditingController>{};
  final _errors = <String, String>{};
  String? _unreadable;
  String? _saveError;
  bool _saved = false;
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    try {
      final schema = jsonDecode(widget.schemaJson) as Map<String, dynamic>;
      final props = schema['properties'];
      if (props is Map) {
        for (final e in props.entries) {
          if (e.value is Map) {
            _fields.add(
              _Field(e.key as String, Map<String, dynamic>.from(e.value)),
            );
          }
        }
      }
    } catch (_) {
      _unreadable = "This plugin's settings page could not be read.";
      return;
    }
    Map<String, dynamic> saved = {};
    try {
      saved = jsonDecode(widget.valuesJson) as Map<String, dynamic>;
    } catch (_) {}
    for (final f in _fields) {
      final v = saved.containsKey(f.name) ? saved[f.name] : f.def;
      _values[f.name] = v ?? (f.isArray ? <dynamic>[] : null);
      if (_isText(f)) _text[f.name] = TextEditingController(text: _show(f, v));
    }
  }

  @override
  void dispose() {
    for (final c in _text.values) {
      c.dispose();
    }
    super.dispose();
  }

  /// A field edited as text: numbers, strings and arrays that are not a
  /// list of choices. (Booleans and choices have their own rows.)
  bool _isText(_Field f) => !f.isChoice && (f.isArray || f.type != 'boolean');

  String _show(_Field f, dynamic v) {
    if (v == null) return '';
    if (f.isArray) {
      return v is List
          ? v.map((x) => x is num ? _fmt(x) : '$x').join(', ')
          : '';
    }
    return v is num ? _fmt(v) : '$v';
  }

  void _edited(_Field f) => setState(() {
    _errors.remove(f.name);
    _saved = false;
    _saveError = null;
  });

  String _with(_Field f, String text) =>
      f.unit == null ? text : '$text ${f.unit}';

  /// The value of one entry of text, or an error in words.
  (dynamic, String?) _parse(_Field f, String raw) {
    final t = raw.trim();
    if (!f.isNumber) return (t, null);
    final n = f.type == 'integer' ? int.tryParse(t) : num.tryParse(t);
    if (n == null || (n is double && !n.isFinite)) {
      return (
        null,
        f.type == 'integer' && num.tryParse(t) != null
            ? 'Must be a whole number.'
            : 'Must be a number.',
      );
    }
    if (f.min != null && n < f.min!) {
      return (null, 'Must be at least ${_with(f, _fmt(f.min!))}.');
    }
    if (f.max != null && n > f.max!) {
      return (null, 'Must be at most ${_with(f, _fmt(f.max!))}.');
    }
    final m = f.multiple;
    if (m != null) {
      final q = n / m;
      if ((q - q.round()).abs() > 1e-9 * (q.abs() < 1 ? 1 : q.abs())) {
        return (null, 'Must be a multiple of ${_with(f, _fmt(m))}.');
      }
    }
    return (n, null);
  }

  /// Check every field; fill [_values] from the text fields. True if all
  /// are fine.
  bool _check() {
    _errors.clear();
    for (final f in _fields) {
      if (!_isText(f)) continue;
      final text = _text[f.name]!.text;
      if (f.isArray) {
        final out = <dynamic>[];
        for (final part in text.split(',')) {
          if (part.trim().isEmpty) continue;
          final (v, err) = _parse(f, part);
          if (err != null) {
            _errors[f.name] = err;
            break;
          }
          out.add(v);
        }
        if (!_errors.containsKey(f.name)) _values[f.name] = out;
      } else {
        final (v, err) = _parse(f, text);
        if (err != null) {
          _errors[f.name] = err;
        } else {
          _values[f.name] = v;
        }
      }
    }
    return _errors.isEmpty;
  }

  Future<void> _save() async {
    setState(() {
      _saved = false;
      _saveError = null;
    });
    if (!_check()) {
      setState(() {});
      return;
    }
    setState(() => _busy = true);
    String? failed;
    try {
      await widget.onSave(jsonEncode(_values));
    } catch (e) {
      failed = errorText(e);
    }
    if (!mounted) return;
    setState(() {
      _busy = false;
      _saveError = failed;
      _saved = failed == null;
    });
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    if (_unreadable != null) return plainNotice(context, _unreadable!);
    if (_fields.isEmpty) {
      return Text(
        'This plugin has no settings.',
        style: sizes.rowDetail(Theme.of(context).textTheme),
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (final f in _fields) _fieldRow(context, sizes, f),
        SizedBox(height: sizes.gap),
        if (_saveError != null)
          plainNotice(context, _saveError!, key: const Key('settingsError')),
        if (_errors.isNotEmpty)
          Text(
            'Fix the marked settings. Nothing was saved.',
            key: const Key('settingsNotSaved'),
            style: sizes.rowTitle(Theme.of(context).textTheme),
          ),
        if (_saved)
          Text(
            'Saved.',
            key: const Key('settingsSaved'),
            style: sizes.rowTitle(Theme.of(context).textTheme),
          ),
        SizedBox(height: sizes.gap),
        Align(
          alignment: Alignment.centerLeft,
          child: pluginButton(
            context,
            key: const Key('settingsSave'),
            label: 'Save',
            filled: true,
            onPressed: _busy ? null : _save,
          ),
        ),
      ],
    );
  }

  Widget _fieldRow(BuildContext context, DhruvaSizes sizes, _Field f) {
    final theme = Theme.of(context);
    final detail = sizes.rowDetail(theme.textTheme);
    if (!f.isArray && f.type == 'boolean' && !f.isChoice) {
      return PluginSwitchRow(
        switchKey: Key('field_${f.name}'),
        title: f.title,
        detail: f.description,
        value: _values[f.name] == true,
        onChanged: (v) {
          _values[f.name] = v;
          _edited(f);
        },
      );
    }
    final head = <Widget>[
      SizedBox(height: sizes.gap),
      Text(f.title, style: sizes.rowTitle(theme.textTheme)),
      if (f.description != null) Text(f.description!, style: detail),
      SizedBox(height: sizes.gapSmall),
    ];
    if (f.isChoice) {
      final chosen = _values[f.name];
      bool on(dynamic c) =>
          f.isArray ? (chosen is List && chosen.contains(c)) : chosen == c;
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ...head,
          for (var i = 0; i < f.choices!.length; i++)
            InkWell(
              key: Key('choice_${f.name}_$i'),
              onTap: () {
                final c = f.choices![i];
                if (f.isArray) {
                  final list = List<dynamic>.of(chosen is List ? chosen : []);
                  list.contains(c) ? list.remove(c) : list.add(c);
                  _values[f.name] = list;
                } else {
                  _values[f.name] = c;
                }
                _edited(f);
              },
              child: ConstrainedBox(
                constraints: BoxConstraints(minHeight: sizes.sheetRow),
                child: Row(
                  children: [
                    Icon(
                      f.isArray
                          ? (on(f.choices![i])
                                ? Icons.check_box
                                : Icons.check_box_outline_blank)
                          : (on(f.choices![i])
                                ? Icons.radio_button_checked
                                : Icons.radio_button_unchecked),
                    ),
                    SizedBox(width: sizes.gap),
                    Expanded(
                      child: Text(
                        '${f.choices![i]}',
                        style: sizes.rowTitle(theme.textTheme),
                      ),
                    ),
                  ],
                ),
              ),
            ),
        ],
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ...head,
        TextField(
          key: Key('field_${f.name}'),
          controller: _text[f.name],
          style: sizes.rowTitle(theme.textTheme),
          keyboardType: f.isNumber && !f.isArray
              ? const TextInputType.numberWithOptions(
                  decimal: true,
                  signed: true,
                )
              : TextInputType.text,
          onChanged: (_) => _edited(f),
          decoration: InputDecoration(
            border: const OutlineInputBorder(),
            suffixText: f.unit,
            helperText: f.isArray ? 'Separate with commas.' : null,
            errorText: _errors[f.name],
            errorMaxLines: 3,
          ),
        ),
      ],
    );
  }
}

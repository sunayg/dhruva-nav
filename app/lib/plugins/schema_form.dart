// SPDX-License-Identifier: GPL-3.0-or-later

/// A plugin's settings page, built from the JSON Schema subset the plugin
/// described (spec §9.7): boolean, integer, number, string, enum and arrays
/// of those, with title, description, default, minimum, maximum, multipleOf
/// and a unit on numbers. The rows are Dhruva's own. There is no Save
/// button: a switch or a choice is kept as it is picked, a box when it is
/// left (or on Enter, − or +). The form checks a value before it saves; the
/// engine checks it again. A value that cannot be saved is said and the
/// last good one stays.
library;

import 'dart:convert';

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import '../widgets/dhruva_page.dart' show errorText;
import '../widgets/step_box.dart';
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

/// Units a plugin may write after a number's title, "Keep up to (MB)": the
/// form shows them after the number instead.
final _titleUnit = RegExp(
  r'^(.+?) \((MB|GB|KB|s|min|h|days|%|m|nm|kn|km|hPa|°C|L)\)$',
);

class _Field {
  _Field(this.name, Map<String, dynamic> o)
    : description = o['description'] as String?,
      isArray = o['type'] == 'array',
      def = o['default'] {
    final items = isArray && o['items'] is Map
        ? Map<String, dynamic>.from(o['items'] as Map)
        : o;
    type = items['type'] as String? ?? _typeOfChoices(items['enum']);
    choices = items['enum'] is List ? List<dynamic>.from(items['enum']) : null;
    final said = o['title'] is String ? o['title'] as String : name;
    final number = type == 'integer' || type == 'number';
    final inTitle = number ? _titleUnit.firstMatch(said) : null;
    title = inTitle?.group(1) ?? said;
    unit = _unitLabels[items['x-unit']] ?? inTitle?.group(2);
    min = (items['minimum'] as num?)?.toDouble();
    max = (items['maximum'] as num?)?.toDouble();
    multiple = (items['multipleOf'] as num?)?.toDouble();
  }

  final String name;
  late final String title;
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

  /// What the form shows.
  final _values = <String, dynamic>{};

  /// What was last saved.
  final _saved = <String, dynamic>{};
  final _text = <String, TextEditingController>{};
  final _focus = <String, FocusNode>{};

  /// The text put in a box for the value in force: other text is typed and
  /// not yet saved.
  final _shown = <String, String>{};
  final _errors = <String, String>{};
  String? _unreadable;

  /// Saves go one at a time, each on top of the last good one.
  Future<void> _queue = Future.value();

  /// Says "Not saved" once the form is gone.
  ScaffoldMessengerState? _messenger;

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
      _values[f.name] = _saved[f.name] = v ?? (f.isArray ? <dynamic>[] : null);
      if (!_isText(f)) continue;
      _shown[f.name] = _show(f, v);
      _text[f.name] = TextEditingController(text: _shown[f.name]);
      final focus = _focus[f.name] = FocusNode();
      focus.addListener(() {
        if (!focus.hasFocus) _commit(f);
      });
    }
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _messenger = ScaffoldMessenger.maybeOf(context);
  }

  @override
  void dispose() {
    // What is still typed is saved, or said not to be.
    for (final f in _fields) {
      if (_isText(f)) _commit(f, leaving: true);
    }
    for (final c in _text.values) {
      c.dispose();
    }
    for (final n in _focus.values) {
      n.dispose();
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

  String _with(_Field f, String text) =>
      f.unit == null ? text : '$text ${f.unit}';

  /// The value of one entry of text, or an error in words.
  (dynamic, String?) _parse(_Field f, String raw) {
    final t = raw.trim();
    if (!f.isNumber) return (t, null);
    final dotted = f.isArray ? t : t.replaceAll(',', '.');
    final n = f.type == 'integer' ? int.tryParse(dotted) : num.tryParse(dotted);
    if (n == null || (n is double && !n.isFinite)) {
      return (
        null,
        f.type == 'integer' && num.tryParse(dotted) != null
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

  /// The value of a whole box, or why it has none.
  (dynamic, String?) _read(_Field f, String text) {
    if (!f.isArray) return _parse(f, text);
    final out = <dynamic>[];
    for (final part in text.split(',')) {
      if (part.trim().isEmpty) continue;
      final (v, err) = _parse(f, part);
      if (err != null) return (null, err);
      out.add(v);
    }
    return (out, null);
  }

  /// [why], and what stays in force.
  String _still(_Field f, String why) {
    final kept = _show(f, _saved[f.name]);
    return kept.isEmpty ? why : '$why Still ${_with(f, kept)}.';
  }

  /// Puts the value in force back in its box.
  void _restore(_Field f) =>
      _text[f.name]!.text = _shown[f.name] = _show(f, _values[f.name]);

  /// Saves what is typed in [f]'s box, if anything is.
  void _commit(_Field f, {bool leaving = false}) {
    final text = _text[f.name]!.text;
    if (text == _shown[f.name]) return;
    // Now, so that Enter and the focus loss that follows save once.
    _shown[f.name] = text;
    final (value, why) = _read(f, text);
    if (why != null) {
      if (leaving) return _sayNotSaved(f, _still(f, why));
      setState(() {
        _restore(f);
        _errors[f.name] = _still(f, why);
      });
      return;
    }
    _save(f, value);
    if (leaving) return;
    setState(() => _restore(f));
  }

  void _step(_Field f, int direction) {
    final typed = num.tryParse(_text[f.name]!.text.trim().replaceAll(',', '.'));
    final from = (typed ?? _values[f.name] as num? ?? f.min ?? 0).toDouble();
    final wide = f.max != null && f.min != null && f.max! - f.min! > 100;
    var next = steppedBy(from, f.multiple ?? (wide ? 10 : 1), direction);
    if (f.min != null && next < f.min!) next = f.min!;
    if (f.max != null && next > f.max!) next = f.max!;
    _text[f.name]!.text = _fmt(next);
    _commit(f);
  }

  /// Shows [value] at once and saves it; back to the last good one if the
  /// engine refuses it.
  void _save(_Field f, dynamic value) {
    _values[f.name] = value;
    _errors.remove(f.name);
    final onSave = widget.onSave;
    _queue = _queue.then((_) async {
      final next = {..._saved, f.name: value};
      try {
        await onSave(jsonEncode(next));
        _saved[f.name] = value;
      } catch (e) {
        final why = _still(f, errorText(e));
        if (!mounted) return _sayNotSaved(f, why);
        setState(() {
          _values[f.name] = _saved[f.name];
          if (_isText(f)) _restore(f);
          _errors[f.name] = why;
        });
      }
    });
  }

  void _sayNotSaved(_Field f, String why) {
    final messenger = _messenger;
    if (messenger == null) return;
    // This can run while the page is taken down: after the frame.
    WidgetsBinding.instance
      ..addPostFrameCallback((_) {
        if (!messenger.mounted) return;
        messenger.showSnackBar(
          SnackBar(content: Text('${f.title} not saved: $why')),
        );
      })
      ..ensureVisualUpdate();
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
      children: [for (final f in _fields) _fieldRow(context, sizes, f)],
    );
  }

  Widget _error(BuildContext context, _Field f) {
    final why = _errors[f.name];
    if (why == null) return const SizedBox.shrink();
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return Padding(
      padding: EdgeInsets.only(top: sizes.gapSmall),
      child: Semantics(
        liveRegion: true,
        child: Text(
          why,
          key: Key('fieldError_${f.name}'),
          style: sizes
              .rowDetail(theme.textTheme)
              ?.copyWith(
                color: theme.extension<DhruvaColors>()!.warning,
                fontWeight: FontWeight.w800,
              ),
        ),
      ),
    );
  }

  Widget _fieldRow(BuildContext context, DhruvaSizes sizes, _Field f) {
    final theme = Theme.of(context);
    final detail = sizes.rowDetail(theme.textTheme);
    if (!f.isArray && f.type == 'boolean' && !f.isChoice) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          PluginSwitchRow(
            switchKey: Key('field_${f.name}'),
            title: f.title,
            detail: f.description,
            value: _values[f.name] == true,
            onChanged: (v) => setState(() => _save(f, v)),
          ),
          _error(context, f),
        ],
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
                  setState(() => _save(f, list));
                } else if (c != chosen) {
                  setState(() => _save(f, c));
                }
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
          _error(context, f),
        ],
      );
    }
    if (f.isNumber && !f.isArray) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          ...head,
          StepBox(
            name: f.title,
            fieldKey: 'field_${f.name}',
            controller: _text[f.name]!,
            focus: _focus[f.name]!,
            unit: f.unit,
            onStep: (d) => _step(f, d),
            onSubmitted: () => _commit(f),
          ),
          _error(context, f),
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
          focusNode: _focus[f.name],
          style: sizes.rowTitle(theme.textTheme),
          textInputAction: TextInputAction.done,
          onSubmitted: (_) => _commit(f),
          decoration: InputDecoration(
            border: const OutlineInputBorder(),
            suffixText: f.unit,
            helperText: f.isArray ? 'Separate with commas.' : null,
          ),
        ),
        _error(context, f),
      ],
    );
  }
}

#!/usr/bin/env python3
"""Write po/markshot.pot from the strings marked in src/.

Marked text: tr("…"), N_("…") and ngettext("…", "…", n). A small extractor
instead of xgettext, because the build image's xgettext (0.21) can't read
Rust. Run with `make pot`.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
STRING = r'"((?:[^"\\]|\\.)*)"'
SINGLE = re.compile(r'\b(?:tr|N_)\(\s*' + STRING + r'\s*[,)]')
PLURAL = re.compile(r'\bngettext\(\s*' + STRING + r'\s*,\s*' + STRING, re.S)


def unescape(text):
    """Rust string escapes → the real text, then re-escaped for a .po file."""
    text = re.sub(r'\\\n\s*', '', text)  # line continuation
    out = []
    i = 0
    while i < len(text):
        c = text[i]
        if c == '\\' and i + 1 < len(text):
            nxt = text[i + 1]
            out.append({'n': '\\n', 't': '\\t', '"': '\\"', '\\': '\\\\'}.get(nxt, nxt))
            i += 2
        else:
            out.append(c)
            i += 1
    return ''.join(out)


def line_of(source, offset):
    return source.count('\n', 0, offset) + 1


def main():
    entries = {}  # msgid (or (msgid, plural)) → [references]
    for path in sorted((ROOT / 'src').rglob('*.rs')):
        source = path.read_text(encoding='utf-8')
        # Leave out unit tests.
        cut = source.find('#[cfg(test)]\nmod tests')
        if cut >= 0:
            source = source[:cut]
        rel = path.relative_to(ROOT)
        for m in SINGLE.finditer(source):
            key = unescape(m.group(1))
            entries.setdefault(key, []).append(f'{rel}:{line_of(source, m.start())}')
        for m in PLURAL.finditer(source):
            key = (unescape(m.group(1)), unescape(m.group(2)))
            entries.setdefault(key, []).append(f'{rel}:{line_of(source, m.start())}')

    out = [
        '# Translations template for MarkShot.',
        '# This file is distributed under the same licence as MarkShot (MIT).',
        '#',
        'msgid ""',
        'msgstr ""',
        '"Project-Id-Version: markshot\\n"',
        '"MIME-Version: 1.0\\n"',
        '"Content-Type: text/plain; charset=UTF-8\\n"',
        '"Content-Transfer-Encoding: 8bit\\n"',
        '"Plural-Forms: nplurals=INTEGER; plural=EXPRESSION;\\n"',
        '',
    ]
    for key, refs in entries.items():
        out.append('#: ' + ' '.join(refs))
        if '{}' in (key if isinstance(key, str) else key[0]):
            out.append('#, no-c-format')
        if isinstance(key, tuple):
            out += [f'msgid "{key[0]}"', f'msgid_plural "{key[1]}"', 'msgstr[0] ""', 'msgstr[1] ""', '']
        else:
            out += [f'msgid "{key}"', 'msgstr ""', '']
    target = ROOT / 'po' / 'markshot.pot'
    target.write_text('\n'.join(out), encoding='utf-8')
    print(f'{target.relative_to(ROOT)}: {len(entries)} strings', file=sys.stderr)


if __name__ == '__main__':
    main()

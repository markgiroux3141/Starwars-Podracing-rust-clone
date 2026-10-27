"""genmut specs by line number (session 15).

    python linemut.py FILE IN.json > OUT.json

IN: {"defaults": {...}, "mutants": [{"fn": "func_X", "lineno": N, "new":
"...", "why": ..., "also": [{"lineno": M, "new": ...}]}]} with N the
1-based line number in FILE. Writes genmut entries with "line" (the
stripped text) and "nth" (which of the identical lines in the function it
is). Text editing only.
"""
import json
import sys

path, spec = sys.argv[1], json.load(open(sys.argv[2], encoding='utf-8'))
lines = open(path, encoding='utf-8').read().replace('\r\n', '\n').split('\n')


def locate(fn, lineno):
    start = next(k for k, l in enumerate(lines) if f'fn {fn}(' in l)
    end = next(k for k in range(start, len(lines)) if lines[k] == '}')
    i = lineno - 1
    if not start <= i <= end:
        sys.exit(f'{fn}: line {lineno} outside the function ({start + 1}..{end + 1})')
    text = lines[i].strip()
    nth = sum(1 for k in range(start, i) if lines[k].strip() == text)
    return text, nth


out = []
for m in spec['mutants']:
    text, nth = locate(m['fn'], m['lineno'])
    e = {k: v for k, v in m.items() if k not in ('lineno', 'also')}
    e['line'], e['nth'] = text, nth
    if 'also' in m:
        e['also'] = []
        for a in m['also']:
            t, n = locate(m['fn'], a['lineno'])
            e['also'].append({'line': t, 'nth': n, 'new': a['new']})
    out.append(e)
json.dump({'defaults': spec['defaults'], 'mutants': out}, sys.stdout, indent=1)

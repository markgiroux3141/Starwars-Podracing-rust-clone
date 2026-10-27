"""Add callees to game::imports in address order (session 15).

    python add_imports.py "func_X:comment" ["func_Y:comment" ...]

Run from the repo root. Skips names already present. Text editing only.
"""
import re
import sys

p = 'crates/game/src/imports.rs'
s = open(p, encoding='utf-8').read()
crlf = '\r\n' in s
s = s.replace('\r\n', '\n')
start = s.index('recomp_imports! {\n') + len('recomp_imports! {\n')
end = s.index('\n}', start)
lines = s[start:end].split('\n')
entry = re.compile(r'^    (func_[0-9A-F]{8}),')
for arg in sys.argv[1:]:
    name, _, comment = arg.partition(':')
    if any(entry.match(l) and entry.match(l).group(1) == name for l in lines):
        print(f'{name}: already there', file=sys.stderr)
        continue
    new = f'    {name}, // {comment}' if comment else f'    {name},'
    addr = int(name[5:], 16)
    at = len(lines)
    for k, l in enumerate(lines):
        m = entry.match(l)
        if m and int(m.group(1)[5:], 16) > addr:
            at = k
            break
    else:
        # after the last func_ entry
        at = max(k for k, l in enumerate(lines) if entry.match(l)) + 1
    lines.insert(at, new)
    print(f'{name}: added', file=sys.stderr)
s = s[:start] + '\n'.join(lines) + s[end:]
if crlf:
    s = s.replace('\n', '\r\n')
open(p, 'w', encoding='utf-8', newline='').write(s)

"""Prepare a translator draft for tidying (session 10, kept in tools/ since session 16).

    python prepass.py DRAFT.rs > OUT.rs

- `ctx.fpr[` -> `f[`
- after each `let g = &mut ctx.gpr;` add `let f = &mut ctx.fpr;` (same indent)
- `(0 as u32)` -> `(0)`
- `let (mut lo, mut hi) = (0u64, 0u64);` is reported (fix by hand: `let (lo, _) = ...`)

Afterwards: remove unused `let f`, flatten labelled blocks whose paths end
in the same code. Text editing only.
"""
import re
import sys

s = open(sys.argv[1], encoding='utf-8').read().replace('\r\n', '\n')
s = s.replace('ctx.fpr[', 'f[')
s = s.replace('(0 as u32)', '(0)')
out = []
for line in s.split('\n'):
    out.append(line)
    m = re.match(r'(\s*)let g = &mut ctx\.gpr;$', line)
    if m:
        out.append(f'{m.group(1)}let f = &mut ctx.fpr;')
s = '\n'.join(out)
if 'let (mut lo, mut hi)' in s:
    print('lo/hi locals: fix by hand', file=sys.stderr)
sys.stdout.reconfigure(encoding='utf-8', newline='\n')
sys.stdout.write(s)

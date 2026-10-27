"""Insert ports into a game module in address order (session 15).

    python insert_ports.py MODULE.rs PORT.rs [PORT.rs ...]

Each PORT file holds one or more ports: a `///` doc block followed by
`pub unsafe extern "C" fn func_XXXXXXXX(`, plus any helper items after it
up to the next port's doc block (inserted with it); refuses a file with
anything before its first port. Each is inserted before the doc
block (and any attributes) of the module's first function with a higher
address, or appended at the end. Refuses a function already present.
Reports `crate::recomp::` helpers the ports use that the module's `use`
line lacks. Text editing only.
"""
import re
import sys

FN = re.compile(r'^pub unsafe extern "C" fn func_([0-9A-F]{8})\(', re.M)


def split_ports(text):
    """[(addr, text)] with each port's leading doc/attr block."""
    lines = text.replace('\r\n', '\n').split('\n')
    ports = []
    starts = [k for k, l in enumerate(lines) if FN.match(l)]
    if not starts:
        sys.exit('no port found')
    # anything before the first port's doc block would be dropped silently
    b = starts[0]
    while b > 0 and (lines[b - 1].startswith('///') or lines[b - 1].startswith('#[')):
        b -= 1
    if any(l.strip() for l in lines[:b]):
        sys.exit(f'text before the first port (lines 1..{b}): move helpers after a port')
    for n, k in enumerate(starts):
        b = k
        while b > 0 and (lines[b - 1].startswith('///') or lines[b - 1].startswith('#[')):
            b -= 1
        if n + 1 < len(starts):
            # up to the next port's doc block: helpers after a port stay with it
            e = starts[n + 1]
            while e > 0 and (lines[e - 1].startswith('///') or lines[e - 1].startswith('#[')):
                e -= 1
        else:
            e = len(lines)
        ports.append((int(FN.match(lines[k]).group(1), 16), '\n'.join(lines[b:e]).rstrip('\n')))
    return ports


mod = sys.argv[1]
src = open(mod, encoding='utf-8').read()
crlf = '\r\n' in src
src = src.replace('\r\n', '\n')
for p in sys.argv[2:]:
    for addr, body in split_ports(open(p, encoding='utf-8').read()):
        name = f'func_{addr:08X}'
        if re.search(rf'fn {name}\(', src):
            sys.exit(f'{name} already in {mod}')
        lines = src.split('\n')
        at = None
        for k, l in enumerate(lines):
            m = FN.match(l)
            if m and int(m.group(1), 16) > addr:
                b = k
                while b > 0 and (lines[b - 1].startswith('///') or lines[b - 1].startswith('#[')):
                    b -= 1
                at = b
                break
        if at is None:
            src = src.rstrip('\n') + '\n\n' + body + '\n'
        else:
            src = '\n'.join(lines[:at] + body.split('\n') + [''] + lines[at:])
        print(f'{name} inserted' + (' at end' if at is None else f' before line {at + 1}'), file=sys.stderr)
        used = set(re.findall(r'\b(addu|call|div|divu|enter|fpu|lb|lbu|ld|lh|lhu|li|lw|lwl|lwr|mult|multu|s32|sb|sd|sh|sll|sllv|slt|sltu|sra|srav|srl|srlv|subu|sw|swl|swr|ddiv|ddivu|dmult|dmultu|Fpr)\b(?=[(:])', body))
        m = re.search(r'use crate::recomp::\{([^}]*)\};', src)
        have = set(x.strip() for x in m.group(1).split(',')) if m else set()
        missing = sorted(u for u in used if u not in have)
        if missing:
            print(f'  {name}: module `use crate::recomp` lacks {", ".join(missing)}', file=sys.stderr)
if crlf:
    src = src.replace('\n', '\r\n')
open(mod, 'w', encoding='utf-8', newline='').write(src)

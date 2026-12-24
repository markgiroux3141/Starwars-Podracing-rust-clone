"""Mutation testing with one build: every mutant is compiled in, an environment variable picks one (session 16).

    .venv/Scripts/python tools/mutswitch.py WORKDIR SPEC.json [--jobs N] [--list] [--only K ...]

tools/mutants.py rebuilds for each mutant. This copies the workspace's
sources to WORKDIR (outside the repo, kept between runs with its target
directory), replaces each function under test there by a dispatcher over
copies of itself, one line changed in each, builds the test once, and runs
the test binary once per mutant, N at a time (default CPUs / 2, two test
threads each). The repo's own sources are never mutated.

SPEC: {"module": "misc", "test": "depth3_X", "functions": {"func_X":
["test filter", ...]}, "extra": [{"fn": "func_X", "line": "exact stripped
line", "nth": 0, "new": "replacement", "why": "..."}], "equivalent":
{"func_X": {"stripped line => replacement": "argument"}}}. A key of
"functions" may be a private helper; its filters are the tests reaching it.

Rules, for every line of a function (its safety prologue `enter` aside):
stores and register writes dropped; conditions negated, `<` made `<=`;
`slt`/`sltu`, `lh`/`lhu`, `lb`/`lbu`, `sra`/`srl` exchanged; memory offsets
moved by the access's width; `li` constants, immediates and added
constants changed; float `+ - * /` exchanged and operands swapped for `-`
and `/`; truncations made nearest; products fused into the add that uses
them (straight-line code only).

Mutants that don't compile are dropped (counted). A mutant is caught when a
test fails, the process dies, or it runs past the timeout (10 times the
baseline, at least 60 s). The baseline (mutant 0) runs first, alone and
under load, and must pass. Exit status 1 if a mutant not listed as
equivalent was missed.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
argv = sys.argv[1:]
work, spec = os.path.abspath(argv[0]), json.load(open(argv[1], encoding='utf-8'))
opts = argv[2:]
jobs = int(opts[opts.index('--jobs') + 1]) if '--jobs' in opts else max(1, (os.cpu_count() or 4) // 2)
only = [int(x) for x in opts[opts.index('--only') + 1:]] if '--only' in opts else None

WIDTH = {'lw': 4, 'sw': 4, 'lh': 2, 'lhu': 2, 'sh': 2, 'lb': 1, 'lbu': 1, 'sb': 1, 'ld': 8, 'sd': 8}
SWAP = [('slt(', 'sltu('), ('sltu(', 'slt('), ('lh(', 'lhu('), ('lhu(', 'lh('), ('lbu(', 'lb('), ('lb(', 'lbu('),
        ('sra(', 'crate::recomp::srl('), ('srl(', 'crate::recomp::sra(')]


def num(t):
    return int(t.replace('_', ''), 0)


def rules(lines):
    """(line index, replacement, rule) for the body lines."""
    out = []
    products = {}  # fpr -> (p, q, 'fl' | 'd') while p and q still hold
    for i, l in enumerate(lines):
        s = l.strip()
        if not s or s.startswith('//') or 'enter(rdram' in s or s in ('let m = &mut mem;', '}', '} else {', 'loop {', 'break;'):
            if '}' in s or 'loop' in s:
                products.clear()
            continue
        if s.startswith('let ') and '&mut ctx' in s:
            continue
        add = lambda new, why: out.append((i, new, why)) if new != s else None
        if s.startswith('call(') or s.startswith('unsafe fn') or s.startswith('pub unsafe'):
            products.clear()
            if s.startswith('call('):
                add('', 'call dropped')
            continue
        m = re.match(r'(if|\} else if) (.*) \{$', s)
        if m:
            products.clear()
            add(f'{m[1]} !({m[2]}) {{', 'negated')
            if ' < ' in m[2]:
                add(s.replace(' < ', ' <= '), '< as <=')
            if ' > ' in m[2]:
                add(s.replace(' > ', ' >= '), '> as >=')
            continue
        if re.match(r'((?:io_|any_)?sw|sh|sb|sd|g\[|ctx\.gpr\[|f\[|ctx\.fpr\[)', s) and s.endswith(';') and s.count('(') == s.count(')'):
            add('', 'dropped')
        for a, b in SWAP:
            if re.search(r'(?<![\w:])' + re.escape(a), s):
                add(re.sub(r'(?<![\w:])' + re.escape(a), b, s), f'{a[:-1]} as {b[:-1]}')
        for m in re.finditer(r'(?<!\w)((?:io_|any_)?[ls]w|lhu?|sh|lbu?|sb|ld|sd)\(m, (g\[\w+\]|ctx\.gpr\[\w+\]|li\(\w+\)), (-?\w+)', s):
            w = WIDTH[m[1].split('_')[-1]]
            new = f'{m[1]}(m, {m[2]}, ' + (str(num(m[3]) + w) if re.match('-?[0-9]', m[3]) else f'{m[3]} + {w}')
            add(s[:m.start()] + new + s[m.end():], 'offset')
        for m in re.finditer(r'(?<!\w)li\((0x[0-9A-F_]+)\)', s):
            v = num(m[1])
            step = 0x1_0000 if v & 0xFFFF == 0 else 4
            add(s[:m.start()] + f'li({(v + step) & 0xFFFF_FFFF:#x})' + s[m.end():], 'constant')
        m = re.search(r'(?:addu\(g\[\w+\], |& |\| |= |s[lr][la]\(g\[\w+\], |slt\w?\(g\[\w+\], )(0x[0-9A-F_]+|\d+)(\)?;)', s)
        if m:
            add(s[:m.start(1)] + str(num(m[1]) + 1) + s[m.end(1):], 'immediate')
        m = re.search(r'\((-0x[0-9A-F]+|-\d+)i64\) as u64', s)
        if m and 'g[SP]' not in s:
            add(s[:m.start(1)] + str(num(m[1]) + 1) + s[m.end(1):], 'immediate')
        if 'trunc_w_' in s:
            add(re.sub(r'fpu::trunc_w_([sd])\((.*)\)\);$', r'(\2.round_ties_even() as i32 as u32));', s), 'truncation as nearest')
        m = re.match(r'f\[(\w+)\]\.set_(fl|d)\(f\[(\w+)\]\.\2\(\) ([-+*/]) f\[(\w+)\]\.\2\(\)\);$', s)
        if m:
            d, k, a, op, b = m.groups()
            mk = lambda x, o, y: f'f[{d}].set_{k}(f[{x}].{k}() {o} f[{y}].{k}());'
            add(mk(a, {'+': '-', '-': '+', '*': '/', '/': '*'}[op], b), 'operator')
            if op in '-/':
                add(mk(b, op, a), 'operands swapped')
            for x, c, first in ((a, b, True), (b, a, False)):
                if op in '+-' and x in products and products[x][2] == k:
                    p, q, _ = products[x]
                    neg_c = '-' if op == '-' and first else ''
                    neg_p = '-' if op == '-' and not first else ''
                    add(f'f[{d}].set_{k}(({neg_p}f[{p}].{k}()).mul_add(f[{q}].{k}(), {neg_c}f[{c}].{k}()));', 'fused')
        w = re.match(r'f\[(\w+)\]\.', s)
        if w:
            d = w[1]
            products = {r: v for r, v in products.items() if r != d and d not in v[:2]}
            if m and m[4] == '*' and d not in (m[3], m[5]):
                products[d] = (m[3], m[5], m[2])
    return out


def function(src, name):
    m = re.search(r'^(pub )?(unsafe )?(extern "C" )?fn ' + name + r'\((.*?)\)( -> [^{]+)? \{$', src, re.M)
    if not m:
        sys.exit(f'{name}: not found')
    end = src.index('\n}\n', m.end()) + 2
    return m, src[m.end() + 1:end], m.start(), end


def split_params(text):
    """At the commas outside every bracket, `<..>` included (but not the arrow's)."""
    out, depth, cur = [], 0, ''
    for i, c in enumerate(text):
        depth += (c in '([<') - (c in ')]>' and not (c == '>' and text[i - 1:i] == '-'))
        if c == ',' and depth == 0:
            out.append(cur)
            cur = ''
        else:
            cur += c
    return [x for x in out + [cur] if x.strip()]


def generate(src, bad):
    mutants = []
    for name in spec['functions']:
        m, body, start, end = function(src, name)
        lines = body.split('\n')[:-1]
        todo = rules(lines)
        for e in (x for x in spec.get('extra', []) if x['fn'] == name):
            at = [i for i, l in enumerate(lines) if l.strip() == e['line']]
            if e.get('nth', 0) >= len(at):
                sys.exit(f"{name}: no line {e['line']!r} (nth {e.get('nth', 0)})")
            todo.append((at[e.get('nth', 0)], e['new'], e.get('why', 'extra')))
        params, ret = m[4], m[5] or ''
        # Split at the commas outside brackets: a parameter may be a tuple pattern,
        # its type a list of lists.
        args = ', '.join(p.split(':')[0].strip() for p in split_params(params))
        copies, arms = [], []
        for i, new, why in todo:
            k = len(mutants) + 1
            old = lines[i].strip()
            mutants.append({'id': k, 'fn': name, 'line': i + 1, 'old': old, 'new': new, 'why': why})
            if k in bad:
                continue
            body2 = '\n'.join(lines[:i] + [new + f' // MUTANT {k}'] + lines[i + 1:])
            copies.append(f'#[allow(warnings)]\nunsafe fn {name}__m{k}({params}){ret} {{ // BEGIN {k}\n{body2}\n}}\n')
            arms.append(f'        {k} => {name}__m{k}({args}),')
        sig = src[m.start():m.end()]
        disp = (sig + '\n    unsafe { match crate::mutant() {\n' + '\n'.join(arms) + f'\n        _ => {name}__m0({args}),\n    }} }}\n}}\n\n'
                + f'#[allow(warnings)]\nunsafe fn {name}__m0({params}){ret} {{\n' + '\n'.join(lines) + '\n}\n\n' + '\n'.join(copies))
        src = src[:start] + disp + src[end:]
    return src, mutants


def sync():
    """The workspace's sources in WORKDIR; unchanged files keep their mtime (incremental builds)."""
    for d in ('crates', 'xtask', '.cargo', 'rom', 'symbols'):
        for base, dirs, files in os.walk(os.path.join(ROOT, d)):
            rel = os.path.relpath(base, ROOT)
            os.makedirs(os.path.join(work, rel), exist_ok=True)
            for f in files:
                copy(os.path.join(rel, f))
    for f in ('Cargo.toml', 'Cargo.lock', 'baserom.z64', 'recomp.toml'):
        copy(f)


def copy(rel):
    a, b = os.path.join(ROOT, rel), os.path.join(work, rel)
    if os.path.exists(b) and os.path.getsize(a) == os.path.getsize(b) and open(a, 'rb').read() == open(b, 'rb').read():
        return
    shutil.copyfile(a, b)


def write(path, text):
    if not os.path.exists(path) or open(path, encoding='utf-8', newline='').read() != text:
        open(path, 'w', encoding='utf-8', newline='').write(text)


env = dict(os.environ, CARGO_TARGET_DIR=os.path.join(work, 'target'), CARGO_PROFILE_DEV_DEBUG='0', CARGO_PROFILE_TEST_DEBUG='0',
           RACER_GENERATED_DIR=os.path.join(ROOT, 'generated'), RACER_N64RECOMP_DIR=os.path.join(ROOT, 'third_party', 'N64Recomp'),
           PROPTEST_MAX_SHRINK_ITERS='0', PROPTEST_DISABLE_FAILURE_PERSISTENCE='1', RUST_BACKTRACE='0', RUST_TEST_THREADS='2')


def build(src):
    """The test executable, dropping mutants that don't compile."""
    bad = set()
    for _ in range(12):
        text, mutants = generate(src, bad)
        write(module, text)
        r = subprocess.run(['cargo', 'test', '-p', 'difftest', '--test', spec['test'], '--no-run', '--message-format=json'],
                           cwd=work, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding='utf-8')
        msgs = [json.loads(l) for l in r.stdout.splitlines() if l.startswith('{')]
        if r.returncode == 0:
            exe = next(x['executable'] for x in msgs if x.get('executable') and x['target']['name'] == spec['test'])
            return exe, mutants, bad
        tl, new = text.split('\n'), set()
        for x in msgs:
            e = x.get('message') or {}
            if x.get('reason') != 'compiler-message' or e.get('level') != 'error':
                continue
            for sp in e['spans']:
                for k in range(min(sp['line_start'], len(tl)) - 1, -1, -1):
                    b = re.search(r'// BEGIN (\d+)$', tl[k])
                    if b:
                        new.add(int(b[1]))
                        break
        if not new - bad:
            sys.exit(r.stderr[-6000:] + '\n'.join((x.get('message') or {}).get('rendered', '') or '' for x in msgs if x.get('reason') == 'compiler-message')[-6000:])
        print(f'{len(new - bad)} do not compile: {sorted(new - bad)[:8]}', file=sys.stderr)
        last = '\n'.join((x.get('message') or {}).get('rendered', '') or '' for x in msgs if x.get('reason') == 'compiler-message' and (x.get('message') or {}).get('level') == 'error')
        bad |= new
    sys.exit('still not compiling\n' + last[-3000:])


def run(k, filters, limit):
    """(caught, how, seconds): stops at the first failing test."""
    t = time.time()
    p = subprocess.Popen([exe, *filters], cwd=os.path.join(work, 'crates', 'difftest'), env=dict(env, MUTANT=str(k)),
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding='utf-8', errors='replace')
    late = []
    timer = threading.Timer(limit, lambda: (late.append(1), p.kill()))
    timer.start()
    how, ran = None, 0
    for line in p.stdout:
        ran += line.startswith('test ') and line.rstrip().endswith('... ok')
        if line.startswith('test ') and line.rstrip().endswith('FAILED'):
            how = line.split()[1]
            p.kill()
            break
    p.stdout.close()
    code = p.wait()
    timer.cancel()
    if how is None and late:
        how = 'timeout'
    if how is None and code:
        how = f'exit {code & 0xFFFFFFFF:#x}'
    if how is None and not ran:
        how = 'NO TESTS RAN'
    return how, time.time() - t


t0 = time.time()
os.makedirs(work, exist_ok=True)
module = os.path.join(work, 'crates', 'game', 'src', spec['module'] + '.rs')
src = open(os.path.join(ROOT, 'crates', 'game', 'src', spec['module'] + '.rs'), encoding='utf-8', newline='').read().replace('\r\n', '\n')
if '--list' in opts:
    for m in generate(src, set())[1]:
        print(m['id'], m['fn'], m['line'], m['why'], '|', m['old'], '=>', m['new'])
    sys.exit()
skip = {os.path.join('crates', 'game', 'src', spec['module'] + '.rs'), os.path.join('crates', 'game', 'src', 'lib.rs')}
_copy, copy = copy, lambda rel: None if rel in skip else _copy(rel)
sync()
lib = open(os.path.join(ROOT, 'crates', 'game', 'src', 'lib.rs'), encoding='utf-8', newline='').read()
write(os.path.join(work, 'crates', 'game', 'src', 'lib.rs'), lib + '''
/// Which mutant runs (tools/mutswitch.py; this copy only).
pub fn mutant() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *M.get_or_init(|| std::env::var("MUTANT").ok().and_then(|v| v.parse().ok()).unwrap_or(0))
}
''')
exe, mutants, bad = build(src)
print(f'{len(mutants)} mutants, {len(bad)} not compiling, built in {time.time() - t0:.0f} s', flush=True)
base, ran_before = {}, {}
wanted = {m['fn'] for m in mutants if only is None or m['id'] in only}
for fn, filters in spec['functions'].items():
    if fn not in wanted:
        continue
    # (Functions with the same tests have the same baseline.)
    how, dt = ran_before.get(tuple(filters)) or run(0, filters, 900)
    ran_before[tuple(filters)] = (how, dt)
    if how:
        sys.exit(f'baseline of {fn} fails: {how}')
    base[fn] = dt
print('baseline:', ', '.join(f'{f} {t:.1f} s' for f, t in base.items()), flush=True)
todo = [m for m in mutants if m['id'] not in bad and (only is None or m['id'] in only)]
t0 = time.time()
with ThreadPoolExecutor(jobs) as ex:
    # Baselines among the mutants: the tests must pass under the same load.
    loaded = [ex.submit(run, 0, list(f), 900) for f in ran_before]
    res = list(ex.map(lambda m: run(m['id'], spec['functions'][m['fn']], max(60, 10 * base[m['fn']])), todo))
    for fut in loaded:
        if fut.result()[0]:
            sys.exit(f'baseline under load fails: {fut.result()[0]}')
missed = []
hows = {}
for m, (how, dt) in zip(todo, res):
    hows[how and ('timeout' if how == 'timeout' else 'died' if how.startswith('exit') else 'NO TESTS' if how.startswith('NO') else 'failed')] = \
        hows.get(how and ('timeout' if how == 'timeout' else 'died' if how.startswith('exit') else 'NO TESTS' if how.startswith('NO') else 'failed'), 0) + 1
    if how is None:
        missed.append(m)
print(f'{len(todo)} run in {time.time() - t0:.0f} s: {len(todo) - len(missed)} caught ({hows}), {len(missed)} missed')
eq = spec.get('equivalent', {})
open_ = 0
for m in missed:
    why = eq.get(m['fn'], {}).get(f"{m['old']} => {m['new']}")
    open_ += why is None
    print(f"  {m['id']} {m['fn']}:{m['line']} [{m['why']}] {m['old']} => {m['new'] or '(dropped)'}" + (f'   EQUIVALENT: {why}' if why else ''))
sys.exit(1 if open_ else 0)

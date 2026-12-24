"""Run the workspace's test binaries side by side (session 16).

    .venv/Scripts/python tools/run_tests.py [--jobs N] [--cpus N] [--log DIR] [CARGO TEST ARGS ...]

`cargo test --no-fail-fast` runs its test binaries one after another. This
builds them once (`cargo test --no-run` with the given arguments, default
`--workspace`), then runs N at a time (default 4), each from its package's
directory as cargo does, with RUST_TEST_THREADS = CPUs / N so the machine
isn't oversubscribed (--cpus: how many of them to use, to run two suites at
once on half the machine each). The longest binaries of the last run go first. Doc
tests run last. Doesn't start with less than 30 GB free, and after building deletes the test programs of earlier
builds that no kind of run (cargo's arguments) uses any more. Prints every failing binary's output and the totals; exit
status 1 if anything failed.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

args = sys.argv[1:]
jobs, cpus, log = 4, os.cpu_count() or 4, None
while args and args[0] in ('--jobs', '--cpus', '--log'):
    if args[0] == '--jobs':
        jobs = int(args[1])
    elif args[0] == '--cpus':
        cpus = int(args[1])
    else:
        log = args[1]
    args = args[2:]
if log:
    os.makedirs(log, exist_ok=True)
args = args or ['--workspace']

ROOM = 30
free = shutil.disk_usage('.').free / 2**30
if free < ROOM:
    sys.exit(f'only {free:.1f} GB free on this drive, {ROOM} wanted: not started (target/debug can be deleted, it is all built again)')

t0 = time.time()
b = subprocess.run(['cargo', 'test', '--no-run', '--message-format=json-render-diagnostics', *args],
                   stdout=subprocess.PIPE, text=True, encoding='utf-8')
if b.returncode:
    sys.exit(b.returncode)
bins = []
for line in b.stdout.splitlines():
    m = json.loads(line) if line.startswith('{') else {}
    if m.get('reason') == 'compiler-artifact' and m.get('executable') and m['profile']['test']:
        bins.append((m['target']['name'], m['executable'], os.path.dirname(m['manifest_path'])))
print(f'built {len(bins)} test binaries in {time.time() - t0:.0f} s', flush=True)



def clear_old():
    """Cargo leaves a program there for good when its name's number changes. What another run may be building just now is
    younger than two hours."""
    path = 'target/test_binaries.json'
    used = json.load(open(path)) if os.path.exists(path) else {}
    used[' '.join(args)] = [os.path.splitext(os.path.basename(exe))[0].lower() for _, exe, _ in bins]
    json.dump(used, open(path, 'w'))
    keep = {n for names in used.values() for n in names}
    ours = {n.rsplit('-', 1)[0] for n in keep}
    count = size = 0
    for f in os.scandir('target/debug/deps'):
        stem = f.name.split('.', 1)[0].lower()
        if not re.fullmatch(r'.+-[0-9a-f]{16}', stem) or stem in keep or stem.rsplit('-', 1)[0] not in ours:
            continue
        # (Not the libraries: those have the crates' names too, but `lib` before them, or no program beside them.)
        if not f.name.lower().endswith(('.exe', '.pdb', '.o')) or time.time() - f.stat().st_mtime < 7200:
            continue
        try:
            n = f.stat().st_size
            os.remove(f.path)
            count, size = count + 1, size + n
        except OSError:
            pass  # still running
    if count:
        print(f'deleted {count} files of earlier builds, {size / 2**30:.1f} GB', flush=True)


clear_old()
times_path = 'target/test_times.json'
times = json.load(open(times_path)) if os.path.exists(times_path) else {}
bins.sort(key=lambda x: -times.get(x[0], 1e9))
env = dict(os.environ, RUST_TEST_THREADS=str(max(1, cpus // jobs)))


def run(x):
    name, exe, cwd = x
    t = time.time()
    r = subprocess.run([exe], cwd=cwd, env=dict(env, CARGO_MANIFEST_DIR=cwd), stdout=subprocess.PIPE,
                       stderr=subprocess.STDOUT, text=True, encoding='utf-8', errors='replace')
    if log:
        open(os.path.join(log, f'{name}.log'), 'w', encoding='utf-8').write(r.stdout)
    return name, r.returncode, r.stdout, time.time() - t


passed = failed = ignored = 0
bad = []
t0 = time.time()
with ThreadPoolExecutor(jobs) as ex:
    for name, code, out, dt in ex.map(run, bins):
        times[name] = dt
        m = re.search(r'^test result: .*?(\d+) passed; (\d+) failed; (\d+) ignored', out, re.M)
        if m:
            passed, failed, ignored = passed + int(m[1]), failed + int(m[2]), ignored + int(m[3])
        if code or not m:
            bad.append(name)
            print(f'=== {name}: exit {code}\n{out[-6000:]}', flush=True)
json.dump(times, open(times_path, 'w'))
print(f'{len(bins)} binaries in {time.time() - t0:.0f} s: {passed} passed, {failed} failed, {ignored} ignored')
print('slowest:', ', '.join(f'{n} {t:.0f} s' for n, t in sorted(times.items(), key=lambda x: -x[1])[:8]))
if any(a.startswith('--test') for a in args):
    doc = 0
else:
    doc = subprocess.run(['cargo', 'test', '--doc', '--quiet', *args]).returncode
if bad:
    print('FAILED:', ', '.join(bad))
sys.exit(1 if bad or doc else 0)

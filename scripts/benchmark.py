#!/usr/bin/env python3
import json
import os
import statistics
import subprocess
import time
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
extension = ROOT / 'extension/build/modules/tracelens.so'
directory = ROOT / '.tracelens/benchmark'
directory.mkdir(parents=True, exist_ok=True)
modes = {}
for mode in ['plain', 'loaded', 'recording']:
    samples = []
    for _ in range(5):
        command = ['php', '-n']
        if mode != 'plain':
            command += ['-d', f'extension={extension}']
        command += ['tests/fixtures/benchmark.php']
        environment = dict(os.environ, RECORD='1' if mode == 'recording' else '0',
                           TRACELENS_DIR=str(directory))
        start = time.perf_counter()
        output = subprocess.check_output(command, cwd=ROOT, env=environment, text=True)
        samples.append(time.perf_counter() - start)
        assert output == '499500', (mode, output)
    modes[mode] = {'median_seconds': statistics.median(samples)}
modes['trace_bytes'] = [p.stat().st_size for p in directory.glob('*.json')]
print(json.dumps(modes, indent=2))

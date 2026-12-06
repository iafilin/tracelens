#!/usr/bin/env python3
"""Verify registered callbacks, HTTP, Artisan and database reset in the disposable app."""
import json
import os
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / 'examples/laravel'
registry = APP / 'tracelens.json'
config = json.loads(registry.read_text())
if os.getenv('TRACELENS_TEST_SAIL') == '1':
    config.update(runtime='sail', container_root='/workspace/examples/laravel')
    for name, scenario in config['scenarios'].items():
        scenario['args'] = ['artisan', 'tracelens:run', name]
else:
    config['runtime'] = 'local'
    for name, scenario in config['scenarios'].items():
        scenario['args'] = ['-d', f'extension={ROOT}/extension/build/modules/tracelens.so',
                            '-d', 'opcache.enable=0', 'artisan', 'tracelens:run', name]
registry.write_text(json.dumps(config, indent=2))
command = [str(ROOT / 'target/release/tracelens'), '--dir', str(APP / '.tracelens'), '--config', str(registry)]


def run(name, subtotal):
    output = subprocess.check_output(command + ['run', name, '--input', json.dumps({'subtotal': subtotal})], text=True)
    result = json.loads(output)
    assert result['status'] == 'complete', result
    return result


baseline = run('delivery', 510000)
assert baseline['result']['shipping'] == 0
for _ in range(2):
    http = run('http-delivery', 500000)
    assert http['result']['status'] == 200
    assert http['result']['body'] == {'subtotal': 500000, 'shipping': 30000, 'rows': 1}
    artisan = run('artisan-delivery', 500100)
    assert artisan['result']['exit_code'] == 0
    assert json.loads(artisan['result']['output']) == {'shipping': 0, 'rows': 1}
print('Laravel acceptance passed: callback, HTTP, Artisan, complete traces, repeated clean database')

#!/usr/bin/env python3
"""Check local API authorization, validation and concurrent annotation writes."""
import concurrent.futures
import json
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CLI = ROOT / 'target/release/tracelens'
with tempfile.TemporaryDirectory(prefix='tracelens-api-') as temporary:
    directory = Path(temporary)
    config = json.loads((ROOT / 'tracelens.json').read_text())
    scenario = config['scenarios']['delivery']
    scenario['args'] = ['-n', '-d', f'extension={ROOT}/extension/build/modules/tracelens.so',
                        '-r', f'usleep(300000); require "{ROOT}/examples/delivery.php";']
    (directory / 'registry.json').write_text(json.dumps(config))
    prefix = [str(CLI), '--dir', str(directory / 'traces'), '--config', str(directory / 'registry.json')]
    recorded = json.loads(subprocess.check_output(prefix + ['run', 'delivery'], text=True))
    with socket.socket() as available:
        available.bind(('127.0.0.1', 0))
        port = available.getsockname()[1]
    server = subprocess.Popen(prefix + ['serve', '--port', str(port)], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    try:
        for _ in range(100):
            if (directory / 'traces/server.json').exists():
                break
            assert server.poll() is None, server.stderr.read().decode()
            time.sleep(.05)
        token = json.loads((directory / 'traces/server.json').read_text())['token']
        base = f'http://127.0.0.1:{port}/api/'
        def request(path, body=None, authorized=True, origin=None):
            headers = {'Content-Type': 'application/json'}
            if authorized:
                headers['Authorization'] = 'Bearer ' + token
            if origin:
                headers['Origin'] = origin
            data = None if body is None else json.dumps(body).encode()
            try:
                with urllib.request.urlopen(urllib.request.Request(base + path, data=data, headers=headers), timeout=15) as response:
                    return response.status, json.loads(response.read())
            except urllib.error.HTTPError as error:
                return error.code, error.read().decode()

        assert request('traces', authorized=False)[0] == 401
        assert request('traces', origin='https://unrelated.example')[0] == 403
        assert request('traces')[0] == 200
        trace_id = recorded['id']
        trace = request('traces/' + trace_id)[1]['trace']
        event_id = trace['events'][0]['id']
        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
            responses = list(pool.map(lambda i: request('traces/' + trace_id + '/notes',
                {'event': event_id, 'kind': 'observation', 'text': f'Concurrent note {i}'}), range(20)))
        assert all(status == 200 for status, _ in responses)
        notes = request('traces/' + trace_id)[1]['notes']
        assert len(notes) == 20 and len({note['id'] for note in notes}) == 20
        assert request('traces/' + trace_id + '/notes', {'event': 999999, 'kind': 'observation', 'text': 'invalid'})[0] == 400
        assert request('traces/' + trace_id + '/run', {'input': {'subtotal': 'bad'}})[0] == 400
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            first = pool.submit(request, 'traces/' + trace_id + '/run', {'input': {'subtotal': 500000}})
            time.sleep(.05)
            second = request('traces/' + trace_id + '/run', {'input': {'subtotal': 500100}})
            assert second[0] == 409, second
            assert first.result()[0] == 200
    finally:
        server.terminate()
        server.wait(timeout=5)
print('HTTP API acceptance passed: authorization, origin, validation, concurrent annotations, experiment serialization')

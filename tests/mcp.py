#!/usr/bin/env python3
"""Exercise TraceLens as a real newline-delimited MCP stdio server."""
import json
import os
import signal
import socket
import urllib.request
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / 'target/release/tracelens'

with tempfile.TemporaryDirectory(prefix='tracelens-mcp-') as temp:
    directory = Path(temp)
    config = ROOT / 'tracelens.json'
    command = [str(BIN), '--dir', str(directory), '--config', str(config)]
    with subprocess.Popen(command + ['mcp'], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, text=True, bufsize=1) as process:
        counter = 0
        def request(method, params=None):
            global counter
            counter += 1
            process.stdin.write(json.dumps({'jsonrpc':'2.0','id':counter,'method':method,'params':params or {}}) + '\n')
            process.stdin.flush()
            response = json.loads(process.stdout.readline())
            assert response['id'] == counter, response
            return response
        def call(name, arguments):
            response = request('tools/call', {'name':name,'arguments':arguments})['result']
            assert not response.get('isError'), response
            assert json.loads(response['content'][0]['text']) == response['structuredContent']
            return response['structuredContent']
        assert request('tools/list')['error']['code'] == -32000
        initialized = request('initialize', {'protocolVersion':'2025-11-25',
                                             'capabilities':{},'clientInfo':{'name':'test','version':'1'}})
        assert initialized['result']['protocolVersion'] == '2025-11-25'
        assert 'resources' in initialized['result']['capabilities']
        assert 'tracelens://agent-guide' in initialized['result']['instructions']
        process.stdin.write(json.dumps({'jsonrpc':'2.0','method':'notifications/initialized'}) + '\n')
        process.stdin.flush()
        resources = request('resources/list')['result']['resources']
        assert resources[0]['uri'] == 'tracelens://agent-guide'
        guide = request('resources/read', {'uri':'tracelens://agent-guide'})['result']['contents'][0]['text']
        assert 'get_review_link' in guide
        assert request('resources/read', {'uri':'tracelens://missing'})['error']['code'] == -32002
        names = {tool['name'] for tool in request('tools/list')['result']['tools']}
        assert {'list_scenarios','run_scenario','get_summary','explain_value','get_event',
                'compare_runs','add_note','save_experiment','get_review_link'} <= names
        assert call('list_scenarios',{})['scenarios'][0]['name'] == 'delivery'
        base = call('run_scenario',{'scenario':'delivery','input':{'subtotal':510000}})
        summary = call('get_summary',{'id':base['id']})
        assert summary['result']['shipping'] == 0
        assert summary['branch_events']
        path = next(field['path'] for field in summary['changed_fields'] if field['path'].endswith('/shipping'))
        explanation = call('explain_value',{'id':base['id'],'path':path})
        assert explanation['last_event'] is not None
        assert explanation['last_write_source']['file'].endswith('delivery.php')
        event = call('get_event',{'id':base['id'],'event':explanation['last_event']})
        assert event['event']['id'] == explanation['last_event']
        note = call('add_note',{'id':base['id'],'event':explanation['last_event'],
                                'kind':'observation','text':'Shipping was set here.'})
        assert note['id']
        action = call('save_experiment',{'id':base['id'],'title':'At 5,000 RUB',
                                         'input':{'subtotal':500000},
                                         'expected':{'subtotal':500000,'shipping':0,'total':500000}})
        assert action['id']
        changed = call('run_scenario',{'scenario':'delivery','input':{'subtotal':500000},'parent':base['id']})
        assert changed['result']['shipping'] == 30000
        comparison = call('compare_runs',{'left':base['id'],'right':changed['id']})
        assert comparison['first_branch'] is not None
        with socket.socket() as available:
            available.bind(('127.0.0.1',0))
            port=available.getsockname()[1]
        link=call('get_review_link',{'id':base['id'],'port':port})['url']
        assert link.startswith(f'http://127.0.0.1:{port}/#trace={base["id"]}')
        meta=json.loads((directory/'server.json').read_text())
        headers={'Authorization':'Bearer '+meta['token']}
        with urllib.request.urlopen(urllib.request.Request(f'http://127.0.0.1:{port}/api/traces',headers=headers),timeout=5) as response:
            assert response.status==200
        os.kill(meta['pid'],signal.SIGTERM)
        failure = request('tools/call',{'name':'run_scenario','arguments':{'scenario':'delivery','input':{'subtotal':'invalid'}}})
        assert failure['result']['isError']
        assert 'subtotal' in failure['result']['content'][0]['text']
        process.stdin.close()
        assert process.wait(timeout=5) == 0, process.stderr.read()
        assert process.stdout.read() == '', 'MCP emitted output after EOF'
print('MCP acceptance passed: handshake, discovery, evidence, experiment, comparison and tool errors')

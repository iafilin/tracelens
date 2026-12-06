#!/usr/bin/env python3
"""Exercise the recorder and CLI through their public entry points."""
import json
import os
import subprocess
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CLI = ROOT / 'target/release/tracelens'
EXTENSION = ROOT / 'extension/build/modules/tracelens.so'


def execute(*args, environment=None, ok=True):
    process = subprocess.run([str(CLI), *args], cwd=ROOT, env=environment, capture_output=True, text=True)
    if ok:
        assert process.returncode == 0, process.stderr
        return json.loads(process.stdout)
    assert process.returncode != 0, process.stdout
    return process.stderr


with tempfile.TemporaryDirectory(prefix='tracelens-cli-') as temporary:
    directory = Path(temporary)
    project = directory / 'laravel-project'
    project.mkdir()
    (project / 'tracelens.json').write_text('{"scenarios":{}}')
    (project / 'AGENTS.md').write_text('# Existing project rules\n')
    configured = execute('agent-setup', '--project', str(project))
    assert configured['mcp_server'] == 'tracelens'
    assert 'Existing project rules' in (project / 'AGENTS.md').read_text()
    assert 'docs/tracelens-agent.md' in (project / 'AGENTS.md').read_text()
    assert 'get_review_link' in (project / 'docs/tracelens-agent.md').read_text()
    mcp_config = tomllib.loads((project / '.codex/config.toml').read_text())
    assert mcp_config['mcp_servers']['tracelens']['args'][-1] == 'mcp'
    assert mcp_config['mcp_servers']['tracelens']['cwd'] == str(project.resolve())
    execute('agent-setup', '--project', str(project))
    assert (project / 'AGENTS.md').read_text().count('TraceLens agent guidance: start') == 1
    assert (project / '.codex/config.toml').read_text().count('TraceLens MCP: start') == 1
    (project / 'AGENTS.override.md').write_text('# Override rules\n')
    execute('agent-setup', '--project', str(project))
    assert 'TraceLens review' in (project / 'AGENTS.override.md').read_text()
    assert 'Override rules' in (project / 'AGENTS.override.md').read_text()
    generic_project = directory / 'other-agent-project'
    generic_project.mkdir()
    (generic_project / 'tracelens.json').write_text('{"scenarios":{}}')
    generic = execute('agent-setup', '--project', str(generic_project), '--client', 'generic')
    assert generic['codex_mcp_config'] is None
    assert generic['mcp_stdio']['transport'] == 'stdio'
    assert generic['mcp_stdio']['args'][-1] == 'mcp'
    assert Path(generic['mcp_stdio']['command']).is_file()
    assert not (generic_project / '.codex').exists()
    assert (generic_project / 'AGENTS.md').is_file()
    assert (generic_project / 'docs/tracelens-agent.md').is_file()
    prefix = ['--dir', str(directory)]
    first = execute(*prefix, 'run', 'delivery', '--input', '{"subtotal":510000}')
    scenarios = execute(*prefix, 'scenarios')
    assert scenarios['scenarios'][0]['name'] == 'delivery'
    summary = execute(*prefix, 'summary', first['id'])
    assert summary['result']['shipping'] == 0
    trace = execute(*prefix, 'show', first['id'])
    assert trace['status'] == 'complete', trace['warnings']
    branch = next(event for event in trace['events'] if event['location']['branch'])
    assert branch['next'] is not None
    paths = [path for path in trace['final_state'] if path.endswith('/shipping') and '/vars/result/' in path]
    assert paths, 'Delivery output was not captured'
    explanation = execute(*prefix, 'explain', first['id'], paths[0])
    assert explanation['last_event'] is not None
    assert explanation['last_write_source']['file'].endswith('delivery.php')
    history = execute(*prefix, 'history', first['id'], paths[0])
    assert history['history']['created'] is not None
    event = execute(*prefix, 'jump', first['id'], paths[0], '--to', 'last')['event']
    assert event and event['location']['file'].endswith('delivery.php')
    execute(*prefix, 'note', first['id'], '--event', str(branch['id']), '--kind', 'observation', '--text', 'Observed free delivery')
    execute(*prefix, 'note', first['id'], '--event', '999999', '--text', 'Invalid event', ok=False)
    execute(*prefix, 'action', first['id'], '--title', 'Boundary', '--input', '{"subtotal":500000}',
            '--expected', '{"subtotal":500000,"shipping":0,"total":500000}')
    repeated = execute(*prefix, 'run', 'delivery', '--input', '{"subtotal":510000}', '--parent', first['id'])
    assert repeated['comparison']['first_value'] is None, repeated['comparison']['first_value']
    assert repeated['comparison']['first_branch'] is None
    assert repeated['comparison']['final_diff'] == []
    boundary = execute(*prefix, 'run', 'delivery', '--input', '{"subtotal":500000}', '--parent', first['id'])
    assert boundary['result']['shipping'] == 30000
    assert boundary['comparison']['first_branch'] is not None
    assert list((directory / (boundary['id'] + '.actions')).glob('*.json')), 'Experiment actions were not inherited'
    execute(*prefix, 'run', 'delivery', '--input', '{"subtotal":"500000"}', ok=False)
    execute(*prefix, 'run', 'delivery', '--input', '{"unknown":5}', ok=False)
    execute(*prefix, 'run', 'unknown', ok=False)
    execute(*prefix, 'show', '../private', ok=False)
    execute(*prefix, 'show', first['id'], '--step', '999999', ok=False)
    environment = dict(os.environ, TRACELENS_DIR=str(directory), TRACELENS_MAX_BYTES='4096')
    small = execute(*prefix, 'run', 'delivery', environment=environment)
    assert small['status'] == 'incomplete'
    # Runner metadata is a small additional envelope outside the recorder's event budget.
    assert (directory / (small['id'] + '.json')).stat().st_size <= 4608
    for name, body in [
        ('shutdown', "tracelens_start('shutdown'); $x=1;"),
        ('exception', "tracelens_start('exception'); $x=2; throw new Exception('fixture');"),
        ('fiber', "tracelens_start('fiber'); $f=new Fiber(function(){Fiber::suspend();}); $f->start(); tracelens_finish();"),
        ('generator', "function values(){yield 1;} tracelens_start('generator'); foreach(values() as $x){} tracelens_finish();"),
    ]:
        before = set(directory.glob('*.json'))
        subprocess.run(['php','-n','-d',f'extension={EXTENSION}','-r',body],
                       env=dict(os.environ,TRACELENS_DIR=str(directory)), capture_output=True)
        paths = set(directory.glob('*.json')) - before
        assert len(paths) == 1, (name, paths)
        captured = json.loads(paths.pop().read_text())
        assert captured['status'] == 'incomplete', name
    body = """json_decode('{'); $before=json_last_error(); tracelens_start('binary');
$bytes="\\xff\\x00"; $keys=["\\xff"=>1,"\\xfe"=>2]; $cycle=[]; $cycle['self']=&$cycle; $after=json_last_error(); tracelens_finish(); echo "$before,$after";"""
    before = set(directory.glob('*.json'))
    completed = subprocess.run(['php','-n','-d',f'extension={EXTENSION}','-r',body],
                               env=dict(os.environ,TRACELENS_DIR=str(directory)),capture_output=True,text=True)
    assert completed.returncode == 0, completed.stderr
    assert completed.stdout == '4,4', completed.stdout
    captured = json.loads((set(directory.glob('*.json')) - before).pop().read_text())
    assert any(value.get('type') == 'binary' for value in captured['final_state'].values())
    assert any(path.endswith('/keys/~bff') for path in captured['final_state'])
    assert any(path.endswith('/keys/~bfe') for path in captured['final_state'])
    assert any(value.get('type') == 'reference' for value in captured['final_state'].values())

print('CLI acceptance passed: history, source, comments, experiments, repeatability, limits, shutdown, errors, fibers, generators, binary values, cyclic references')

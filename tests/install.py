#!/usr/bin/env python3
"""Exercise the published CLI installer against a local release fixture."""
import hashlib
import os
import platform
import subprocess
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / 'target/release/tracelens'
VERSION = next(line.split('"')[1] for line in (ROOT / 'crates/cli/Cargo.toml').read_text().splitlines()
               if line.startswith('version = '))
ARCH = {'x86_64': 'amd64', 'AMD64': 'amd64', 'arm64': 'arm64', 'aarch64': 'arm64'}[platform.machine()]
OS = {'Darwin': 'macos', 'Linux': 'linux'}[platform.system()]
ARCHIVE = f'tracelens-{OS}-{ARCH}.tar.gz'

with tempfile.TemporaryDirectory(prefix='tracelens-installer-') as temporary:
    root = Path(temporary)
    release = root / 'release'
    release.mkdir()
    with tarfile.open(release / ARCHIVE, 'w:gz') as archive:
        archive.add(BIN, arcname='tracelens')
    digest = hashlib.sha256((release / ARCHIVE).read_bytes()).hexdigest()
    checksums = release / 'checksums.txt'
    checksums.write_text(f'{digest}  {ARCHIVE}\n')
    env = dict(os.environ, TRACELENS_RELEASE_BASE_URL=release.as_uri())
    dest = root / 'installed'
    install = subprocess.run([str(ROOT / 'scripts/tracelens-install'), f'v{VERSION}', str(dest)],
                             env=env, text=True, capture_output=True)
    assert install.returncode == 0, install.stderr
    assert install.stdout.strip() == str(dest.resolve() / 'tracelens')
    assert subprocess.check_output([str(dest / 'tracelens'), '--version'], text=True).strip() == f'tracelens {VERSION}'
    checksums.write_text(f'{"0" * 64}  {ARCHIVE}\n')
    bad = subprocess.run([str(ROOT / 'scripts/tracelens-install'), f'v{VERSION}', str(dest)],
                         env=env, text=True, capture_output=True)
    assert bad.returncode != 0 and 'checksum mismatch' in bad.stderr

print('Release installer acceptance passed: platform archive, checksum and CLI execution')

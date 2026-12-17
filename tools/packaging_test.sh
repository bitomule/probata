#!/usr/bin/env bash
set -euo pipefail
# spec: distribution/developers-can-install-a-tested-cli-with-examples-and-editor-support/package-the-editor [cli]
# spec: distribution/developers-can-install-a-tested-cli-with-examples-and-editor-support/test-before-installing [cli]
# spec: distribution/developers-can-install-a-tested-cli-with-examples-and-editor-support/attach-a-binary-to-each-release [cli]
python3 -I - <<'PY'
import os, subprocess, tempfile, shutil, zipfile, json, xml.etree.ElementTree as ET
from pathlib import Path
version=next(l for l in Path('Cargo.toml').read_text().splitlines() if l.startswith('version = ')).split('"')[1]
assert f'tag = "v{version}"' in Path('docs/library.md').read_text(), f'docs/library.md does not pin v{version}'
workflow=Path('.github/workflows/release.yml').read_text()
for expected in ['types: [published]', "startsWith(github.event.release.tag_name || inputs.tag, 'v')",
                 'ref: ${{ env.TAG }}', 'cargo build --release --locked', 'test "$(uname -m)" = "${{ matrix.machine }}"',
                 'platform: darwin-arm64', 'platform: linux-x86_64', 'platform: linux-arm64',
                 'NAME: probata-${{ matrix.platform }}', 'shasum -a 256 "$NAME" > "$NAME.sha256"',
                 'actions/attest-build-provenance', 'subject-path: ${{ env.NAME }}', 'id-token: write', 'attestations: write',
                 'gh release upload "$TAG" "$NAME" "$NAME.sha256"', 'contents: write']:
    assert expected in workflow, f'release workflow lacks {expected}'
with tempfile.TemporaryDirectory() as tmp:
    root=Path(tmp).resolve()
    src=root/'editor'
    src.mkdir()
    pkg=json.loads(Path('editors/vscode/package.json').read_text())
    (src/'package.json').write_text(json.dumps(pkg))
    (src/'nested').mkdir()
    (src/'nested/asset.txt').write_bytes(b'asset')
    subprocess.run(['python3','tools/make_vsix.py',src,root/'test.vsix'],check=True)
    with zipfile.ZipFile(root/'test.vsix') as z:
        assert z.read('extension/nested/asset.txt')==b'asset'
        assert json.loads(z.read('extension/package.json'))==pkg
        ET.fromstring(z.read('[Content_Types].xml'))
        m=ET.fromstring(z.read('extension.vsixmanifest'))
        ident=next(i for i in m.iter() if i.tag.endswith('}Identity'))
        assert [ident.get(n) for n in ('Id','Publisher','Version')]==[pkg[n] for n in ('name','publisher','version')]
    shutil.copy('install.sh',root)
    for command in ['mkdir','install','dirname','basename','bash']:
        (root/command).symlink_to(shutil.which(command))
    fake=root/'bazelisk'
    fake.write_text('#!/bin/sh\necho "$@" >> log\nif [ "$1" = test ]; then exit "$TEST"; fi\n')
    fake.chmod(0o755)
    binary=root/'.bazel-links/bazel-bin/probata'
    binary.parent.mkdir(parents=True)
    binary.write_text('#!/bin/sh\necho v1\n')
    dest=root/'.local/bin/probata'
    for result in ('1','0','0'):
        p=subprocess.run(['/bin/bash','install.sh'],cwd=root,env=dict(PATH=str(root),HOME=str(root),TEST=result))
        assert p.returncode==int(result)
        if result=='1':
            assert not dest.exists()
        else:
            assert dest.read_bytes()==binary.read_bytes() and os.access(dest,os.X_OK)
    assert (root/'log').read_text().splitlines()==['build //:probata','test //...']*3
PY

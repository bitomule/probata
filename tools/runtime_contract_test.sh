#!/usr/bin/env bash
set -euo pipefail
unset BUILD_WORKING_DIRECTORY GIT_WORK_TREE GIT_DIR GIT_INDEX_FILE
python3 -I - "$1" <<'PY'
import os, sys, tempfile, subprocess, json, pathlib
P=pathlib.Path
binary=P(sys.argv[1]).resolve()
def run(*args,code=0,timing='0'):
    p=subprocess.run([binary,*args],text=True,capture_output=True,env={**os.environ,'PROBATA_TIMING':timing})
    assert p.returncode==code,(args,p.returncode,p.stdout,p.stderr)
    return p
with tempfile.TemporaryDirectory() as tmp:
    os.chdir(tmp)
    subprocess.run(['git','init','-q'],check=True)
    P('probata.toml').write_text('[method.unit]\n')
    spec=P('rules.feature')
    spec.write_text('''@unit
Feature: Demo

  Scenario: Approve
    When a change is proposed
    Then it is tested
''')
    # spec: runtime/automation-can-distinguish-command-results-from-diagnostics/diagnostics-stay-out-of-json [cli]
    a=run('validate','--list','--json',code=1)
    b=run('validate','--list','--json',code=1,timing='1')
    assert json.loads(a.stdout)==json.loads(b.stdout)
    assert 'timing:' in b.stderr and 'timing:' not in a.stderr
    # spec: runtime/automation-can-distinguish-command-results-from-diagnostics/distinguish-errors-from-work [cli]
    spec.write_text('not gherkin')
    run('validate','--list',code=2)
    run('status',code=2)
    assert 'probata verify is now probata validate' in run('verify',code=2).stderr
    run('unknown',code=2)
PY

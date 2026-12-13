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
    spec=P('rules.probata')
    spec.write_text('''component demo;
rule approve {
  says "A person approves the change.";
  judged by person;
  criteria { "Check the release."; }
}
''')
    # spec: runtime/diagnostics-stay-out-of-json [cli]
    a=run('validate','--json',code=1)
    b=run('validate','--json',code=1,timing='1')
    assert json.loads(a.stdout)==json.loads(b.stdout)
    assert 'timing:' in b.stderr and 'timing:' not in a.stderr
    # spec: runtime/review-a-classic-rule [cli]
    run('status','--strict',code=1)
    for verdict,code in [('met',0),('unmet',1),('met',0)]:
        run('judge','demo/approve',verdict,'--kind','judged','--reasoning','read the release checklist')
        run('status','--strict',code=code)
        run('validate',code=code)
    spec.write_text(spec.read_text().replace('change','release'))
    [row]=json.loads(run('status','--strict','--json',code=1).stdout)
    assert (row['ref'],row['state'])==('demo/approve','stale'),row
    # spec: runtime/execute-a-classic-flow [cli]
    spec.write_text('''component testing;
extension flows {
  says "Local flow runner.";
  runner mav;
  runs "*.yaml";
  command "./fake";
  param city "echo" "New York";
}
''')
    P('demo.probata').write_text('''component demo;
depends on testing;
uses testing/flows;
rule login {
  says "Login opens a session.";
}
''')
    P('fake').write_text('#!/bin/sh\nprintf "%s\\n" "$@" >> log\n')
    P('fake').chmod(0o755)
    P('login.yaml').write_text('# '+'spec: demo/login\n')
    subprocess.run(['git','add','.'],check=True)
    run('validate',code=1)
    assert not P('log').exists()
    run('verify')
    invocation=['run','login.yaml','--param=city=New York']
    assert P('log').read_text().splitlines()==invocation
    run('verify')
    assert P('log').read_text().splitlines()==invocation
    run('judge','demo/login','met','--kind','adequate','--reasoning','checks session','--nearest-wrong','opens with no session')
    run('status','--strict')
    P('login.yaml').write_text(P('login.yaml').read_text()+'# revised\n')
    run('status','--strict',code=1)
    run('verify')
    assert P('log').read_text().splitlines()==invocation*2
    # spec: runtime/distinguish-errors-from-work [cli]
    spec.write_text('component ;')
    run('validate',code=2)
    run('unknown',code=2)
PY

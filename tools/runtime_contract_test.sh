#!/usr/bin/env bash
set -euo pipefail
unset BUILD_WORKING_DIRECTORY GIT_WORK_TREE GIT_DIR GIT_INDEX_FILE
python3 -I - "$1" <<'PY'
import os, shutil, sys, tempfile, subprocess, json, pathlib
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

with tempfile.TemporaryDirectory() as tmp:
    # spec: runtime/validation-reads-only-what-changed/a-new-worktree-starts-from-what-the-clone-validated [cli]
    root=P(tmp)/'shop'
    files={'specs/probata.toml':'[method.unit]\n\n[runner.unit]\npath = "tools/runner"\n','tools/runner':'#!/bin/sh\nexit 1\n',
           'specs/shop.feature':'Feature: Shop\n\n  @unit\n  Scenario: Hold\n    When a buyer pays\n    Then it is held\n',
           'specs/pay.feature':'Feature: Pay\n\n  @unit\n  Scenario: Once\n    When a card pays\n    Then it is charged\n',
           'src/hold.rs':f"// {'implements'}: shop\n",'tests/hold.rs':f"// {'spec'}: shop/hold [unit]\n"}
    for name,text in files.items():
        (root/name).parent.mkdir(parents=True,exist_ok=True)
        (root/name).write_text(text)
    (root/'tools/runner').chmod(0o755)
    def git(*args): subprocess.run(['git',*args],cwd=root,check=True,capture_output=True)
    def listed(folder,whole):
        os.chdir(folder)
        p=run('validate','--list','--json',code=1,timing='1')
        assert ('evaluate every check' in p.stderr)==whole,p.stderr
        return json.loads(p.stdout)['items']
    git('init','-q')
    git('add','.')
    git('-c','user.name=Ana','-c','user.email=ana@example.com','commit','-qm','shop')
    before=listed(root,True)
    assert [(i['subject'],i['kind']) for i in before]==[('pay/once','untested'),('shop/hold','test')],before
    other=P(tmp)/'other'
    git('worktree','add','-q','--detach',str(other))
    assert listed(other,False)==before
    (other/'tests/once.rs').write_text(f"// {'spec'}: pay/once [unit]\n")
    at_once=listed(other,False)
    assert [(i['subject'],i['kind']) for i in at_once]==[('pay/once','test'),('shop/hold','test')],at_once
    assert listed(root,False)==before
    shutil.rmtree(root/'.git/probata/cache')
    assert listed(other,True)==at_once
    os.chdir('/')
PY

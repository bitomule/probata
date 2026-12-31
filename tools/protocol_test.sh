#!/usr/bin/env bash
set -euo pipefail
unset BUILD_WORKING_DIRECTORY GIT_WORK_TREE GIT_DIR GIT_INDEX_FILE
python3 -I - "$1" <<'PY'
import os, sys, json, subprocess, tempfile
from pathlib import Path as P
binary=P(sys.argv[1]).resolve()
def cli(code,*args):
    print('probata',*args,file=sys.stderr,flush=True)
    r=subprocess.run([binary,*args],text=True,capture_output=True)
    assert r.returncode==code,(args,r.returncode,r.stdout,r.stderr)
    return r.stdout
def pending(code=1):
    return json.loads(cli(code,'validate','--list','--json'))['items']
def tree():
    return {str(p):p.read_bytes() for p in sorted(P('.probata').rglob('*')) if p.is_file()}
# In git the ledger is the ref refs/probata/ledger, never files of the work tree.
def ledger_files():
    r=subprocess.run(['git','ls-tree','-r','--name-only','refs/probata/ledger'],text=True,capture_output=True)
    return [f for f in r.stdout.split() if not f.startswith('.')] if r.returncode==0 else []
def ledger(key):
    return subprocess.run(['git','show','refs/probata/ledger:'+key],text=True,capture_output=True,check=True).stdout
with tempfile.TemporaryDirectory() as tmp:
    os.chdir(tmp)
    subprocess.run(['git','init','-q'],check=True)
    P('probata.toml').write_text('''[runner.unit]
path = "bridge"
timeout = "10min"
selector = "fast"

[runner.flow]
path = "bridge"
selector = "slow"
''')
    P('spec.feature').write_text('''Feature: Cart

  @unit
  Scenario: Buy
    When Pay
    Then Deliver

  @flow
  Scenario: Pickup
    When Collect
    Then Hand over

  @flow
  Scenario: Return
    When Return
    Then Refund
''')
    for f,marks in [('a',['buy']),('b',['pickup','return'])]:
        P(f).write_text(''.join('# '+'spec: cart/'+x+'\n' for x in marks))
    P('cfg').write_text('v1')
    P('.gitignore').write_text('/log\n/mode\n/proof\n/empty\n/escape\n/protected\n/baseline/\n/.probata/.gitignore\n/*.json\n')
    P('bridge').write_text('''#!/usr/bin/env python3
import sys,json,pathlib
P=pathlib.Path
q=json.load(sys.stdin)
mode=P('mode').read_text()
m=q['method']
assert q['protocol']=='probata.methods/1'
assert q['config']=={'selector':{'unit':'fast','flow':'slow'}[m]}
ids=[]
for check in q['checks']:
    f='a' if m=='unit' else 'b'
    assert check['files']==[f]
    assert check['links']==[{'file':f,'line':1 if check['rule']!='cart/return' else 2}]
    assert check['id']==check['rule']+'['+m+']'
    ids.append(check['id'])
with open('log','a') as log: print(q['request'],m,*ids,file=log)
reply={'protocol':q['protocol']}
if q['request']=='resolve':
    ts=[{'id':i,'satisfies':[i],'payload':{'key':i}} for i in ids]
    if mode=='duplicate': ts+=[dict(ts[0],id='extra')]
    if mode=='omit': ts.pop()
    if mode=='wrong': reply['protocol']='probata.methods/2'
    if mode=='input': ts[0]['inputs']=['secret']
    reply['tasks']=ts
else:
    t=q['task']
    assert q['request']=='run' and ids==t['satisfies']==[t['payload']['key']]
    passed=not (mode=='fail' and m=='unit')
    reply['results']=[{'id':ids[0],'passed':passed,'detail':'checked','artifacts':[mode if mode in ('missing','../outside','escape') else 'proof','empty']}]
print(json.dumps(reply))
''')
    P('bridge').chmod(0o755)
    P('empty').write_bytes(b'')
    P('proof').write_bytes(b'abc')
    P('escape').symlink_to(binary)
    subprocess.run(['git','add','a','b','cfg','bridge','spec.feature','probata.toml','.gitignore'],check=True)
    # spec: protocol/projects-can-connect-independent-tools-and-check-their-results/partition-checks-before-running
    for mode in ('duplicate','omit','wrong','input'):
        P('mode').write_text(mode)
        P('log').write_text('')
        cli(1,'validate')
        log=P('log').read_text()
        assert 'resolve flow' in log and 'run ' not in log, log
        assert [(i['kind'],i['subject']) for i in pending()]==[('run','complete')],pending()
    # spec: protocol/reviewers-can-open-evidence-without-committing-recordings/keep-artifact-digests
    for mode in ('missing','../outside','escape'):
        P('mode').write_text(mode)
        cli(1,'validate')
        assert [(i['kind'],i['subject']) for i in pending()]==[('run','complete')],pending()
    # spec: protocol/projects-can-connect-independent-tools-and-check-their-results/exchange-checks-with-independent-tools
    # spec: protocol/projects-can-connect-independent-tools-and-check-their-results/combine-the-evidence
    # spec: verification/adequacy-is-judged-on-demand
    P('mode').write_text('fail')
    P('log').write_text('')
    cli(1,'validate')
    log=P('log').read_text().splitlines()
    assert len(log)==5 and len([l for l in log if l.startswith('run flow ')])==2,log
    assert not ledger_files(),'a red run writes no line'
    evidence=['blake3:6437b3ac38465133ffb63b75273a8db5','blake3:af1349b9f5f9a1a6a0404dea36dcc949']
    status=subprocess.run(['git','status','--porcelain','--untracked-files=all'],text=True,capture_output=True).stdout
    assert not P('.probata/ledger').exists(),list(P('.probata').rglob('*'))
    assert not [l for l in status.splitlines() if l[3:].startswith('.probata/')],status
    judge=['judge','cart/buy','met','--kind','adequate','--reasoning','paid delivery','--nearest-wrong','unpaid delivery']
    assert [(i['kind'],i['method']) for i in pending() if i['subject']=='cart/buy']==[('test','unit')]
    assert 'every test must pass' in subprocess.run([binary,*judge],text=True,capture_output=True).stderr
    P('mode').write_text('pass')
    P('log').write_text('')
    cli(0,'validate')
    log=P('log').read_text().splitlines()
    assert len(log)==5 and 'run unit cart/buy[unit]' in log,'the complete run is every check, also those that passed in the red one'
    assert pending(0)==[], 'every test passed: nothing is left to judge'
    assert len(ledger_files())==1 and ledger_files()[0].startswith('_runs/') and ledger(ledger_files()[0]).count('\n')==1,ledger_files()
    before=tree()
    assert 'adequate met' in cli(0,*judge)
    assert 'adequate unmet' in cli(1,*[('unmet' if a=='met' else a) for a in judge])
    assert tree()==before, 'an adequate review writes nothing'
    assert pending(0)==[]
    # spec: protocol/reviewers-can-open-evidence-without-committing-recordings/browse-evidence-without-committing-media
    def artifacts():
        return next(m['artifacts'] for t in json.loads(cli(0,'graph'))['tests']
                    for m in t.get('methods',[]) if m['rule']=='cart/pickup' and m['method']=='flow')
    def artifact():
        return artifacts()[0]
    second={'available':True,'path':'empty','digest':evidence[1]}
    assert artifacts()==[{'available': True,'path':'proof','digest':evidence[0]},second]
    assert artifact()=={'available': True,'path':'proof','digest':evidence[0]},artifact()
    P('proof').write_bytes(b'changed')
    assert not artifact()['available']
    P('proof').unlink()
    assert not artifact()['available']
    assert pending(0)==[]
    recording=b'FAKE-VIDEO-FRAME-'*120000
    P('proof').write_bytes(recording)
    P('mode').write_text('fail')
    cli(1,'validate','--all','--report','ci.json')
    bundle=json.loads(P('ci.json').read_text())
    assert bundle['protocol']=='probata.results/1' and len(bundle['results'])==3
    assert {x['id']:x['passed'] for x in bundle['results']}=={
        'cart/buy[unit]':False,'cart/pickup[flow]':True,'cart/return[flow]':True}
    # spec: protocol/reviewers-can-open-evidence-without-committing-recordings/publish-evidence-automatically
    latest=P('.probata/runs/results.json')
    latest.unlink()
    cli(1,'validate')
    assert json.loads(latest.read_text())==bundle
    assert latest.stat().st_size<4096 and P('proof').read_bytes()==recording
    subprocess.run(['git','check-ignore','-q',str(latest)],check=True)
    P('mode').write_text('wrong')
    cli(1,'validate','--report','retry.json')
    assert not P('retry.json').exists() and not latest.exists()
    P('mode').write_text('fail')
    assert P('ci.json').stat().st_size<4096
    for p in P('.probata').rglob('*'):
        if p.is_file():
            assert recording[:128] not in p.read_bytes(),p
    for f in ledger_files():
        assert '"proof"' not in ledger(f) and recording[:128].decode() not in ledger(f),f
    # spec: protocol/teams-can-reuse-ci-results-and-combine-verification-history/reject-incompatible-reports
    P('protected').write_text('preserve me')
    cli(1,'validate','--report','protected')
    assert P('protected').read_text()=='preserve me'
    import shutil, copy
    shutil.move('.probata','baseline')
    subprocess.run(['git','update-ref','-d','refs/probata/ledger'],check=True)
    shutil.rmtree('.git/probata')
    P('proof').unlink()
    P('.probata').mkdir()
    P('.probata/.gitignore').write_text('custom/\n')
    P('log').write_text('')
    def edit(x,k,v):
        x['results'][-1][k]=v
    for change in (lambda x: x.update(protocol='wrong'),
                   lambda x: x['results'].pop(),
                   lambda x: x['results'].append(x['results'][0]),
                   lambda x: edit(x,'id','other'),
                   lambda x: edit(x,'fingerprint','stale'),
                   lambda x: x['results'][-1]['artifacts'][0].update(path='../outside')):
        bad=copy.deepcopy(bundle)
        change(bad)
        P('bad.json').write_text(json.dumps(bad))
        cli(1,'validate','--import','bad.json')
        assert not ledger_files()
    P('cfg').write_text('v2')
    cli(1,'validate','--import','ci.json')
    assert not ledger_files()
    P('cfg').write_text('v1')
    # spec: protocol/teams-can-reuse-ci-results-and-combine-verification-history/reuse-a-trusted-ci-run
    cli(1,'validate','--import','ci.json')
    assert P('log').read_text()==''
    assert sorted((i['subject'],i['kind'],i['state']) for i in pending())==[
        ('cart/buy','test','unmet'),('complete','run','unmet')],pending()
    assert [i['method'] for i in pending() if i['kind']=='test']==['unit']
    assert artifacts()==[{'available':False, **bundle['results'][0]['artifacts'][0]},second]
    assert not artifact()['available'] and artifact()['path']=='proof'
    P('proof').write_bytes(recording)
    assert artifact()['available']
    assert not [f for f in ledger_files() if '/adequate/' in f]
    assert P('.probata/.gitignore').read_text()=='custom/\n'
    assert not P('.probata/runs').exists(),'importing leaves nothing in the work tree'
    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/run-tests-with-the-installed-extension
    P('probata.toml').write_text('')
    P('spec.feature').write_text('''Feature: Cart

  Scenario: Buy
    When Pay
    Then Deliver
''')
    assert pending()[0]['kind']=='unrun'
    pkg=P('extensions/sample')
    pkg.mkdir(parents=True)
    descriptor=dict(name='sample',version='1',protocol='probata.methods/1',capabilities={})
    manifest=pkg/'extension.json'
    manifest.write_text(json.dumps(descriptor))
    assert 'P119' in cli(1,'check')
    descriptor['capabilities']['test']={key:key for key in ('resolve','run','evidence')}
    manifest.write_text(json.dumps(descriptor))
    for op in descriptor['capabilities']['test']:
        f=pkg/op
        f.write_text('''#!/usr/bin/env python3
import json,sys,pathlib
q=json.load(sys.stdin)
assert q['uses']=='sample/test'
op=pathlib.Path(sys.argv[0]).name
assert op==q['request']
id=q['checks'][0]['id']
reply={'protocol':q['protocol']}
if op=='resolve':
    reply['tasks']=[dict(id='job',satisfies=[id],payload={})]
elif op=='run':
    reply['evidence']={'count':1}
else:
    reply['results']=[dict(id=id,passed=q['evidence']=={'count':1},detail='checked')]
print(json.dumps(reply))
''')
        f.chmod(0o755)
    cli(0,'validate')
    assert pending(0)==[]
    assert json.loads(latest.read_text())['results'][0]['passed'] is True
    assert subprocess.run(['git','check-ignore','-q','.probata/runs/artifacts/example.json']).returncode==0
    assert P('.probata/.gitignore').read_text()=='custom/\n'
    # spec: protocol/projects-can-connect-independent-tools-and-check-their-results/ask-a-runner-for-every-test-it-has
    shutil.rmtree('extensions')
    P('probata.toml').write_text('[runner.unit]\npath = "bridge"\n\n[runner.slow]\npath = "bridge"\ninputs = ["cfg"]\n')
    P('spec.feature').write_text('''Feature: Cart

  @unit
  Scenario: Buy
    When Pay
    Then Deliver

  @unit
  Scenario: Pickup
    When Collect
    Then Hand over

  @slow
  Scenario: Return
    When Return
    Then Refund
''')
    P('bridge').write_text('''#!/usr/bin/env python3
import json,pathlib,sys
q=json.load(sys.stdin)
ids=[c['id'] for c in q['checks']]
with open('log','a') as log: print(q['request'],q['method'],q.get('complete'),*ids,file=log)
reply={'protocol':q['protocol']}
if q['request']=='resolve':
    reply['tasks']=[{'id':'all','satisfies':ids,'payload':{}}]
else:
    reply['results']=[{'id':i,'passed':True,'detail':'checked'} for i in ids]
    if pathlib.Path('mode').read_text()=='uncited' and q['method']=='unit':
        reply['failed']=[{'id':'tests/money','detail':'3 is not 4'}]
print(json.dumps(reply))
''')
    P('log').write_text('')
    P('mode').write_text('uncited')
    red=cli(1,'validate')
    assert 'tests/money' in red and '3 is not 4' in red,red
    unit='cart/buy[unit] cart/pickup[unit]'
    assert sorted(P('log').read_text().splitlines())==['resolve slow None cart/return[slow]','resolve unit True '+unit,
                                                       'run slow None cart/return[slow]','run unit True '+unit],P('log').read_text()
    states={r['ref']:r['state'] for r in json.loads(cli(0,'status','--json'))}
    assert states=={'cart/buy':'not-verified','cart/pickup':'not-verified','cart/return':'passed'},states
    P('mode').write_text('pass')
    cli(0,'validate')
    assert pending(0)==[]
PY

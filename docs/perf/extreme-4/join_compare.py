#!/usr/bin/env python3
"""cmp.py OUT ROUNDS BOTS name=binary ... : fresh world, separate server, view 8 (VIEW), 5 ms stagger (STAG), bots idle-walk."""
import sys,os,subprocess,tempfile,time,shutil,socket,csv,glob,statistics as S
from pathlib import Path
R=Path(__file__).resolve().parents[3]; HZ=os.sysconf('SC_CLK_TCK')
def port():
    with socket.socket() as s: s.bind(('127.0.0.1',0)); return s.getsockname()[1]
def snap(pid):
    f=open(f'/proc/{pid}/stat').read().rsplit(')',1)[1].split(); th={}; vol=0
    for t in glob.glob(f'/proc/{pid}/task/*'):
        try:
            n=open(t+'/comm').read().strip(); g=open(t+'/stat').read().rsplit(')',1)[1].split(); u=int(g[11])+int(g[12])
            th[n]=th.get(n,0)+u/HZ
            vol+=sum(int(l.split()[1]) for l in open(t+'/status') if 'ctxt_switches' in l)
        except OSError: pass
    return time.monotonic(),int(f[11])/HZ,int(f[12])/HZ,vol,th
def run(out,binary,n,first=False):
    out.mkdir(parents=True); p=port(); m=port(); view=os.environ.get('VIEW','8')
    with tempfile.TemporaryDirectory() as d:
        shutil.copyfile(R/'eula.txt',d+'/eula.txt')
        open(d+'/ferrite.toml','w').write(f'bind-address = "127.0.0.1:{p}"\nonline-mode = false\nenforce-secure-profile = false\nview-distance = {view}\nmax-players = 2500\nmetrics-bind = "127.0.0.1:{m}"\n')
        sl=open(out/'server.log','w')
        binary,_,fxv=binary.partition(':'); s=subprocess.Popen([binary,'--headless'],cwd=d,env=dict(os.environ,FX=fxv or '0',FERRITE_VANILLA_ROOT=str(R/'vanilla/26.3/generated')),stdout=sl,stderr=sl)
        try:
            while True:
                try: socket.create_connection(('127.0.0.1',p),1).close(); break
                except OSError: time.sleep(.005); assert s.poll() is None
            if not first: time.sleep(2)
            a=snap(s.pid)
            env={k:v for k,v in os.environ.items() if not k.startswith("BOTS_") or k=="BOTS_PACKETS"}
            env.update(BOTS_ADDR=f'127.0.0.1:{p}',BOTS_VIEW=view,BOTS_STAGGER_MS=os.environ.get('STAG','5'),BOTS_WALK_SECS=os.environ.get('SECS','14'),BOTS_SETTLE_SECS='4',BOTS_JOIN_CSV=str(out/'joins.csv'))
            log=open(out/'bots.log','w'); b=subprocess.Popen(['nice','-n',os.environ.get('NICE','0'),os.environ.get('BENCH','ferrite-bench'),'--cli',str(n)],env=env,stdout=log,stderr=log)
            while 'WALKING' not in open(out/'bots.log').read(): time.sleep(.05); assert b.poll() is None and s.poll() is None
            c=snap(s.pid); time.sleep(float(os.environ.get('SECS','14'))-1); e=snap(s.pid)
            hwm=[int(l.split()[1]) for l in open(f'/proc/{s.pid}/status') if l.startswith('VmHWM')][0]/1024
            import urllib.request
            mt=dict(l.rsplit(' ',1) for l in urllib.request.urlopen(f'http://127.0.0.1:{m}/metrics',timeout=3).read().decode().splitlines() if l and l[0]!='#')
            if os.environ.get('METRICS'): open(out/'metrics.txt','w').write('\n'.join(f'{k} {v}' for k,v in mt.items()))
            b.wait()
        finally:
            s.terminate()
            try: s.wait(20)
            except: s.kill(); s.wait()
    w=e[0]-c[0]
    rows=list(csv.DictReader(open(out/'joins.csv'))); q=lambda v,x:sorted(v)[int((len(v)-1)*x)]/1000
    f=lambda k:[int(r[k] or 0) for r in rows]; j=f('position_us')
    d=dict(cores=(e[1]+e[2]-c[1]-c[2])/w,user=(e[1]-c[1])/w,sys=(e[2]-c[2])/w,ctx_k_s=(e[3]-c[3])/w/1000,join_cpu_s=c[1]+c[2]-a[1]-a[2],hwm=hwm,j50=q(j,.5),j90=q(j,.9),j99=q(j,.99),jmax=q(j,1),chunk99=q(f('first_chunk_us'),.99),gtick=float(mt.get('ferrite_mspt_10s{stat="avg"}',0)),rtick=float(mt.get('ferrite_region_mspt_10s{stat="avg"}',0)))
    d['_th']={k:(v-c[4].get(k,0))/w for k,v in e[4].items()}
    return d
def table(res):
    for k in next(iter(res.values()))[0]:
        if k!='_th': print(f'{k:10s}',*(f"{v}: {S.median(x[k] for x in l):8.3f} [{min(x[k] for x in l):.3f}-{max(x[k] for x in l):.3f}]" for v,l in res.items()))
    names=sorted({t for l in res.values() for x in l for t in x['_th']},key=lambda t:-max(S.median(x['_th'].get(t,0) for x in l) for l in res.values()))
    for t in names[:9]: print('  th',f'{t:16s}',*(f"{v}: {S.median(x['_th'].get(t,0) for x in l):.3f}" for v,l in res.items()))
if __name__=='__main__':
    out=Path(sys.argv[1]); shutil.rmtree(out,ignore_errors=True); rounds=int(sys.argv[2]); n=int(sys.argv[3]); v=[x.split('=') for x in sys.argv[4:]]; res={a:[] for a,_ in v}
    import json
    for i in range(rounds):
        k=i%len(v); o=v[k:]+v[:k]
        if i%2: o=o[::-1]
        for a,b in o:
            x=run(out/f'{a}-{i+1}',b,n,bool(os.environ.get('FIRST'))); res[a].append(x)
            json.dump(res,open(out/'res.json','w'))
    table(res)

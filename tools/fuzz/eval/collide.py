# Check: hash flooding through the evaluator. Values that collide under unseeded
# FNV-1a (strings) and integers with a regular bit pattern, used as group keys, in $distinct, $merge and $lookup.
# Times must grow linearly. python3 tools/fuzz/eval/collide.py
import subprocess,time,os,random,itertools,json
BIN=os.environ.get('JSONATA_BIN',os.path.join(os.path.dirname(os.path.abspath(__file__)),'../../../bin/jsonata'))
M=0xffffffff
def step(h,bs):
    for b in bs: h=((h^b)*16777619)&M
    return h
random.seed(1);AL=b'abcdefghijklmnopqrstuvwxyz0123456789';h=2166136261;pairs=[]
for _ in range(16):
    seen={}
    while True:
        b=bytes(random.choices(AL,k=5));s=step(h,b)
        if s in seen and seen[s]!=b: pairs.append((seen[s],b));h=s;break
        seen[s]=b
keys=[b''.join(c).decode() for c in itertools.product(*pairs)]
sets={'fnv strings':keys,'ints << 32':[i<<32 for i in range(1<<16)],'ints << 45':[i<<45 for i in range(1<<16)],'floats':[i+0.5 for i in range(1<<16)]}
for name,vals in sets.items():
    for e in ('$count($distinct(d))','$count($keys(d{$string($):1}))','$count($keys($merge(d.{$string($):1})))'):
        r=[]
        for n in (1<<14,1<<16):
            q=json.dumps({'id':1,'expr':e,'data':{'d':vals[:n]},'timelimit':60000}).encode()+b'\n'
            t=time.time();o=subprocess.run([BIN,'batch'],input=q,capture_output=True).stdout;r.append(time.time()-t)
        print(f'{name:12} {e:42} 16k {r[0]:.2f}s  64k {r[1]:.2f}s {o[:40]}{"  <<<<< SLOW" if r[1]>1 else ""}')

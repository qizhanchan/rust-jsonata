# Hash flooding: object keys that all collide under unseeded FNV-1a. Time must grow linearly.
# python3 tools/fuzz/value-collide.py VALUE_DRIVER 16
import subprocess,time,sys,random,itertools
M=0xffffffff
def step(h,bs):
    for b in bs: h=((h^b)*16777619)&M
    return h
random.seed(1);AL=b'abcdefghijklmnopqrstuvwxyz0123456789'
h=2166136261;pairs=[]
for _ in range(int(sys.argv[2])):
    seen={}
    while True:
        b=bytes(random.choices(AL,k=5));s=step(h,b)
        if s in seen and seen[s]!=b: pairs.append((seen[s],b));h=s;break
        seen[s]=b
keys=[b''.join(c) for c in itertools.product(*pairs)]
assert len({step(2166136261,k) for k in keys[:1000]})==1
for n in [len(keys)//4,len(keys)//2,len(keys)]:
    d=b'{'+b','.join(b'"'+k+b'":1' for k in keys[:n])+b'}\n'
    t=time.time();subprocess.run([sys.argv[1]],input=d,capture_output=True);print(f'{n} colliding keys, {len(d)/1e6:.1f} MB: {time.time()-t:.2f}s',flush=True)

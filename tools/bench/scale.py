import os,subprocess,re,sys,time
# python3 scale.py BENCH_BINARY DATA_DIR : speed-up over one thread, best of three
ROOT=os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)),'../..'))
def resolve(p): return p if os.path.isabs(p) else os.path.join(ROOT,p)
BIN=resolve(sys.argv[1]);D=resolve(sys.argv[2])
def run(bind,r,t,mode='shared'):
    o=subprocess.run([BIN,D+'/rules.json',D+'/cases.jsonl',bind,str(r),str(t),mode],capture_output=True,text=True).stdout; 
    return int(re.search(r'evals per s (\d+)|x100 (\d+)',o).group(1) or re.search(r'x100 (\d+)',o).group(1))
def procs(n,r):
    t=time.time(); ps=[subprocess.Popen([BIN,D+'/rules.json',D+'/cases.jsonl',D+'/bindings',str(r),'1'],stdout=subprocess.PIPE,text=True) for _ in range(n)]
    return sum(int(re.search(r'evals per s (\d+)',p.communicate()[0]).group(1)) for p in ps)
best=lambda f:max(f() for _ in range(3))
one=best(lambda:run(D+'/bindings',40,1)); print('1 thread',one)
for n in (2,4,8,10):
    print(n,'threads: spin ceiling %.2fx'%(best(lambda:run(D+'/bindings',1,n,'spin'))/100),'| shared tables %.2fx'%(best(lambda:run(D+'/bindings',30,n))/one),'| own tables (no lock) %.2fx'%(best(lambda:run(D+'/bindings',30,n,'own'))/one),'| %d processes %.2fx'%(n,best(lambda:procs(n,30))/one),flush=True)

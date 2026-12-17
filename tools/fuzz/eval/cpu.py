# Batch line protocol (JSONATA_BIN batch): stdin one JSON request per line
# {"id","expr","timelimit","data"?}; stdout one JSON answer per line:
# {"id","result":...} | {"id","undefined":true} | {"id","error":{"code",...}}.
import os,subprocess,json,resource,time
ROOT=os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)),'../../..'))
BIN=os.environ.get('JSONATA_BIN','bin/jsonata')
BIN=BIN if os.path.isabs(BIN) else os.path.join(ROOT,BIN)
def cpu(e,data=None,tl=2000):
    q={'id':1,'expr':e,'timelimit':tl}
    if data is not None:q['data']=data
    a=resource.getrusage(resource.RUSAGE_CHILDREN)
    try: out=subprocess.run([BIN,'batch'],input=json.dumps(q).encode()+b'\n',capture_output=True,timeout=60).stdout[:90]
    except subprocess.TimeoutExpired: out='TIMEOUT'
    b=resource.getrusage(resource.RUSAGE_CHILDREN); print(f'{b.ru_utime+b.ru_stime-a.ru_utime-a.ru_stime:6.2f} cpu-s  {e[:70]:72}{out}')
for n in (20000,40000,80000):cpu('$count($split($pad("",%d,"ab"),""))'%n)
for n in (50000,100000,200000):cpu('$count($split($pad("",%d,"a,"),","))'%n)
for n in (50000,100000):cpu('$length($replace($pad("",%d,"a,"),",","-"))'%n)
for n in (50000,100000):cpu('$count($match($pad("",%d,"ab,"),/(a|b)+/))'%n)
cpu('$eval($pad("",300000,"("))'); cpu('($e:="$eval($e)";$eval($e))')
big=[{'a':i} for i in range(100000)]
for n in (25000,50000,100000):cpu('$count($ ~> |d|{"z":1}|)',{'d':big[:n]})
cpu('($f:=function($a,$b){$a+$b};$g:=$f(?,1);$g(2))'); cpu('$replace($pad("",100000,"a"),"a",$pad("",100000,"b"))'); cpu('**.**.**.**',{'a':{'a':{'a':{'a':{'a':{'a':{'a':[1]*50}}}}}}})

# Check: hostile expressions for `bin/jsonata ast`. Every case must finish in about
# a second without a crash, and the series at n, 2n, 4n must grow about linearly. python3 tools/fuzz/parser-hostile.py
import os,subprocess,json,time
BIN=os.path.join(os.path.dirname(os.path.abspath(__file__)),'../../bin/jsonata')
def r(n,e,limit=20):
    s=time.time()
    try: p=subprocess.run(['/usr/bin/time','-l',BIN,'ast'],input=json.dumps({'id':1,'expr':e}).encode()+b'\n',capture_output=True,timeout=limit)
    except subprocess.TimeoutExpired: print(f'{n:26} {len(e)>>10:5} KB  TIMEOUT <<<<<',flush=True); return
    el=time.time()-s; rss=[int(l.split()[0])>>20 for l in p.stderr.decode().splitlines() if 'maximum resident' in l]
    print(f'{n:26} {len(e)>>10:5} KB {el:6.2f}s {rss}MB {p.stdout[7:75]!r}{" <<<<< CRASH" if p.returncode else " <<<<< SLOW" if el>1.5 else ""}',flush=True)
N=200000
for n,o,c in [('parens','(',')'),('arrays','[',']'),('objects','{"a":','}'),('lambda','function($x){','}'),('filters','a[',']'),('cond','a?','')]: r('nest '+n,o*N+'1'+c*N)
for n,e in [('unary minus','-'*N+'1'),('concat chain','a&'*N+'a'),('apply chain','a~>'*N+'$b'),('cond chain','a?b:'*N+'c'),('call chain','$f'+'()'*N),('filter chain','a'+'[0]'*N),('keep chain','a'+'[]'*N),('bind chain','$a:='*N+'1'),('or chain','a or '*N+'b'),
 ('template','«'+'{{a}}'*N+'»'),('signature nest','function($x)<'+'a<'*N+'n'+'>'*N+':n>{1}'),('comments','/*a*/'*N),('open comments','/*'*N),('regex 1MB','/'+'a'*1000000+'/'),('regex open class','/['*N),('string 1MB','"'+'\\u00e9'*170000+'"'),('sort terms','a^('+'b,'*N+'c)'),('params','function('+'$a,'*N+'$b){1}'),('args','$f('+'?,'*N+'?)'),('group pairs','a{'+'b:c,'*N+'d:e}'),('focus chain','a@$b.'*N+'c'),('index chain','a#$b.'*N+'c'),('statements','('+'$a:=1;'*N+'1)'),('percent filters 400','a.b[%.c='*400+'1'+']'*400)]: r(n,e)
for k in (1,2,4):
    n=5000*k
    for name,e in [('%.%.%','%.'*n+'a'),('a.a.%.%','a.'*n+'%.'*(n-1)+'b'),('a.%.a.%','a.%.'*n+'b'),('a[%.b][%.b]','a'+'[%.b]'*n),('a.(%.b).(%.b)','a'+'.(%.b)'*n),('a.b{%.c:%.d,..}','a.b{'+'%.c:%.d,'*n+'e:f}'),('(a;%;%)','a.('+'%;'*n+'1)')]: r(f'{name} x{n}',e)

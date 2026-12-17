# Driver protocol ($DRV, one JSON request per stdin line, one result line per request):
# sends {"op":"re","a":<pattern>,"b":<flags>,"t":<text>}; expects "null",
# ["<match>",<group|null>...]<start byte offset>, "ERR", or "EXPENSIVE".
import os,subprocess,json,time,resource
ROOT=os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)),'../../..'))
DRV=os.environ.get('DRV')
if not DRV: raise SystemExit('DRV is not set: set DRV to the regex/format driver binary')
DRV=DRV if os.path.isabs(DRV) else os.path.join(ROOT,DRV)
def t(name,a,txt,b=''):
    s=time.time()
    try:
        r=subprocess.run(['/usr/bin/time','-l',DRV],input=json.dumps({'op':'re','a':a,'b':b,'t':txt}).encode()+b'\n',capture_output=True,timeout=60)
        rss=[int(l.split()[0])>>20 for l in r.stderr.decode().splitlines() if 'maximum resident' in l]
        print(f'{name:34} {time.time()-s:6.2f}s rss={rss}MB rc={r.returncode} out={r.stdout[:40]!r}{"" if len(r.stdout)<41 else "..."}', r.stderr[:100] if r.returncode else '')
    except subprocess.TimeoutExpired: print(name,'TIMEOUT')
M=1<<20
t('(a+)+$ 1MB','(a+)+$','a'*M+'b')
t('(a|b|ab)*c 1MB','(a|b|ab)*c','ab'*(M//2))
t('(.*)(.*)(.*)(.*)x 100KB','(.*)(.*)(.*)(.*)x','a'*100000)
t('[ab]{1000}c 5MB','[ab]{1000}c','ab'*(5*M//2))
t('([ab]{50}){50}c 5MB','([ab]{50}){50}c','ab'*(5*M//2))
t('backref 30k','(a*)*\\1b','a'*30000)
t('backref (a+)(a+)\\1\\2b 5k','(a+)(a+)\\1\\2b','a'*5000)
t('lookahead 100k','(?=(a+)+$)b','a'*100000)
t('lookahead quad 1MB','(?=.*z)a','a'*M)
t('a*b quad 1MB','a*b','a'*M)
t('.*?,x quad 1MB','.*?,x','a,'*(M//2))
t('size (a{1000}){1000}','(a{1000}){1000}','a')
t('size nested5','((((a{99}){99}){99}){99}){99}','a')
t('deep parens','('*100000+')'*100000,'a')
t('deep lookahead','(?='*50000+')'*50000,'a')
t('empty loop','(?:a*)*','a'*M)
t('(a?){1000}a{1000}','(a?){1000}a{1000}','a'*1000)
t('class 100k','['+'a-z'*50000+']','a')
t('alternation 50k','|'.join('w%d'%i for i in range(15000)),'x'*M)
t('i flag 1MB','hello','x'*M,'i')

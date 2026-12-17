# Check: decoding and encoding time of long strings with mixed content must grow
# linearly. python3 tools/fuzz/value-strings.py [BINARY]   (default bin/jsonata)
import subprocess,sys,time,os
BIN=sys.argv[1] if len(sys.argv)>1 else os.path.join(os.path.dirname(os.path.abspath(__file__)),'../../bin/jsonata')
P={'ascii':'a','alternating a+2 byte':'aé','alternating a+3 byte':'a中','a+4 byte':'a😀','escapes':'a\\n','escaped quote':'a\\"','u escapes':'a\\u4e2d','surrogates':'a\\ud83d\\ude00','only 3 byte':'中','long runs':'abcdefghijklmnopqrstuvwxyz中'}
slow=0
for name,p in P.items():
    r=[]
    for size in (200_000,800_000):
        s=p*(size//len(p.encode()))
        q=b'{"id":1,"expr":"$length(a)","data":{"a":"'+s.encode()+b'"}}\n'
        t=time.time();o=subprocess.run([BIN,'batch'],input=q,capture_output=True,timeout=300).stdout;r.append(time.time()-t)
    bad=r[1]>0.5;slow+=bad;print(f'{name:22} 200 KB {r[0]:.3f}s  800 KB {r[1]:.3f}s {o[:40]}{"  <<<<< SLOW" if bad else ""}')
print('slow:',slow)

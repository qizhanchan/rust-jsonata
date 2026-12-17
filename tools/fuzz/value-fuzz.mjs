// Driver protocol ($DRV, one request per stdin line, one result line per request):
// input is a JSON value or a two-element JSON array [a, b]. Output is the JSON
// encoding of the input, or "ERR" if decoding fails. For a two-element array the
// line continues with tab-separated fields: compare (-1/0/1), a+b, a-b, a*b,
// a/b, a%b, and a as a 15-significant-digit number.
import {execFileSync} from 'child_process';import path from 'node:path';import {fileURLToPath} from 'node:url';
const ROOT=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'../..');const DRV=process.env.DRV?path.resolve(ROOT,process.env.DRV):'';if(!DRV){console.error('DRV is not set: set DRV to the value driver binary');process.exit(1)}
const R=n=>Math.floor(Math.random()*n), pick=a=>a[R(a.length)];
const M=2n**63n, inI=x=>x>=-M&&x<M;
const buf=new DataView(new ArrayBuffer(8));
const digs=n=>{let s=String(1+R(9));while(s.length<n)s+=R(10);return s};
const gen=()=>{const k=R(9),g=R(2)?'-':'';
 if(k==0){buf.setUint32(0,R(2**32));buf.setUint32(4,R(2**32));const f=buf.getFloat64(0);return Number.isFinite(f)?JSON.stringify(f):'1'}
 if(k==1)return g+digs(1+R(25)); if(k==2)return g+digs(1+R(16))+'.'+digs(1+R(6));
 if(k==3)return g+String(BigInt(pick([2n**53n,2n**63n,2n**52n,2n**31n]))+BigInt(R(5)-2)).replace('-','');
 if(k==4)return g+R(1000); if(k==5)return g+R(100000)/100+''; if(k==6)return g+digs(1+R(5))+'e'+(R(60)-30);
 if(k==7)return g+'0.'+'0'.repeat(R(9))+digs(1+R(17)); return g+(R(2**30)/2**R(45))};
const dec=t=>{let m=/^(-?)(\d+)(?:\.(\d+))?(?:[eE]([+-]?\d+))?$/.exec(t);let d=BigInt(m[1]+m[2]+(m[3]||'')),e=Number(m[4]||0)-(m[3]||'').length;return[d,e]};
const cmp=(a,b)=>{let[x,e]=dec(a),[y,f]=dec(b);const m=Math.min(e,f);x*=10n**BigInt(e-m);y*=10n**BigInt(f-m);return x<y?-1:x>y?1:0};
const exactF=f=>{ // exact decimal of a double
 return f};
// model
const model=t=>{const [d,e]=dec(t);let v=null;if(e>=0&&e<40)v=d*10n**BigInt(e);else if(e<0&&e>-60&&d%10n**BigInt(-e)===0n)v=d/10n**BigInt(-e);
 if(d===0n)v=0n;if(v!==null&&inI(v))return{i:v};if(/^-?\d+$/.test(t))return{big:t};
 const f=Number(t);if(Number.isFinite(f)&&(f!==0)&&cmp(t,String(f))===0)return norm(f);return{big:t}};
const norm=f=>Number.isInteger(f)&&Math.abs(f)<=2**53?{i:BigInt(f)}:{f};
const show=v=>v.i!==undefined?String(v.i):v.big??JSON.stringify(v.f);
const fl=v=>v.i!==undefined?Number(v.i):v.big?Number(v.big):v.f;
const ar=(a,b,op)=>{if(a.i!==undefined&&b.i!==undefined){const x=a.i,y=b.i;let r;
 if(op=='+')r=x+y;if(op=='-')r=x-y;if(op=='*')r=x*y;if(op=='/')r=y&&x%y===0n?x/y:null;if(op=='%')r=y?x%y:null;if(r!=null&&inI(r))return{i:r}}
 const x=fl(a),y=fl(b);return norm(op=='+'?x+y:op=='-'?x-y:op=='*'?x*y:op=='/'?x/y:x%y)};
const s15=v=>v.f!==undefined&&Number.isFinite(v.f)&&!Number.isInteger(v.f)?String(Number(v.f.toPrecision(15))):show(v);
const N=200000,ps=[];for(let i=0;i<N;i++){let a=gen(),b=R(6)?gen():a;ps.push([a,b])}
const out=execFileSync(DRV,{input:ps.map(p=>`[${p}]`).join('\n')+'\n',maxBuffer:1<<30}).toString().split('\n');
const bad={};let n=0;
ps.forEach(([a,b],i)=>{const A=model(a),B=model(b),g=out[i].split('\t');
 const toD=v=>v.f!==undefined?null:show(v);let c;
 if(A.f===undefined&&B.f===undefined)c=cmp(show(A),show(B));else if(A.f!==undefined&&B.f!==undefined)c=A.f<B.f?-1:A.f>B.f?1:0;else c=null;
 const w=[`[${show(A)},${show(B)}]`,c,...['+','-','*','/','%'].map(o=>show(ar(A,B,o))),s15(A)];
 w.forEach((x,k)=>{if(x!==null&&String(x)!==g[k]){(bad[k]??=[]).push(`${a} ${b}: want ${x} got ${g[k]}`);n++}})});
console.log('mismatches',n,'of',N);for(const k in bad)console.log(k,bad[k].length,bad[k].slice(0,5));
// strings
const S=[];for(let i=0;i<50000;i++){let s='';for(let k=R(8);k>0;k--)s+=pick(['a','"','\\','\n','\u0001','é','中','😀','\ud800','\udc00','\u2028','\x7f','/']);S.push(R(2)?JSON.stringify({[s]:[s]}):'{"k":"'+[...s].map(c=>[...Array(c.length)].map((_,j)=>'\\u'+c.charCodeAt(j).toString(16).padStart(4,'0')).join('')).join('')+'"}')}
const o2=execFileSync(DRV,{input:S.join('\n')+'\n',maxBuffer:1<<30}).toString().split('\n');
let sb=0;S.forEach((t,i)=>{if(o2[i]!==JSON.stringify(JSON.parse(t))&&sb++<5)console.log(t,o2[i])});console.log('string mismatches',sb);
// malformed: mutate valid docs
const base=['{"a":[1,2.5e3,"x\\n",null,true],"b":{}}','[-0.1,[],{"k":"v"}]'];const Q=[];for(let i=0;i<100000;i++){let b=pick(base).split('');for(let k=1+R(2);k>0;k--){const p=R(b.length);const r=R(3);if(r==0)b.splice(p,1);else if(r==1)b.splice(p,0,pick('{}[],:"0-+.eE\\ntu '.split('')));else b[p]=pick('{}[],:"01-+.eE\\ntu '.split(''))}Q.push(b.join(''))}
const o3=execFileSync(DRV,{input:Q.join('\n')+'\n',maxBuffer:1<<30}).toString().split('\n');let qb=0;Q.forEach((t,i)=>{let ok=true;try{JSON.parse(t)}catch{ok=false}if(ok===(o3[i]==='ERR')&&qb++<5)console.log('accept differs',t,o3[i])});console.log('syntax mismatches',qb);

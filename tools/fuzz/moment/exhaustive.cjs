// Check: every HTML entity he knows (with and without ';', in three contexts),
// every numeric reference up to 0x11FFFF in steps, day boundaries of 800 years and of the far ends of the range,
// and every format token on them (skipped where moment itself prints NaN: the first year of the range). TZ=UTC DRV=... node tools/fuzz/moment/exhaustive.cjs
const path=require('path'),fs=require('fs'),{spawnSync}=require('child_process');const ROOT=path.resolve(__dirname,'../../..'),NM=ROOT+'/third_party/npm/';
const NOW=1800000000123,RD=Date;globalThis.Date=class extends RD{constructor(...a){a.length?super(...a):super(NOW)}static now(){return NOW}};
const moment=require(NM+'moment'),he=require(NM+'he');moment.suppressDeprecationWarnings=true;moment.now=()=>NOW;
const run=q=>{const r=spawnSync(path.resolve(ROOT,process.env.DRV),{input:q.map(x=>JSON.stringify(x)).join('\n')+'\n',maxBuffer:1<<30});const l=r.stdout.toString().split('\n');l.pop();if(l.length!==q.length)console.log('CRASH after',l.length,JSON.stringify(q[l.length]),r.stderr.toString().slice(0,300));return l};
const rep=(n,q,w)=>{const g=run(q),b=[];let sk=0;q.forEach((x,i)=>{if(w[i]===null)sk++;else if(g[i]!==w[i])b.push([JSON.stringify(x),w[i],g[i]])});console.log(`## ${n}: ${q.length} skipped ${sk} bad ${b.length}`);b.slice(0,8).forEach(x=>console.log('  ',x.join('  |  ').slice(0,240)))};
const lone=s=>/[\ud800-\udfff]/.test(s.replace(/[\ud800-\udbff][\udc00-\udfff]/g,''));
const names=[...new Set([...fs.readFileSync(NM+'he/he.js','utf8').matchAll(/'([A-Za-z][A-Za-z0-9]*)':'/g)].map(m=>m[1]))];
let q=[],w=[];const h=a=>{const o=he.decode(a);q.push({op:'h',a});w.push(lone(o)?null:o.replace(/\n/g,' '))};
for(const n of names)for(const c of [`&${n};`,`&${n}`,`&${n}x`,`&${n}=`,`a&${n.slice(0,-1)};`])h(c);rep(`entities (${names.length} names)`,q,w);
q=[];w=[];for(let c=0;c<0x120000;c+=c<0x3000?1:c>0xfd00&&c<0x10010?1:37){h(`&#${c};`);h(`&#x${c.toString(16)}z`)}rep('numeric references',q,w);
const T='M Mo MM MMM MMMM Q Qo D Do DD DDD DDDo DDDD d do dd ddd dddd e E w wo ww W Wo WW YY YYYY YYYYY YYYYYY Y y N NN NNNN NNNNN gg gggg ggggg GG GGGG GGGGG A a H HH h hh k kk m mm s ss S SS SSS SSSS SSSSSSSSS z zz Z ZZ X x L LL LLL LLLL l ll lll llll LT LTS Hmm Hmmss hmm hmmss'.split(' ').join('|');
q=[];w=[];const f=n=>{const m=moment(n);q.push({op:'f',n,f:T});const s=m.format(T);w.push(s.includes('NaN')?null:s+'|'+(m.isValid()?String(m.valueOf()):'invalid')+'|'+m.format())};
for(let y=1600;y<2400;y++)for(const [mo,d] of [[0,1],[0,4],[1,28],[1,29],[2,1],[11,28],[11,31]]){const t=Date.UTC(y,mo,d);f(t);f(t-1)}
for(const y of [-271821,-200000,-10000,-9999,-401,-400,-101,-100,-4,-1,0,1,4,99,100,999,9999,10000,99999,275760])for(const mo of [0,1,2,8,11])for(const d of [1,13,28]){const t=Date.UTC(2000,mo,d)+0;const x=new RD(0);x.setUTCFullYear(y,mo,d);if(!isNaN(+x)){f(+x);if(!isNaN(new RD(+x-1)))f(+x-1)}}
for(const n of [8.64e15,-8.64e15,8.64e15+1,-8.64e15-1,0,-1,999,1000])f(n);rep('format boundaries',q,w);

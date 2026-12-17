// Check: formatNumber / formatInteger / fromMillis over the whole double range,
// where fuzz.mjs stays below 1e22. Integers above 2^53 are skipped when the exact digits differ from the double.
// TZ=UTC DRV=<format driver> node tools/fuzz/regexfmt/bignum.mjs SEED
import {createRequire} from 'node:module';import {spawnSync} from 'node:child_process';import path from 'node:path';
const ROOT=path.resolve(import.meta.dirname,'../../..'),DRV=path.resolve(ROOT,process.env.DRV);const j=createRequire(import.meta.url)(ROOT+'/third_party/jsonata-js/src/jsonata.js');
let seed=Number(process.argv[2]||1);const rnd=()=>{seed=(seed+0x6D2B79F5)|0;let t=Math.imul(seed^(seed>>>15),1|seed);t=(t+Math.imul(t^(t>>>7),61|t))^t;return((t^(t>>>14))>>>0)/4294967296},R=n=>Math.floor(rnd()*n),pick=a=>a[R(a.length)];
const ev=async(e,b)=>{try{const r=await j(e).evaluate({},b);return r===undefined?'undefined':JSON.stringify(r)}catch(x){return x.code?'ERR '+x.code:null}};
const sets={formatNumber:['fn','$formatNumber($n,$a)',()=>(rnd()-.5)*10**(R(600)-300),()=>pick(['0','0.00','#,##0.00','0.0e0','00.00e00','#.##','0%','#,##0.###;(0)','0.00000000000000000000','$#,##0'])],
 formatInteger:['fi','$formatInteger($n,$a)',()=>pick([()=>R(2**31)*R(2**21),()=>10**R(16),()=>(R(1000)+1)*10**(3*R(5)),()=>-R(2**31)*R(2**21)])(),()=>pick(['w','W','Ww','w;o','Ww;o','0','#,##0','0;o','a','A'])],
 fromMillis:['fd','$fromMillis($n,$a)',()=>Math.round((rnd()-.5)*1.728e16),()=>pick(['[Y]-[M01]-[D01]','[Y0001]','[FNn] [W] [w] [d]','[Yw] [MNn]','[X]-[x]-[W01]-[F1]','[H01]:[m01]:[s01].[f001] [P]','[YI]','[C] [E]'])]};
for(const [name,[op,e,num,pic]] of Object.entries(sets)){const q=[],w=[];for(let i=0;i<20000;i++){const x={op,n:num(),a:pic()};q.push(x);w.push(await ev(e,x))}
 const g=spawnSync(DRV,{input:q.map(x=>JSON.stringify(x)).join('\n')+'\n',maxBuffer:1<<30}).stdout.toString().split('\n');let bad=[];q.forEach((x,i)=>{if(w[i]!==null&&w[i]!==g[i])bad.push([JSON.stringify(x),w[i],g[i]])});
 console.log(`## ${name}: ${q.length} skipped ${w.filter(x=>x===null).length} errors ${w.filter(x=>x?.startsWith('ERR')).length} bad ${bad.length}`);bad.sort((a,b)=>a[1].length-b[1].length).slice(0,6).forEach(x=>console.log('  ',x.join(' | ').slice(0,260)))}

// Check: doubles whose two shortest decimal forms are equally close (n + k/2^j near
// 2^53 and above). JavaScript takes the even digit. Values are built by addition, because such a literal would stay Big.
// node tools/fuzz/value-ties.mjs   (DRV = value driver)
import {execFileSync} from 'node:child_process';import path from 'node:path';
const DRV=path.resolve(import.meta.dirname,'../..',process.env.DRV);const R=n=>Math.floor(Math.random()*n);
const q=[];for(let i=0;i<200000;i++){const e=44+R(9);const a=2**e+R(2**e);q.push([a,(1+2*R(8))/2**(1+R(5))*(R(2)?1:-1)])}
for(let i=0;i<50000;i++){const e=53+R(10);q.push([2**e+R(2**30)*2**(e-40),0.5])}
for(let i=0;i<50000;i++){q.push([R(2**53)*2**(R(60)+10),0.5])}
const lit=x=>{const s=String(x);return s};
const out=execFileSync(DRV,{input:q.map(([a,b])=>`[${lit(a)},${lit(b)}]`).join('\n')+'\n',maxBuffer:1<<30}).toString().split('\n');
let n=0,skip=0;q.forEach(([a,b],i)=>{const g=out[i].split('\t')[2];if(Number.isInteger(a+b)){skip++;return}const w=String(a+b);if(g!==w&&n++<6)console.log(`${a} + ${b}: want ${w} got ${g}`)});console.log('ties: cases',q.length-skip,'bad',n);

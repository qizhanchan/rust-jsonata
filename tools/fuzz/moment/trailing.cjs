// Check: every combination of a date, separator, time, offset and trailing text.
// TZ=UTC DRV=<ext driver> node tools/fuzz/moment/trailing.cjs
const path=require('path'),{spawnSync}=require('child_process');const ROOT=path.resolve(__dirname,'../../..');if(process.env.TZ!=='UTC'){console.error('run with TZ=UTC');process.exit(1)}
const RD=Date;const NOW=1800000000123;globalThis.Date=class extends RD{constructor(...a){a.length?super(...a):super(NOW)}static now(){return NOW}};
const m=require(path.join(ROOT,'third_party/npm/moment'));m.suppressDeprecationWarnings=true;
const D=['2025-12-20','2025-12','2025','20251220','2025-354','2025-W51-6','12/20/2025','2025/12/20','Dec 20 2025','20 Dec 2025','Sat, 20 Dec 2025','+002025-12-20','2025-12-2'];
const S=['T',' ','t','  ',''],T=['','12:41:27','12:41','12:41:27.123','12:41:27,5','124127','12','24:00:00','12:41:27 PM','1:2:3'];
const O=['','Z','z',' Z','+00:00','-05:00','+0530','+05',' +05:30',' GMT',' GMT+0200',' UTC',' EST','-5:00'],X=['','Z','z',' ','Z ',' Z','+00:00','-','.','x',' (UTC)','0','AM',' 2024'];
const q=[];for(const d of D)for(const s of S)for(const t of T)for(const o of O)for(const x of X)q.push(d+s+t+o+x);
const out=spawnSync(path.resolve(ROOT,process.env.DRV),{input:q.map(a=>JSON.stringify({op:'p',a})).join('\n')+'\n',maxBuffer:1<<30}).stdout.toString().split('\n');
let bad=0;const g={};q.forEach((a,i)=>{const v=m(a);const w=(v.isValid()?v.valueOf():'invalid')+'|'+v.format();if(w!==out[i]){bad++;const k=(w[0]==='i'?'want invalid':out[i]?.[0]==='i'?'got invalid':'value');(g[k]??=[]).push(`${JSON.stringify(a)}: want ${w} got ${out[i]}`)}});
console.log('trailing: cases',q.length,'bad',bad);for(const k in g){console.log('#',k,g[k].length);const s=Math.max(1,g[k].length/8|0);for(let i=0;i<g[k].length&&i<8*s;i+=s)console.log('   ',g[k][i])}

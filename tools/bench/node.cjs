// node node.cjs RULES.json CASES.jsonl BINDINGS ROUNDS JSONATA.js : the same measurement with the JavaScript engine.
const fs=require('fs'),path=require('path');const ROOT=path.resolve(__dirname,'../..');const res=p=>p&&!path.isAbsolute(p)?path.resolve(ROOT,p):p;const [,,R0,C0,B0,N,J0]=process.argv;const R=res(R0),C=res(C0),B=res(B0),J=res(J0);const NM=path.join(ROOT,'third_party','npm')+'/';
const jsonata=require(path.resolve(J)),moment=require(NM+'moment'),he=require(NM+'he'),Decimal=require(NM+'decimal.js');moment.suppressDeprecationWarnings=true;
const sum=a=>{if(a===undefined)return 0;if(!Array.isArray(a))return a;let t=new Decimal(0);a.forEach(n=>{t=t.add(new Decimal(n))});return parseFloat(t)};
const g={};for(const f of fs.readdirSync(B))g[f.replace('.json','')]=JSON.parse(fs.readFileSync(path.join(B,f)));
const rules=JSON.parse(fs.readFileSync(R));let t0=process.hrtime.bigint();const ex=rules.map(r=>jsonata(r.text));console.log('compile all us',Number(process.hrtime.bigint()-t0)/1000|0);
for(const e of ex){e.assign('moment',(a,b,c,d)=>moment(a,b,c,d));e.assign('sum',a=>sum(a));e.assign('unescapeHtml',h=>he.decode(h));for(const k in g)e.assign(k,g[k])}
const cases=fs.readFileSync(C,'utf8').trim().split('\n').map(l=>{const c=JSON.parse(l);return[c.r,Buffer.from(c.data)]});
(async()=>{const run=async(n,rec)=>{for(let r=0;r<n;r++)for(const[i,d]of cases){const t=rec&&process.hrtime.bigint();const o=Buffer.from(JSON.stringify(await ex[i].evaluate(JSON.parse(d.toString()))));if(rec){rec[i]??=[0,0];rec[i][0]+=Number(process.hrtime.bigint()-t);rec[i][1]++}}};
await run(Math.max(3,N/4|0));const rec={};t0=process.hrtime.bigint();await run(+N,rec);const el=Number(process.hrtime.bigint()-t0);for(const i in rec)console.log('rule',rules[i].file,rec[i][0]/rec[i][1]/1000|0);const n=cases.length*N;console.log('total evals',n,'ns per eval',el/n|0,'evals per s',n/el*1e9|0,'rss MB',process.memoryUsage().rss/1e6|0)})();

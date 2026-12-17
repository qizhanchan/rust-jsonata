// Check: $moment called from a rule with arguments of every type, compared with
// jsonata-js + moment. TZ=UTC node tools/fuzz/moment/args.cjs [SEED] [N]   (JSONATA_BIN, default bin/jsonata)
const path=require('path'),{spawnSync}=require('child_process');const ROOT=path.resolve(__dirname,'../../..');if(process.env.TZ!=='UTC'){console.error('run with TZ=UTC');process.exit(1)}
const RD=Date;const NOW=1800000000123;globalThis.Date=class extends RD{constructor(...a){a.length?super(...a):super(NOW)}static now(){return NOW}};
const m=require(path.join(ROOT,'third_party/npm/moment'));m.suppressDeprecationWarnings=true;const jsonata=require(path.join(ROOT,'third_party/jsonata-js/src/jsonata.js'));
let s=+(process.argv[2]??1);const N=+(process.argv[3]??20000);const rnd=()=>{s=(s*1103515245+12345)&0x7fffffff;return s/0x7fffffff},R=n=>Math.floor(rnd()*n),P=a=>a[R(a.length)];
const K=['y','year','years','Y','M','month','months','Month','D','date','dates','DATE','d','day','days','h','hour','hours','m','minute','minutes','s','second','seconds','ms','millisecond','milliseconds','Q','quarter','w','week','W','isoWeek','DDD','dayOfYear','gg','weekYear','e','E','created_at','foo',''];
const num=()=>P([0,1,2,3,5,11,12,13,23,24,29,31,59,60,99,100,366,999,1000,2024,2025,1970,-1,-5,1.5,2.9,1e9,1766234487000,8.64e15,8.65e15,1e21]);
const scal=()=>P([num,num,num,()=>String(num()),()=>P(['','x',' 5','0x10','1e3','2025-12-20']),()=>null,()=>P([true,false])])();
const obj=()=>{const o={};for(let i=R(5);i>=0;i--){const k=P(K);o[k]=/^(y|Y)/.test(k)&&R(3)?P([2024,2025,'2025',1999,99]):R(6)?R(14):scal()}return o};
const arg=()=>P([obj,obj,obj,()=>({}),()=>Array.from({length:R(9)},()=>R(5)?P([2025,1,2,11,12,30,59,0]):scal()),scal,()=>[obj()],()=>({a:obj()}),()=>P(['2025-12-20T12:41:27+00:00Z','2025-12-20 12:41:27+00:00Z','2025-12-20T12:41:27ZZ'])])();
// The arguments are evaluated by jsonata-js; the methods are called on moment directly, because jsonata-js 2.3.3
// (unlike the version this profile imitates) refuses to call methods of host objects from a rule.
const D='YYYY-MM-DD';const E=[['$moment(a)',a=>m(a)],['$moment(a).utc().format()',a=>m(a).utc().format()],['$moment(a).isValid()',a=>m(a).isValid()],['$moment(a).format("YYYY-MM-DD HH:mm:ss.SSS Z")',a=>m(a).format('YYYY-MM-DD HH:mm:ss.SSS Z')],['$moment(a,"YYYY-MM-DD")',a=>m(a,D)],['$moment(a).valueOf()',a=>m(a).valueOf()]];
(async()=>{const q=Array.from({length:N},(_,id)=>{const[expr,fn]=P(E);return{id,expr,fn,data:{a:arg(),b:arg()},now:NOW}});
const out=spawnSync(path.resolve(ROOT,process.env.JSONATA_BIN??'bin/jsonata'),['batch','--profile','decimal'],{input:q.map(x=>JSON.stringify(x)).join('\n')+'\n',maxBuffer:1<<30}).stdout.toString().trim().split('\n');
let bad=0,err=0;const g={};for(const x of q){let w;try{const v=x.fn(await jsonata('a').evaluate(x.data));w=v===undefined?'undefined':JSON.stringify(v)??'undefined'}catch(e){w='error'}
let r;try{const o=JSON.parse(out[x.id]);r=o.error?'error':o.undefined?'undefined':JSON.stringify(o.result)}catch{r='CRASH'}if(w==='error'&&r==='error'){err++;continue}if(w!==r){bad++;const t=v=>v===null?'null':Array.isArray(v)?'array':typeof v;(g[x.expr+' '+t(x.data.a)+(x.expr.includes('b')?','+t(x.data.b):'')]??=[]).push(JSON.stringify(x.data)+' want '+w+' got '+r)}}
console.log('args: cases',N,'both error',err,'bad',bad);for(const k of Object.keys(g).sort((a,b)=>g[b].length-g[a].length).slice(0,25)){console.log('#',g[k].length,k);for(const l of g[k].sort((a,b)=>a.length-b.length).slice(0,2))console.log('   ',l.slice(0,230))}})();

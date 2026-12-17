// Driver protocol ($DRV, one JSON request per stdin line, one result line per request):
// {"op":"p","a":<string>}                         -> <millis|invalid>|<default format>
// {"op":"pf","a":<string>,"b":<format>}           -> <millis|invalid>|<default format>
// {"op":"h","a":<string>}                         -> decoded HTML entities
// {"op":"f","n":<millis>,"f":<format>,"a"?:<string>,"b"?:<string>}
//                                                 -> <formatted>|<millis|invalid>|<default format>
// Newlines inside a result are replaced with spaces.
const path=require('path');
const ROOT=path.resolve(__dirname,'../../..');
const NM=path.join(ROOT,'third_party','npm')+'/';
const DRV=process.env.DRV?path.resolve(ROOT,process.env.DRV):'';if(!DRV){console.error('DRV is not set: set DRV to the moment driver binary');process.exit(1)}
const {spawnSync}=require('child_process');const RD=Date;const NOW=1800000000123;globalThis.Date=class extends RD{constructor(...a){a.length?super(...a):super(NOW)}static now(){return NOW}};
const moment=require(NM+'moment'),he=require(NM+'he');moment.suppressDeprecationWarnings=true;moment.now=()=>NOW;
let seed=Number(process.argv[2]);const rnd=()=>{seed=(seed+0x6D2B79F5)|0;let t=Math.imul(seed^(seed>>>15),1|seed);t=(t+Math.imul(t^(t>>>7),61|t))^t;return((t^(t>>>14))>>>0)/4294967296};const R=n=>Math.floor(rnd()*n),pick=a=>a[R(a.length)];
const run=q=>{const out=[];while(out.length<q.length){const r=spawnSync(DRV,{input:q.slice(out.length).map(x=>JSON.stringify(x)).join('\n')+'\n',maxBuffer:1<<30});const l=r.stdout.toString().split('\n');l.pop();out.push(...l);if(out.length<q.length)out.push('PANIC '+r.stderr.toString().slice(0,200))}return out};
const rep=(n,q,w)=>{const g=run(q);let b=[];q.forEach((x,i)=>{if(w[i]!==null&&g[i]!==w[i])b.push([JSON.stringify(x),w[i],g[i]])});console.log(`## ${n} ${q.length} distinct ${new Set(q.map(x=>JSON.stringify(x))).size} valid ${w.filter(x=>x&&!x.includes('invalid')).length} bad ${b.length}`);b.sort((x,y)=>x[0].length-y[0].length).slice(0,12).forEach(x=>console.log('   ',x.join('   |   ').slice(0,230)))};
const seeds=['2024-01-02T10:11:12.345+08:00','2024-01-02 10:11:12','20240102T101112Z','2024-W05-3','2024-123','Tue, 02 Jan 2024 10:11:12 GMT','2 Jan 2024 10:11 EST','Jan 2, 2024 10:11 AM','January 2 2024 22:11:12','01/02/2024 10:11:12','1/2/24','2024/01/02','Tue Jan 02 2024 10:11:12 GMT+0800 (China Standard Time)','2024-01-02 10:11:12 +0000 UTC','2024-1-2','12:30','2024','Date 5','2024-01-02T10:11','10 2024 Jan','/Date(1700000000000+0800)/','2024-01-02 10:11 PM','(comment) Jan 2 2024','Jan 2 2024 10:11:12.5','2024-01-02T24:00:00Z','+002024-01-02T00:00:00Z','-000001-01-02'];
const bits=['-','/',':','.',',',' ','T','Z','+','AM','pm','GMT','UTC','PST','(x)','Jan','december','Mon','0','1','9','12','31','2024','99','+0800','-05:30','a','W','é','  ','\t'];
const mut=s=>{const c=[...s];for(let k=R(4);k>0;k--){const p=R(c.length+1);const m=R(3);if(m==0)c.splice(p,1+R(2));else if(m==1)c.splice(p,0,pick(bits));else c.splice(p,1,pick(bits))}return c.join('')};
const sh=m=>(m.isValid()?String(m.valueOf()):'invalid')+'|'+m.format();
{const q=[],w=[];for(let i=0;i<60000;i++){const a=mut(pick(seeds));q.push({op:'p',a});w.push(sh(moment(a)))}rep('parse',q,w)}
const T='M Mo MM MMM MMMM Q D Do DD DDD DDDD d ddd dddd e E w ww W WW YY YYYY YYYYY Y gg gggg GGGG A a H HH h hh k kk m mm s ss S SS SSS SSSS Z ZZ X x L LL LLL LT LTS l'.split(' ');
{const q=[],w=[];for(let i=0;i<40000;i++){let b='';for(let k=1+R(6);k>0;k--)b+=pick(T)+pick(['-',' ','/',':','','[at]',', ']);let a=moment(R(2**32)*1000+R(1000)-2**40).format(b);if(R(2))a=mut(a);q.push({op:'pf',a,b});w.push(sh(moment(a,b)))}rep('parseFormat',q,w)}
{const q=[],w=[];for(let i=0;i<40000;i++){let f='';for(let k=1+R(6);k>0;k--)f+=pick([...T,'N','NN','NNN','LLLL','ll','lll','llll','wo','Wo','dd','do','Qo','DDDo','zz','GG','SSSSSS'])+pick(['-',' ','','[x]','\\Y',']','[','b','é']);const n=pick([()=>R(2**32)*1000+R(1000)-2**40,()=>(rnd()-.5)*1.7e16,()=>(R(2**31)-2**30)*1e5])();const x={op:'f',n,f};let m=moment(n);if(R(2)){x.a=pick(['+0900','-05:30','Z','+1','abc','+14:00','','+09','0900','+25:00','UTC+8']);x.b=R(3)?'':'!';m=m.utcOffset(x.a,x.b=='!')}q.push(x);w.push((m.format(f)+'|'+sh(m)).replace(/\n/g,' '))}rep('format',q,w)}
const ent=['amp','lt','gt','quot','nbsp','copy','eacute','not','notin','para','times','timesb','sup2','AMP','Aacute','hellip','ThickSpace','fjlig','bne','nGt','zzz','acE'];
{const q=[],w=[];for(let i=0;i<40000;i++){let a='';for(let k=1+R(5);k>0;k--)a+=pick([()=>'&'+pick(ent)+pick([';',';','','=','1','a']),()=>'&#'+pick(['x','X',''])+pick(['41','0','80','9f','110000','d800','99999999999','FFFE','1F600','128512','65'])+pick([';','','g']),()=>pick(['&','a',' ','中','<b>','&#;','&amp;amp;'])])();const o=he.decode(a);q.push({op:'h',a});w.push(/[\ud800-\udfff]/.test(o)&&!/[\ud800-\udbff][\udc00-\udfff]/.test(o)?null:Buffer.from(o.replace(/\n/g,' ')).toString())}rep('unescape',q,w)}

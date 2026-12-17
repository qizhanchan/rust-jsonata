// Differential fuzz: node fuzz3.mjs SEED. DRV = regex driver ("re" and "rg" of fuzz.mjs).
// Texts with a non-BMP character are left out where our one-character rule differs (docs/behavior.md section 5).
// Case folding and classes over the BMP, then mostly valid patterns with the flags JSONata can produce (i, m).
import {spawnSync} from 'child_process';
const DRV=process.env.DRV;let seed=Number(process.argv[2]||9);const rnd=()=>{seed=(seed+0x6D2B79F5)|0;let t=Math.imul(seed^(seed>>>15),1|seed);t=(t+Math.imul(t^(t>>>7),61|t))^t;return((t^(t>>>14))>>>0)/4294967296};const R=n=>Math.floor(rnd()*n),pick=a=>a[R(a.length)];
const run=q=>{const r=spawnSync(DRV,{input:q.map(x=>JSON.stringify(x)).join('\n')+'\n',maxBuffer:1<<30});const l=r.stdout.toString().split('\n');l.pop();if(l.length!==q.length)console.log('CRASH after',l.length,JSON.stringify(q[l.length]),r.stderr.toString().slice(0,300));return l};
const want=x=>{try{const m=new RegExp(x.a,x.b).exec(x.t);return m?JSON.stringify([...m].map(y=>y===undefined?null:y))+Buffer.byteLength(x.t.slice(0,m.index)):'null'}catch{return 'ERR'}};
const wantG=x=>{try{return String([...x.t.matchAll(new RegExp(x.a,x.b+'g'))].length)}catch{return 'ERR'}};
const rep=(n,q)=>{const g=run(q),k={};let bad=0,err=0,hit=0;q.forEach((x,i)=>{const w=(x.op=='rg'?wantG:want)(x);if(w=='ERR')err++;else if(w!='null')hit++;if(w!==g[i]){bad++;const c=(w=='ERR'?'ERR':w=='null'?'null':'val')+'->'+(['ERR','null','EXPENSIVE'].includes(g[i])?g[i]:'val');(k[c]??=[]).push([x.a,x.b,x.t,w,g[i]])}});console.log(`## ${n}: ${q.length} distinct ${new Set(q.map(x=>JSON.stringify(x))).size} err ${err} hit ${hit} bad ${bad}`);for(const c in k)console.log(' ',c,k[c].length,k[c].sort((a,b)=>a[0].length+a[2].length-b[0].length-b[2].length).slice(0,6).map(x=>JSON.stringify(x)).join('\n      '))};

// 1 case folding over the BMP
for(const b of ['i','iu']){const q=[];for(let c=0x80;c<0x10000;c++){if(c>=0xd800&&c<0xe000)continue;const s=String.fromCharCode(c),o=new Set([s.toUpperCase(),s.toLowerCase(),s.toUpperCase().toLowerCase(),s.toLowerCase().toUpperCase()]);for(const t of o)if(t!==s&&[...t].length==1){q.push({op:'re',a:s,b,t});q.push({op:'re',a:`[${s}]`,b,t})}}rep('fold '+b,q)}
{const q=[];for(let c=0x80;c<0x10000;c++){if(c>=0xd800&&c<0xe000)continue;const t=String.fromCharCode(c);for(const a of ['\\s','\\w','.','\\b','[^a-z]'])q.push({op:'re',a,b:pick(['','i','iu']),t})}rep('classes',q)}
// mostly valid patterns; flags that JSONata can produce (i, m), named groups balanced
let names=0;
const at=d=>{const k=R(d>0?24:9);if(k<5)return pick([...'abcAB_1 ']);if(k==5)return pick(['\\1','\\2','\\3','\\w','\\s','\\d','\\W','\\S']);if(k==6)return pick(['\\u0061','\\x41','\\07','\\8','\\c1','\\-','\\e','\\p{L}','\\u{61}','\\n']);if(k==7)return pick(['[a-\\d]','[^ab]','[]','[^]','[\\c1]','[\\1]','[a-c-e]','[\\w-a]','[A-_]']);if(k==8)return pick(['^','$','\\b','\\B','.']);
 const o=pick(['(','(','(','(?:','(?=','(?!','(?<=','(?<!','(?<=','(?<n'+'>']);let p=o;if(o=='(?<n>')p='(?<n'+(names++)+'>';return p+al(d-1)+')'};
const te=d=>{const a=at(d);const look=/^\(\?<?[=!]/.test(a)||['^','$','\\b','\\B'].includes(a);return a+(look||R(2)?(a.startsWith('(?<n')&&!R(3)?'\\k<'+a.slice(3,a.indexOf('>'))+'>':''):pick(['*','+','?','*?','+?','??','{2}','{1,2}','{0}','{0,2}?','{1,}','{,3}','{1,']))};
const sq=d=>{let s='';for(let n=1+R(3);n>0;n--)s+=te(d);return s};const al=d=>{let s=sq(d);while(!R(4))s+='|'+(R(5)?sq(d):'');return s};
for(const op of ['re','rg']){const q=[];for(let i=0;i<200000;i++){names=0;let t='';for(let n=R(16);n>0;n--)t+=pick([...'aaabbbcABC_1 \nα','a','b','中','😀']);q.push({op,a:al(3),b:pick(['','','i','m','im']),t})}rep('valid '+op,q.filter(x=>!/😀/.test(x.t)||op=='re'&&!/[\[.\\^]/.test(x.a)))}

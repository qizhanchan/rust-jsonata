// Golden answers for moment/ and htmlentity/. Inputs are synthetic.
// usage: TZ=UTC node gen-moment.cjs <node_modules> <outdir>
const fs=require('fs'),path=require('path');const NM=path.resolve(process.argv[2])+'/',out=process.argv[3];
const moment=require(NM+'moment'),he=require(NM+'he');moment.suppressDeprecationWarnings=true;
const NOW=1800000000123;Date.now=()=>NOW;moment.now=()=>NOW;
let seed=42;const R=n=>{seed=Math.imul(seed^(seed>>>15),2246822519)+0x9e3779b9|0;return((seed>>>0)/4294967296*n)|0},pick=a=>a[R(a.length)];
const p=(n,w)=>String(n).padStart(w,'0');const MN=['Jan','Feb','Mar','Apr','May','Jun','Jul','Aug','Sep','Oct','Nov','Dec'],DN=['Sun','Mon','Tue','Wed','Thu','Fri','Sat'];
const full=['January','February','March','April','May','June','July','August','September','October','November','December'];
const inputs=()=>{const y=pick([1970+R(80),1970+R(80),2024,1999,R(10000)]),m=1+R(12),d=1+R(pick([28,31])),H=R(24),M=R(60),s=R(60),f=R(1000),D=new Date(Date.UTC(y,m-1,d));
 const off=pick(['Z','','+08:00','-0500','+0530','+09','+0000',' +0000',' Z',' +08:00']),ff=pick(['','','.'+p(f,3),'.'+f,'.'+p(R(1e6),6),','+p(f,3)]);
 const date=`${p(y,4)}-${p(m,2)}-${p(d,2)}`,time=`${p(H,2)}:${p(M,2)}:${p(s,2)}`;
 return pick([()=>date,()=>date+'T'+time+ff+off,()=>date+' '+time+ff+off,()=>date+'T'+time+off,()=>date+'T'+time+off,()=>date+' '+time.slice(0,5)+off,()=>`${p(y,4)}${p(m,2)}${p(d,2)}`,()=>`${p(y,4)}${p(m,2)}${p(d,2)}T${p(H,2)}${p(M,2)}${p(s,2)}${off}`,
 ()=>`${p(y,4)}-${p(m,2)}`,()=>p(y,4),()=>`${p(y,4)}-W${p(1+R(53),2)}-${1+R(7)}`,()=>`${p(y,4)}-${p(1+R(366),3)}`,()=>`${DN[D.getUTCDay()]}, ${p(d,2)} ${MN[m-1]} ${p(y,4)} ${time} ${pick(['+0000','GMT','-0800','EST','UT'])}`,()=>`${d} ${MN[m-1]} ${p(y,4)} ${time} +0100`,
 ()=>`${p(m,2)}/${p(d,2)}/${p(y,4)}`,()=>`${p(m,2)}/${p(d,2)}/${p(y,4)} ${time}`,()=>`${m}/${d}/${p(y,4)} ${1+R(12)}:${p(M,2)} ${pick(['AM','PM'])}`,()=>`${MN[m-1]} ${d}, ${p(y,4)}`,()=>`${full[m-1]} ${d}, ${p(y,4)} ${time}`,()=>`${d} ${full[m-1]} ${p(y,4)}`,()=>`${p(y,4)}/${p(m,2)}/${p(d,2)} ${time}`,()=>`${date} ${time} +0000 UTC`,()=>D.toString?`${DN[D.getUTCDay()]} ${MN[m-1]} ${p(d,2)} ${p(y,4)} ${time} GMT+0000 (Coordinated Universal Time)`:'',
 ()=>String(R(2**31)),()=>String(R(2**31)*1000),()=>pick(['','nullZ','undefinedZ','null','Z','abc','2024-13-01','2024-02-30','2024-01-02T25:00:00Z','24-01-02','2024-1-2','0000-00-00 00:00:00','0000-00-00','not a date','2024-01-02T','T10:00','2024-01-02 24:00:00','2024-01-02  10:11','2024-01-02T10:11:12+25:00','2024-01-02T00:00:00T00:00:00'])])()};
const L=[];const show=m=>({valid:m.isValid(),ms:m.isValid()?m.valueOf():null,json:m.toJSON()??null,fmt:m.format()});
for(let i=0;i<9000;i++){const s=inputs();if(/^(Mon|Tue|Wed|Thu|Fri|Sat|Sun) ... .. .{4} /.test(s)&&R(2))continue;const m=moment(s);L.push({op:'parse',in:s,...show(m),utc:m.clone().utc().format()})}
for(const v of [0,1700000000,1700000000000,-1,1.5,1700000000123.9,8.64e15,8.64e15+1,-8.64e15,1e20,null])L.push({op:'parse',in:v,...show(moment(v)),utc:moment(v).utc().format()});
for(const v of [true,false])L.push({op:'parse',in:v,...show(moment(v)),utc:'Invalid date'});
const toks='M Mo MM MMM MMMM Q Qo D Do DD DDD DDDo DDDD d do dd ddd dddd e E w wo ww W Wo WW YY YYYY YYYYY Y gg gggg GG GGGG A a H HH h hh k kk m mm s ss S SS SSS SSSS SSSSSS z zz Z ZZ X x L LL LLL LLLL LT LTS l ll lll llll N'.split(' ');
const F=['YYYYMMDD','YYYY-MM-DD','HH:mm:ss','YYYY-MM-DDTHH:mm:ss[Z]','YYYY-MM-DD HH:mm:ss Z','YYYY-MM-DDTHH:mm:ssZ','YYYY-MM-DDTHH:mm:ss.SSS[Z]','dddd, MMMM Do YYYY, h:mm:ss a','[Today is] dddd','[[]YYYY[]]','\\YYYYY','ddd, DD MMM YYYY HH:mm:ss ZZ'];
const offs=['+0000','+0900','-0500','+05:30','Z','+08:00',0,540,-300,8,-12,15,16,'+1400','abc','',-0.5];
for(let i=0;i<7000;i++){const ms=pick([()=>R(2**31)*1000+R(1000),()=>-R(2**31)*1000,()=>Date.UTC(1995+R(60),pick([0,11]),pick([1,2,3,4,28,29,30,31]),R(24),R(60),R(60),R(1000)),()=>(R(2**31)-2**30)*100000])();
 let f=R(3)?(()=>{let s='';for(let k=1+R(4);k>0;k--)s+=pick(toks)+pick(['','-',' ','/','[T]',':']);return s})():pick(F);const o={op:'format',ms,fmt:f};let m=moment(ms);if(R(3)){o.off=pick(offs);o.keep=!R(4);m=m.utcOffset(o.off,o.keep)}o.out=m.format(f);o.json=m.toJSON();o.def=m.format();L.push(o)}
const PF=['YYYY-MM-DD HH:mm:ss Z','YYYY-MM-DD','YYYYMMDD','MM/DD/YYYY','DD/MM/YYYY HH:mm','YYYY-MM-DD HH:mm:ss','MMM D, YYYY h:mm A','D MMMM YYYY','X','x','YYYY-MM-DDTHH:mm:ss.SSSZ','DDDD YYYY','HH:mm','YY-M-D'];
for(let i=0;i<5000;i++){const f=pick(PF);let s;if(R(3)){const m=moment(Date.UTC(1970+R(80),R(12),1+R(31),R(24),R(60),R(60),R(1000)));s=m.format(f);if(!R(4)){const c=[...s];c.splice(R(c.length),R(2),pick([...'0129-/ :TZax']));s=c.join('')}}else s=inputs();const m=moment(s,f);L.push({op:'parsefmt',in:s,pic:f,...show(m),utc:m.clone().utc().format()})}
const uniq=[...new Set(L.map(x=>JSON.stringify(x)))];fs.mkdirSync(out,{recursive:true});fs.writeFileSync(path.join(out,'moment.jsonl'),uniq.join('\n')+'\n');
const H=[];const names=['amp','lt','gt','quot','apos','nbsp','copy','eacute','Eacute','hellip','NotEqualTilde','not','notin','para','ampamp','zwj','CounterClockwiseContourIntegral','foo','reg','times','timesb','frac12','sup2','Aacute','ouml'];
for(let i=0;i<4000;i++){let s='';for(let k=1+R(6);k>0;k--)s+=pick([()=>'&'+pick(names)+pick([';',';','','x',' ','=','1']),()=>'&#'+pick([R(300),R(70000),128+R(32),0,55296,1114112,65534,10,39])+pick([';',';','','a']),()=>'&#'+pick(['x','X'])+pick([R(300),R(1114200),128+R(32)]).toString(16)+pick([';','',' ']),()=>pick(['a','<b>','é','&','&&','&#','&#x',' ','中','&;','&#x;'])])();H.push(JSON.stringify({in:s,out:he.decode(s)}))}
fs.writeFileSync(path.join(out,'unescape.jsonl'),[...new Set(H)].join('\n')+'\n');console.log(uniq.length,H.length);

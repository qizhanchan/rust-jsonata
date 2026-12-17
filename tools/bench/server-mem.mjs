// Server memory after large requests: node tools/bench/server-mem.mjs BINARY EMPTY_DATA_DIR [concurrency 8] [session-retain 16M]
// On macOS freed pages stay in the allocator (MALLOC_LARGE (empty) in vmmap): compare the ALLOCATED column, not rss.
import {spawn,execSync} from 'child_process';const [bin,dir,conc='8',retain='16M']=process.argv.slice(2);const port=18977;
const p=spawn(bin,['--addr','127.0.0.1:'+port,'--data-dir',dir,'--session-retain',retain],{stdio:'ignore'});const U='http://127.0.0.1:'+port;const sl=ms=>new Promise(r=>setTimeout(r,ms));
for(let i=0;i<50;i++){try{await fetch(U+'/healthz');break}catch{await sl(50)}}
const rss=()=>Math.round(+execSync('ps -o rss= -p '+p.pid)/1024);const fp=()=>{try{return execSync('footprint -p '+p.pid+' 2>/dev/null | grep -iE "Footprint:|MALLOC" | head -8').toString().trim()}catch{return 'n/a'}};
await fetch(U+'/v1/rules/c',{method:'PUT',body:'{"expression":"$count(items)"}'});console.log('start',rss(),'MB');
const items=[];for(let i=0;i<200000;i++)items.push({id:i,name:'item number '+i,price:i*1.25,tags:['a','b'],note:'xxxxxxxxxxxxxxxx'});const body=JSON.stringify({items});console.log('body',(body.length/1e6).toFixed(1),'MB');
for(let round=1;round<=4;round++){let bad=0,n=0;await Promise.all(Array.from({length:+conc},async()=>{while(n<50){n++;const r=await fetch(U+'/v1/rules/c/evaluate',{method:'POST',body});const t=await r.text();if(t!=='{"result":200000}'){bad++;if(bad<3)console.log(r.status,t.slice(0,100))}}}));console.log('round',round,'bad',bad,'rss',rss())}
await sl(4000);console.log('after 4s rss',rss());console.log(fp());
for(let i=0;i<3000;i++)await (await fetch(U+'/v1/rules/c/evaluate',{method:'POST',body:'{"items":[1,2]}'})).text();console.log('after 3000 small rss',rss());
try{console.log(execSync('vmmap -summary '+p.pid+' 2>/dev/null | grep -E "Physical|MALLOC|TOTAL|DefaultMalloc|zone" | head -16').toString())}catch{}
p.kill('SIGINT');

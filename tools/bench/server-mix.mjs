// Throughput (needs wrk) and abandoned evaluations: node tools/bench/server-mix.mjs BINARY EMPTY_DATA_DIR [skip-disconnect]
import {spawn,spawnSync} from 'child_process';import net from 'net';const [bin,dir]=process.argv.slice(2);const port=18979;const env={...process.env};delete env.JSONATAD_TOKEN;
const p=spawn(bin,['--addr','127.0.0.1:'+port,'--data-dir',dir,'--eval-timeout','1000'],{stdio:'ignore',env});const U='http://127.0.0.1:'+port;const sl=ms=>new Promise(r=>setTimeout(r,ms));
for(let i=0;i<50;i++){try{await fetch(U+'/healthz');break}catch{await sl(50)}}
const put=(n,e)=>fetch(U+'/v1/rules/'+n,{method:'PUT',body:JSON.stringify({expression:e})}).then(r=>r.status);
await put('small','{"id": id, "n": $count(items)}');await put('loop','($f:=function(){$f()};$f())');await put('order','{"id":id,"total":$sum(items.(price*qty)),"names":items[qty>1].$uppercase(name),"first":items^(>price)[0].name}');
const fs=await import('fs');
const bodies={small:'{"id":7,"items":[1,2,3]}',order:JSON.stringify({id:7,items:Array.from({length:20},(_,i)=>({name:'item'+i,price:i*1.5,qty:i%4}))})};
for(const n of ['small','order']){const L=`${dir}/../${n}.lua`;fs.writeFileSync(L,`wrk.method="POST"\nwrk.body=[==[${bodies[n]}]==]\n`);const t=await(await fetch(U+`/v1/rules/${n}/evaluate`,{method:'POST',body:bodies[n]})).text();const o=spawnSync('wrk',['-t4','-c64','-d6s','--latency','-s',L,U+`/v1/rules/${n}/evaluate`]).stdout.toString();console.log(n,t.slice(0,60),o.match(/99%\s+\S+/)?.[0],o.match(/Requests\/sec:\s+\S+/)?.[0],o.match(/Non-2xx.*/)?.[0]??'')}
// disconnect during evaluation: 200 clients start an endless rule and leave
if(!process.argv[4]){const t0=Date.now();for(let i=0;i<200;i++){const s=net.connect(port,'127.0.0.1',()=>{s.write('POST /v1/rules/loop/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\n{}');setTimeout(()=>s.destroy(),50)});s.on('error',()=>{})}
await sl(200);const r=await fetch(U+'/v1/rules/small/evaluate',{method:'POST',body:bodies.small});console.log('after 200 abandoned endless evaluations: status',r.status,'waited',Date.now()-t0,'ms');
const m=await(await fetch(U+'/metrics')).text();console.log(m.split('\n').filter(l=>/^jsonatad_(active|queue|inflight|.*panic)/.test(l)).join(' | '))}
p.kill('SIGINT');

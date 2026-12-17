import {spawn,execFileSync} from 'child_process';import http from 'http';import net from 'net';import fs from 'fs';import os from 'os';import crypto from 'crypto';
const dir=fs.mkdtempSync(os.tmpdir()+'/jd-');const port=18000+Math.floor(Math.random()*9000);const tok=crypto.randomBytes(16).toString('hex');
const c=spawn(process.argv[2],['--addr','127.0.0.1:'+port,'--data-dir',dir],{env:{PATH:process.env.PATH,JSONATAD_TOKEN:tok},stdio:'ignore'});const sl=ms=>new Promise(r=>setTimeout(r,ms));await sl(500);
const rss=()=>Math.round(+execFileSync('ps',['-o','rss=','-p',String(c.pid)]).toString()/1024);
const call=(m,p,b,t=tok)=>new Promise((res,rej)=>{const t0=performance.now();const r=http.request({host:'127.0.0.1',port,method:m,path:p,headers:{authorization:'Bearer '+t,...(b?{'content-length':Buffer.byteLength(b)}:{})}},x=>{let s='';x.on('data',d=>s+=d);x.on('end',()=>res({s:x.statusCode,ms:Math.round(performance.now()-t0),b:s.slice(0,120)}))});r.on('error',e=>res({s:String(e)}));r.end(b)});
console.log('start rss',rss());
// 1. 30 unauthenticated connections, 39 MB each, body never finished
const socks=[];for(let i=0;i<30;i++){const s=net.connect(port,'127.0.0.1');s.on('error',()=>{});let closed=false,ans='';s.on('data',d=>ans+=d);s.on('close',()=>s.gone=true);s.ans=()=>ans;s.write(`POST /v1/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: ${39<<20}\r\n\r\n`);s.write(Buffer.alloc(38<<20,97));socks.push(s)}
await sl(3000);console.log('30 unauthenticated unfinished 38 MB bodies: rss',rss(),'answered',socks.filter(s=>s.ans()).length,'closed',socks.filter(s=>s.gone).length,'health',await call('GET','/healthz'));
await sl(1000);socks.forEach(s=>s.destroy());await sl(1000);console.log('after closing them: rss',rss());
// 2. slow headers
const slow=net.connect(port,'127.0.0.1');let t0=Date.now(),end;slow.on('error',()=>{});slow.on('close',()=>end=Date.now()-t0);slow.write('GET /healthz HTTP/1.1\r\nHost:');const idle=net.connect(port,'127.0.0.1');let iend;idle.on('close',()=>iend=Date.now()-t0);idle.on('error',()=>{});
// 3. compile big expressions while asking for health on many connections
for(const[n,e]of[['1 MB sum','1'+'+1'.repeat(499000)],['1 MB array','['+'1,'.repeat(499000)+'1]'],['1 MB string','"'+'a'.repeat(1000000)+'"'],['1 MB path','a'+'.b'.repeat(499000)],['1 MB nested','('.repeat(1000000)],['1 MB objects','['+'{"a":b},'.repeat(120000)+'1]']]){const p=call('PUT','/v1/rules/big',JSON.stringify({expression:e}));const h=[];for(let i=0;i<60;i++){h.push(call('GET','/healthz'));await sl(3)}const hr=await Promise.all(h);console.log(n,JSON.stringify(await p),'worst health ms',Math.max(...hr.map(x=>x.ms)),'rss',rss())}
await sl(Math.max(0,65000-(Date.now()-t0)));console.log('slow header closed after',end??'never (65 s)','idle closed after',iend??'never (65 s)');
console.log('alive',c.exitCode===null);c.kill('SIGKILL');fs.rmSync(dir,{recursive:true});process.exit()

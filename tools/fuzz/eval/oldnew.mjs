// Check for refactorings: two binaries must print the same bytes, errors included,
// for every suite expression under small and large depth limits. D1012 (time) is ignored: it depends on speed.
// node tools/fuzz/eval/oldnew.mjs OLD NEW
import fs from 'fs';import path from 'path';import {spawnSync} from 'child_process';const ROOT=path.resolve(import.meta.dirname,'../../..');
const ex=new Set();for(const l of fs.readFileSync(ROOT+'/testdata/ast.jsonl','utf8').trim().split('\n')){const o=JSON.parse(l);if(o.expr&&o.expr.length<2000&&!/millis|now|random|shuffle/i.test(o.expr))ex.add(o.expr)}
const D=[{a:[1,2,{b:3,c:[4,5]}],x:null,s:'héllo',o:{k:'v',n:1.5},t:true,e:[],m:{}},[1,[2,3],{a:{b:[{c:1},{c:[2]}]}}],{Account:{Order:[{OrderID:'o1',Product:[{Price:1.5,Quantity:2,SKU:'x',Description:{Colour:'Purple'}},{Price:3,Quantity:1,SKU:'y'}]}]},foo:{bar:42,blah:[{baz:{fud:'hello'}},{bazz:'gotcha'}]}},null,5];
const q=[];for(const expr of ex)for(const data of D.slice(0,3)){for(const depth of [1,2,3,4,5,7,10,16,1000])q.push({id:q.length,expr,data,depth,timelimit:200,now:1800000000123})}for(const expr of ex)for(const data of D.slice(3))q.push({id:q.length,expr,data,timelimit:200,now:1800000000123});
const inp=q.map(x=>JSON.stringify(x)).join('\n')+'\n';const run=b=>spawnSync(b,['batch'],{input:inp,maxBuffer:2**31-1,env:{...process.env}}).stdout.toString().split('\n');
const a=run(process.argv[2]),b=run(process.argv[3]);let n=0,err=0;const g={};q.forEach((x,i)=>{if(a[i]?.includes('"error"'))err++;if(a[i]!==b[i]&&!/D1012/.test(a[i]+b[i])){n++;const k=(a[i]?.match(/"code":"(\w+)"/)?.[1]??'value')+'->'+(b[i]?.match(/"code":"(\w+)"/)?.[1]??'value');(g[k]??=[]).push(`depth ${x.depth} ${x.expr.slice(0,90)} | ${a[i]?.slice(0,130)} | ${b[i]?.slice(0,130)}`)}});
console.log('cases',q.length,'errors',err,'differences',n);for(const k in g){console.log('#',g[k].length,k);for(const l of g[k].slice(0,4))console.log('   ',l)}

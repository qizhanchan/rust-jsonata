// End-to-end acceptance of jsonatad. Usage: node tools/e2e.mjs [path/to/jsonatad]
// Starts its own server processes on free ports, with temporary data directories, and stops them.
import {spawn} from 'node:child_process';
import http from 'node:http';
import net from 'node:net';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';

const BIN = path.resolve(process.argv[2] ?? 'bin/jsonatad');
const TMP = fs.mkdtempSync(path.join(os.tmpdir(), 'jsonatad-e2e-'));
let failed = 0, passed = 0;
const ok = (name, cond, info = '') => { if (cond) passed++; else { failed++; console.log('FAIL', name, String(info).slice(0, 300)); } };
const sleep = ms => new Promise(r => setTimeout(r, ms));
const freePort = () => new Promise(r => { const s = net.createServer().listen(0, '127.0.0.1', () => { const p = s.address().port; s.close(() => r(p)); }); });
const live = new Set();
process.on('exit', () => { for (const c of live) c.kill('SIGKILL'); fs.rmSync(TMP, {recursive: true, force: true}); });

async function start(dir, flags = [], token, addr) {
  const port = await freePort();
  const env = {PATH: process.env.PATH, HOME: TMP, ...(token ? {JSONATAD_TOKEN: token} : {})};
  const child = spawn(BIN, ['--addr', `${addr ?? '127.0.0.1'}:${port}`, '--data-dir', dir, ...flags], {env});
  live.add(child);
  const s = {port, child, log: '', exit: new Promise(r => child.on('exit', (c, sig) => { live.delete(child); s.code = c ?? sig; r(s.code); }))};
  child.stderr.on('data', d => s.log += d); child.stdout.on('data', d => s.log += d);
  for (let i = 0; i < 100 && s.code === undefined; i++) {
    try { if ((await call(s, 'GET', '/healthz')).status === 200) return s; } catch {}
    await sleep(50);
  }
  return s;
}
const call = (s, method, url, body, {agent, headers = {}, timeout = 30000} = {}) => new Promise((res, rej) => {
  const data = body === undefined ? undefined : Buffer.isBuffer(body) || typeof body === 'string' ? Buffer.from(body) : Buffer.from(JSON.stringify(body));
  const r = http.request({host: '127.0.0.1', port: s.port, method, path: url, agent, timeout,
    headers: {...(data ? {'content-type': 'application/json', 'content-length': data.length} : {}), ...headers}}, m => {
    const c = []; m.on('data', d => c.push(d)); m.on('error', rej);
    m.on('end', () => { const text = Buffer.concat(c).toString(); let json; try { json = JSON.parse(text); } catch {} res({status: m.statusCode, headers: m.headers, text, json}); });
  });
  r.on('timeout', () => r.destroy(new Error('timeout'))); r.on('error', rej); r.end(data);
});
const put = (s, n, expression, o) => call(s, 'PUT', `/v1/rules/${n}`, {expression}, o);
const run = (s, n, input, o) => call(s, 'POST', `/v1/rules/${n}/evaluate`, input, o);

async function basics() {
  const dir = path.join(TMP, 'a'), s = await start(dir);
  ok('starts', s.code === undefined, s.log);
  let r = await put(s, 'Order', '{"id": id, "n": $count(items)}');
  ok('put', r.status < 300 && r.json?.version === 1, r.text);
  r = await run(s, 'Order', '{"id":589084071224307838838,"items":[1,2]}');
  ok('big integer kept', r.text.includes('"id":589084071224307838838') && r.json?.result?.n === 2, r.text);
  ok('content type', /^application\/json/.test(r.headers['content-type'] ?? ''), r.headers['content-type']);
  ok('content length', +r.headers['content-length'] === Buffer.byteLength(r.text));
  r = await put(s, 'Order', '{"id": id, "n": $count(items)}'); ok('same text, same version', r.json?.version === 1, r.text);
  r = await put(s, 'Order', 'id + 1'); ok('second version', r.json?.version === 2, r.text);
  r = await run(s, 'Order', '{"id":9007199254740993}'); ok('int64 arithmetic', r.text.replace(/\s/g, '') === '{"result":9007199254740994}', r.text);
  r = await call(s, 'POST', '/v1/rules/Order/evaluate?version=1', '{"id":1}'); ok('old version', r.json?.result?.id === 1, r.text);
  r = await call(s, 'GET', '/v1/rules/Order?version=1'); ok('get old text', r.json?.expression?.startsWith('{"id"'), r.text);
  r = await put(s, 'order', '"lower"'); ok('case is kept apart', r.json?.version === 1 && (await run(s, 'Order', '{"id":1}')).json?.result === 2, r.text);
  r = await put(s, 'bad', '{"a": '); ok('compile error 400', r.status === 400 && r.json?.error?.code && typeof r.json.error.position === 'number', r.text);
  ok('bad rule is not stored', (await call(s, 'GET', '/v1/rules/bad')).status === 404);
  r = await put(s, 'Order', '((('); ok('bad update refused', r.status === 400 && (await run(s, 'Order', '{"id":1}')).json?.result === 2, r.text);
  r = await run(s, 'Order', '{"id":"x"}'); ok('evaluation error 422', r.status === 422 && r.json?.error?.code === 'T2001', r.text);
  r = await run(s, 'Order', '{"id":'); ok('broken input 400', r.status === 400, r.text);
  r = await run(s, 'Order', '{}'); ok('undefined has no result', r.status === 200 && r.json && !('result' in r.json), r.text);
  ok('missing rule 404', (await run(s, 'nope', '{}')).status === 404);
  r = await call(s, 'POST', '/v1/rules/Order', '{}'); ok('405 with Allow', r.status === 405 && r.headers.allow, r.status);
  ok('unknown path 404', (await call(s, 'GET', '/nope')).status === 404);
  for (const n of ['..', '.', '%2e%2e', 'a%2Fb', '..%2F..%2Fx', 'a%00b', 'a%0Ab', 'x'.repeat(129), '%E4%B8%AD']) {
    r = await put(s, n, '1').catch(e => ({status: 0, text: String(e)})); ok('name refused ' + n.slice(0, 20), r.status >= 300 && r.status < 500, r.status + r.text);
  }
  const outside = fs.readdirSync(TMP).filter(x => x !== 'a'); ok('nothing written outside', outside.length === 0, outside);
  r = await call(s, 'POST', '/v1/evaluate', '{"expression":"$x + a","input":{"a":9007199254740993},"bindings":{"x":1}}'); ok('ad hoc', r.text.includes('9007199254740994'), r.text);
  r = await call(s, 'POST', '/v1/evaluate', '{"expression":"1","inptu":1}'); ok('unknown field 400', r.status === 400, r.text);
  for (const e of ['$sum', '/a/', 'function($v){$v}']) { r = await call(s, 'POST', '/v1/evaluate', {expression: e, input: null}); ok('function result is valid JSON ' + e, r.json, r.text); }
  r = await call(s, 'GET', '/v1/rules'); ok('list', JSON.stringify(r.json).includes('"Order"') && JSON.stringify(r.json).includes('"order"'), r.text);
  r = await call(s, 'DELETE', '/v1/rules/order'); ok('delete', r.status < 300 && (await run(s, 'order', '{}')).status === 404);
  r = await call(s, 'GET', '/metrics'); ok('metrics', r.status === 200 && /^# TYPE/m.test(r.text) && !r.text.includes('nope'), r.text.slice(0, 200));
  s.child.kill('SIGTERM'); const code = await Promise.race([s.exit, sleep(12000).then(() => 'still running')]); ok('SIGTERM ends with 0', code === 0, code);
  ok('input not logged', !s.log.includes('589084071224307838838') && !s.log.includes('$count'), s.log.slice(0, 300));
  const t = await start(dir); r = await run(t, 'Order', '{"id":41}'); ok('reload', r.json?.result === 42, r.text);
  ok('deleted stays deleted', (await run(t, 'order', '{}')).status === 404); t.child.kill('SIGKILL'); await t.exit;
}

async function auth() {
  const token = crypto.randomBytes(24).toString('hex'), s = await start(path.join(TMP, 'b'), [], token);
  ok('health is open', (await call(s, 'GET', '/healthz')).status === 200);
  for (const [n, h] of [['none', {}], ['wrong', {authorization: 'Bearer x'}], ['prefix', {authorization: 'Bearer ' + token.slice(0, -1)}], ['longer', {authorization: 'Bearer ' + token + 'a'}], ['scheme', {authorization: 'Basic ' + token}]])
    for (const p of ['/v1/rules', '/metrics']) { const r = await call(s, 'GET', p, undefined, {headers: h}); ok(`401 ${n} ${p}`, r.status === 401, r.status); }
  ok('right token', (await call(s, 'GET', '/v1/rules', undefined, {headers: {authorization: 'Bearer ' + token}})).status === 200);
  ok('token not logged', !s.log.includes(token)); s.child.kill('SIGKILL'); await s.exit;
  const open = await start(path.join(TMP, 'c'), [], undefined, '0.0.0.0'); ok('public address needs a token', open.code !== undefined && open.code !== 0, open.code); open.child.kill('SIGKILL');
}

async function limits() {
  const s = await start(path.join(TMP, 'd'), ['--eval-timeout', '1s', '--workers', '2', '--queue', '4', '--max-body', '2097152']);
  ok('starts with limits', s.code === undefined, s.log); if (s.code !== undefined) return;
  let r = await call(s, 'POST', '/v1/evaluate', Buffer.concat([Buffer.from('{"input":"'), Buffer.alloc(3 << 20, 97), Buffer.from('","expression":"1"}')])).catch(e => ({status: String(e)}));
  ok('413 or closed', r.status === 413 || /EPIPE|ECONNRESET/.test(r.status), r.status);
  const slow = '($f:=function($n){$n=0?0:$f($n-1)};$map([1..10000000],function($i){$f(50)}))';
  await put(s, 'slow', slow); await put(s, 'fast', 'a+1');
  const hostile = [slow, '($f:=function($n){$map([1,2],$f)};$f(1))', '($e:="$eval($e)";$eval($e))', '$match($pad("",100000,"a")&"b",/(a+)+$/)', '($f:=function($x){$f($x&$x)};$f("aaaaaaaa"))', '('.repeat(100000), '[1..10000000].[1..10000000]'];
  for (const e of hostile) { const t0 = Date.now(); r = await call(s, 'POST', '/v1/evaluate', {expression: e, input: {}}).catch(x => ({status: String(x), text: ''})); ok('hostile is a clean error ' + e.slice(0, 40), r.status === 422 || r.status === 400 || r.status === 200, r.status + r.text.slice(0, 100)); ok('hostile ends in time ' + e.slice(0, 40), Date.now() - t0 < 4000, Date.now() - t0); }
  const one = run(s, 'slow', '{}'); await sleep(50); let t0 = Date.now(); r = await run(s, 'fast', '{"a":1}'); ok('fast next to slow', r.json?.result === 2 && Date.now() - t0 < 300, Date.now() - t0); await one;
  const many = Array.from({length: 20}, () => run(s, 'slow', '{}')); await sleep(100); t0 = Date.now(); ok('health under load', (await call(s, 'GET', '/healthz')).status === 200 && Date.now() - t0 < 300, Date.now() - t0);
  const st = await Promise.all(many); ok('503 when full', st.some(x => x.status === 503 && x.headers['retry-after']), st.map(x => x.status).join()); ok('others get an answer', st.every(x => [503, 422].includes(x.status)), st.map(x => x.status).join());
  const raw = t => new Promise(res => { const c = net.connect(s.port, '127.0.0.1', () => c.write(t)); let o = ''; c.on('data', d => o += d); c.on('close', () => res(o)); c.on('error', () => res(o)); setTimeout(() => { c.destroy(); res(o); }, 800); });
  for (const t of ['\0\0\0\0\r\n\r\n', 'GET / HTTP/9.9\r\n\r\n', 'POST /v1/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: -5\r\n\r\n', 'POST /v1/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\nabcdef', 'GET /healthz HTTP/1.1\r\nHost: x\r\n' + 'A: b\r\n'.repeat(400000) + '\r\n']) await raw(t);
  ok('alive after malformed requests', (await call(s, 'GET', '/healthz')).status === 200); s.child.kill('SIGKILL'); await s.exit;
}

async function load() {
  const s = await start(path.join(TMP, 'e')); await put(s, 'm', '{"v": 1, "sum": $sum(items.(price*qty)), "id": id}');
  const agent = new http.Agent({keepAlive: true, maxSockets: 64}); let next = 0, bad = 0, lat = []; const t0 = Date.now(); let stop = false;
  const churn = (async () => { for (let v = 2; !stop; v++) { await put(s, 'm', `{"v": ${v}, "sum": $sum(items.(price*qty)), "id": id}`); await sleep(5); } })();
  await Promise.all(Array.from({length: 64}, async () => { while (next < 10000) { const i = next++; const a = performance.now(); const r = await run(s, 'm', {id: i, items: [{price: 2, qty: i}, {price: 1, qty: 1}]}, {agent}).catch(e => ({text: String(e)})); lat.push(performance.now() - a); if (r.json?.result?.id !== i || r.json.result.sum !== 2 * i + 1) { if (!bad++) console.log('first bad', r.text); } } }));
  stop = true; await churn; lat.sort((x, y) => x - y); ok('10000 right answers while the rule changes', bad === 0, bad);
  console.log(`load: ${(10000 / (Date.now() - t0) * 1000) | 0} req/s, p50 ${lat[5000].toFixed(1)} ms, p99 ${lat[9900].toFixed(1)} ms (client included)`); agent.destroy(); s.child.kill('SIGKILL'); await s.exit;
}

async function crash() {
  const dir = path.join(TMP, 'f'); const acked = new Map();
  for (let round = 0; round < 8; round++) {
    const s = await start(dir); ok('restart ' + round, s.code === undefined, s.log.slice(-300)); if (s.code !== undefined) return;
    for (const [n, v] of acked) { const r = await run(s, n, '{}'); ok('acknowledged upload survives', r.json?.result >= v, `${n} want >= ${v}: ${r.text}`); }
    let stop = false; setTimeout(() => { stop = true; s.child.kill('SIGKILL'); }, 60 + round * 37);
    await Promise.all(Array.from({length: 8}, async (_, w) => { for (let i = 1; !stop; i++) { const v = round * 100000 + i; try { const r = await put(s, 'r' + w, String(v)); if (r.status < 300) acked.set('r' + w, v); } catch { return; } } })); await s.exit;
  }
  ok('uploads were really acknowledged', acked.size === 8, acked.size);
}
for (const f of [basics, auth, limits, load, crash]) { const b = failed; try { await f(); } catch (e) { failed++; console.log('FAIL', f.name, 'threw', e.stack); } console.log(`${f.name}: ${failed === b ? 'ok' : failed - b + ' failed'}`); }
console.log(`e2e: ${passed} passed, ${failed} failed`); process.exit(failed ? 1 : 0);

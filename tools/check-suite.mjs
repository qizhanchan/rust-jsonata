// Runs the official suite (testdata/suite) through `jsonata batch`.
// Usage: check-suite.mjs bin [-v] [group ...]      known exceptions: testdata/known-diffs.json
import fs from 'node:fs';
import path from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { runLines } from './lines.mjs';
const bin = process.argv[2], rest = process.argv.slice(3);
const verbose = rest.includes('-v'), only = rest.filter((a) => a !== '-v');
const root = 'testdata/suite', rd = (p) => fs.readFileSync(p, 'utf8');
const data = Object.fromEntries(fs.readdirSync(`${root}/datasets`).map((f) => [f.replace('.json', ''), JSON.parse(rd(`${root}/datasets/${f}`))]));
const known = JSON.parse(rd('testdata/known-diffs.json'));
const cases = [];
for (const g of fs.readdirSync(`${root}/groups`).sort()) {
	if (g.endsWith('.json') || (only.length && !only.includes(g))) continue;
	for (const f of fs.readdirSync(`${root}/groups/${g}`).sort()) {
		if (!f.endsWith('.json')) continue;
		[].concat(JSON.parse(rd(`${root}/groups/${g}/${f}`))).forEach((t, n) => {
			if (t['expr-file']) t.expr = rd(path.join(root, 'groups', g, t['expr-file']));
			const req = { expr: t.expr, bindings: t.bindings ?? {} };
			if ('data' in t) req.data = t.data;
			else if (t.dataset != null && t.dataset in data) req.data = data[t.dataset];
			if (t.depth) req.depth = t.depth;
			if (t.timelimit) req.timelimit = t.timelimit;
			cases.push({ g, id: `${g}/${f.replace('.json', '')}#${n}`, t, req });
		});
	}
}
const got = await runLines(bin, ['batch'], cases.map((c) => c.req));
const by = {};
let bad = 0, skipped = 0;
const shown = {};
cases.forEach(({ g, id, t }, i) => {
	const r = got.get(i), s = (by[g] ??= [0, 0]);
	// the suite's U1001 comes from its own JavaScript hook; the engine's guardrails say D1011 (stack) / D1012 (time)
	const guard = t.code === 'U1001' && ['D1011', 'D1012'].includes(r.error?.code);
	const code = guard ? 'U1001' : r.error?.code, wantCode = t.code ?? t.error?.code;
	let why = null;
	if (r.crash) why = 'CRASH ' + r.crash;
	else if ('undefinedResult' in t) { if (!r.undefined) why = `want undefined, got ${r.text.slice(0, 200)}`; }
	else if ('result' in t) { if (r.undefined || r.error || !isDeepStrictEqual(r.result, t.result)) why = `want ${JSON.stringify(t.result).slice(0, 200)}, got ${r.text.slice(0, 300)}`; }
	else if (wantCode !== code) why = `want error ${wantCode}, got ${r.text.slice(0, 200)}`;
	else if (t.error) { for (const k in t.error) if (k !== 'message' && !isDeepStrictEqual(t.error[k], r.error[k])) why = `error.${k}: want ${JSON.stringify(t.error[k])}, got ${JSON.stringify(r.error[k])}`; }
	else if ('token' in t && t.token !== r.error.token) why = `token: want ${t.token}, got ${r.error.token}`;
	s[1]++;
	if (!why) { s[0]++; return; }
	if (known[id]) { skipped++; return; }
	bad++;
	if (verbose || (shown[g] = (shown[g] ?? 0) + 1) <= 3) console.log(`FAIL ${id} ${JSON.stringify(t.expr).slice(0, 160)}\n     ${why}`);
});
for (const g in by) if (by[g][0] < by[g][1]) console.log(`${g}: ${by[g][0]}/${by[g][1]}`);
console.log(`suite: ${cases.length - bad - skipped}/${cases.length} passed, ${bad} failed, ${skipped} known differences`);
process.exit(bad ? 1 : 0);

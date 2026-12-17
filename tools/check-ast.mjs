// Compares `jsonata ast` with testdata/ast.jsonl.
import fs from 'node:fs';
import { isDeepStrictEqual } from 'node:util';
import { runLines } from './lines.mjs';
const bin = process.argv[2], verbose = process.argv.includes('-v');
const want = fs.readFileSync('testdata/ast.jsonl', 'utf8').trim().split('\n').map((l) => JSON.parse(l));
const got = await runLines(bin, ['ast'], want.map((w) => ({ expr: w.expr })));
function diff(a, b, p = '$') {
	if (isDeepStrictEqual(a, b)) return null;
	if (a && b && typeof a === 'object' && typeof b === 'object' && Array.isArray(a) === Array.isArray(b)) {
		for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) { const d = diff(a[k], b[k], `${p}.${k}`); if (d) return d; }
	}
	return `${p}: want ${JSON.stringify(a)?.slice(0, 200)} got ${JSON.stringify(b)?.slice(0, 200)}`;
}
let bad = 0;
want.forEach((w, i) => {
	const g = got.get(i);
	let why;
	if (g.crash) why = 'CRASH ' + g.crash;
	else if (w.ast) why = g.ast === undefined ? `want ast, got ${g.code} at ${g.position}` : diff(w.ast, g.ast);
	else why = diff({ code: w.code, position: w.position, token: w.token }, { code: g.code, position: g.position, token: g.token });
	if (why && ++bad <= (verbose ? 1e9 : 25)) console.log(`FAIL ${JSON.stringify(w.expr).slice(0, 160)}\n     ${why}`);
});
console.log(`ast: ${want.length - bad}/${want.length} passed`);
process.exit(bad ? 1 : 0);

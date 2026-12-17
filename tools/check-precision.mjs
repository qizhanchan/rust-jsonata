// Runs testdata/precision.jsonl through `jsonata eval EXPR` (input JSON on
// stdin, compact result on stdout) and compares the text.
import fs from 'node:fs';
import { spawnSync } from 'node:child_process';
const bin = process.argv[2];
const cases = fs.readFileSync('testdata/precision.jsonl', 'utf8').trim().split('\n').map((l) => JSON.parse(l));
let bad = 0;
for (const c of cases) {
	const r = spawnSync(bin, ['eval', c.expr], { input: c.data, encoding: 'utf8', timeout: 10000 });
	const got = r.stdout?.trim();
	if (got !== c.want || r.status !== 0) { bad++; console.log(`FAIL ${c.expr}  with ${c.data}\n     want ${c.want}\n     got  ${got} ${r.stderr?.trim().slice(0, 200)}`); }
}
console.log(`precision: ${cases.length - bad}/${cases.length} passed`);
process.exit(bad ? 1 : 0);

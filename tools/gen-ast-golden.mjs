// Writes testdata/ast.jsonl: one line per distinct expression of the official
// suite, {"expr":..., "ast":...} or {"expr":..., "code":..., "position":...}.
// Usage: node tools/gen-ast-golden.mjs third_party/jsonata-js testdata
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
const require = createRequire(import.meta.url);
const [, , ref, out] = process.argv;
const jsonata = require(path.resolve(ref, 'src/jsonata.js'));
const groups = path.join(ref, 'test/test-suite/groups');

// Keeps only what evaluation needs; tokens' leftovers (id, lbp, nud, led) go.
const KEEP = ['type', 'value', 'position', 'name', 'steps', 'stages', 'predicate', 'group', 'keepSingletonArray',
	'keepArray', 'consarray', 'focus', 'index', 'tuple', 'expr', 'lhs', 'rhs', 'expression', 'expressions',
	'arguments', 'procedure', 'body', 'thunk', 'condition', 'then', 'else', 'terms', 'descending', 'pattern',
	'update', 'delete', 'slot', 'parts', 'signature', 'label', 'level', 'nextFunction'];
function clean(v) {
	if (v instanceof RegExp) return { regex: v.source, flags: v.flags };
	if (Array.isArray(v)) return v.map(clean);
	if (v && typeof v === 'object') {
		if (typeof v.definition === 'string') return v.definition;
		const o = {};
		for (const k of KEEP) if (v[k] !== undefined && typeof v[k] !== 'function') o[k] = clean(v[k]);
		return o;
	}
	return v;
}
const seen = new Set();
const lines = [];
for (const d of fs.readdirSync(groups).sort())
	for (const f of fs.readdirSync(path.join(groups, d)).sort()) {
		if (!f.endsWith('.json')) continue;
		for (const t of [].concat(JSON.parse(fs.readFileSync(path.join(groups, d, f), 'utf8')))) {
			const expr = t['expr-file'] ? fs.readFileSync(path.join(groups, d, t['expr-file']), 'utf8') : t.expr;
			if (seen.has(expr)) continue;
			seen.add(expr);
			try {
				lines.push(JSON.stringify({ expr, ast: clean(jsonata(expr).ast()) }));
			} catch (e) {
				lines.push(JSON.stringify({ expr, code: e.code, position: e.position, token: e.token }));
			}
		}
	}
fs.writeFileSync(path.join(out, 'ast.jsonl'), lines.join('\n') + '\n');
console.log(lines.length, 'expressions');

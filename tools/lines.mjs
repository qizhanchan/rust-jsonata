// Runs a line-protocol subcommand of bin/jsonata over many requests. A crash
// or a hang is charged to the request being answered; the rest go to a new process.
import { spawn } from 'node:child_process';
import readline from 'node:readline';

export async function runLines(bin, args, reqs, timeoutMs = 20000) {
	const out = new Map();
	let i = 0;
	while (i < reqs.length) {
		const child = spawn(bin, args, { stdio: ['pipe', 'pipe', 'pipe'] });
		let stderr = '';
		child.stderr.on('data', (d) => { stderr = (stderr + d).slice(-2000); });
		child.stdin.on('error', () => {});
		const it = readline.createInterface({ input: child.stdout })[Symbol.asyncIterator]();
		for (; i < reqs.length; i++) {
			child.stdin.write(JSON.stringify(reqs[i].raw ? { id: i } : { ...reqs[i], id: i }) + '\n');
			let timer;
			const late = new Promise((r) => { timer = setTimeout(() => r({ hang: true }), timeoutMs); });
			const got = await Promise.race([it.next(), late]);
			clearTimeout(timer);
			if (got.hang || got.done) {
				child.kill('SIGKILL');
				await new Promise((r) => (child.exitCode !== null || child.signalCode ? r() : child.once('close', r)));
				out.set(i, { crash: got.hang ? 'no answer in time' : stderr.trim().slice(-400) || 'exited' });
				i++;
				break;
			}
			try {
				const v = JSON.parse(got.value);
				out.set(i, v.id === i ? { ...v, text: got.value } : { crash: `answer for id ${v.id}, want ${i}` });
			} catch {
				out.set(i, { crash: 'not JSON: ' + got.value.slice(0, 200) });
			}
		}
		child.stdin.end();
		child.kill();
	}
	return out;
}

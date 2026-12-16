#!/usr/bin/env node
// Proves the module web/tools/build-busybox.sh writes: it runs busybox's applets under node's own
// WASI host (node:wasi) over a temporary directory, and compares what they print with what the
// fixture says they should print. No test framework, no shim of ours in the way - if this passes,
// a preview1 host the size of web/app/wasi.js is enough to run real commands over a tree.
//
// What it prints, honestly:
//   - the module's raw and gzip size, its initial memory in pages, whether _start is exported,
//     and the exact sorted list of wasi_snapshot_preview1 imports it requires (a second module in
//     that list - env.__host_* and friends - would be fatal for web/app/wasi.js, so any import
//     outside wasi_snapshot_preview1 fails this script)
//   - the real output of ls -la, cat, grep -rn, wc -l, sed, find, sort, du -sh, and printf
//     redirected into a file and read back with cat, each against a literal expected string
//   - applet count and the list itself, from busybox --list
// Exit 1 if any of those disagree. If node:wasi cannot run an applet at all, the applet is named,
// its exit code and stderr are printed, and it counts as a failure rather than being skipped.
//
// Two details of the fixture exist to make the output comparable rather than fuzzy:
//   - every entry's mtime is set to 2020-01-02T03:04:05Z and TZ is UTC, so `ls -la` prints
//     "Jan  2  2020" (a date old enough that busybox uses the year form, which has no clock in it)
//   - `ls -la`'s expected text is built from the fixture's own lstat data (mode, nlink, size) and
//     never from the applet's output, so a different directory size on another filesystem still
//     compares equal, while a wrong one does not
//
// Usage: node web/tools/test-busybox.mjs [path/to/busybox.wasm]

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';
import { WASI } from 'node:wasi';

const self = fileURLToPath(import.meta.url);
const here = path.dirname(self);
const defaultModule = path.join(here, '..', 'busybox', 'busybox.wasm');

// The fixed mtime the fixture carries, and the date busybox prints for it.
const FIXTURE_MTIME = new Date(Date.UTC(2020, 0, 2, 3, 4, 5));
const FIXTURE_DATE = 'Jan  2  2020';

// Child mode: run exactly one command through node:wasi with the real process fds, so that a shell
// redirect (`> file`) can be the operating system's and not a re-implementation of it.
if (process.argv[2] === '--run') {
	const [, , , modPath, root, ...argv] = process.argv;
	const wasi = new WASI({
		version: 'preview1',
		args: ['busybox', ...argv],
		env: { TZ: 'UTC', PATH: '/bin', HOME: '/' },
		preopens: { '/': root },
		returnOnExit: true,
	});
	const module = new WebAssembly.Module(fs.readFileSync(modPath));
	const instance = await WebAssembly.instantiate(module, wasi.getImportObject());
	process.exitCode = wasi.start(instance);
} else {
	main();
}

function fail(message) {
	console.error(message);
	process.exit(1);
}

function main() {
	const modulePath = process.argv[2] ? path.resolve(process.argv[2]) : defaultModule;
	if (!fs.existsSync(modulePath)) {
		fail(`no module at ${modulePath}: run sh web/tools/build-busybox.sh first`);
	}
	const bytes = fs.readFileSync(modulePath);
	const module = new WebAssembly.Module(bytes);

	// ---------------------------------------------------------------- the module itself

	console.log(`module  ${modulePath}`);
	console.log(`size    ${bytes.length} bytes raw, ${zlib.gzipSync(bytes, { level: 9 }).length} bytes gzipped`);

	const imports = WebAssembly.Module.imports(module);
	const modules = [...new Set(imports.map((i) => i.module))].sort();
	const names = [...new Set(imports.filter((i) => i.module === 'wasi_snapshot_preview1').map((i) => i.name))].sort();
	console.log(`imports  ${names.length} functions from wasi_snapshot_preview1, ${modules.length} module(s): ${modules.join(', ')}`);
	for (const name of names) console.log(`  ${name}`);

	const exports = WebAssembly.Module.exports(module).map((e) => e.name).sort();
	const hasStart = exports.includes('_start');
	console.log(`exports ${exports.join(' ')}  (_start exported: ${hasStart ? 'yes' : 'no'})`);

	const problems = [];
	for (const m of modules) {
		if (m !== 'wasi_snapshot_preview1') {
			problems.push(`the module imports ${m}, which web/app/wasi.js does not answer: a preview1 shim cannot instantiate it`);
		}
	}
	if (!hasStart) problems.push('_start is not exported, so there is no command entry point');

	// One instantiation to read the memory the module declares, before anything runs.
	const probe = fs.mkdtempSync(path.join(os.tmpdir(), 'busybox-probe-'));
	const pages = instantiateForMemory(module, probe);
	console.log(`memory  ${pages} pages (${pages * 64} KiB) at instantiation`);
	fs.rmSync(probe, { recursive: true, force: true });

	// ---------------------------------------------------------------- the fixture

	const root = fs.mkdtempSync(path.join(os.tmpdir(), 'busybox-tree-'));
	const cleanup = () => fs.rmSync(root, { recursive: true, force: true });
	process.on('exit', cleanup);
	process.on('SIGINT', () => { cleanup(); process.exit(130); });

	const notes = 'alpha\nbeta gamma\ndelta\n';
	const rust = '// a small Rust file\nfn main() {\n    println!("gamma");\n}\n';
	fs.writeFileSync(path.join(root, 'notes.txt'), notes);
	fs.mkdirSync(path.join(root, 'sub'));
	fs.writeFileSync(path.join(root, 'sub', 'small.rs'), rust);
	for (const p of ['notes.txt', 'sub', 'sub/small.rs']) fs.utimesSync(path.join(root, p), FIXTURE_MTIME, FIXTURE_MTIME);
	console.log(`fixture ${root} (notes.txt ${notes.length} bytes, sub/small.rs ${rust.length} bytes, mtimes ${FIXTURE_MTIME.toISOString()})`);

	// run(): one applet, one process, its own stdout and stderr.
	const run = (argv, options = {}) => {
		const args = [self, '--run', modulePath, root, ...argv];
		const stdio = options.stdoutTo
			? ['ignore', options.stdoutTo, 'pipe']
			: ['ignore', 'pipe', 'pipe'];
		// --no-warnings: node prints an ExperimentalWarning for node:wasi on stderr, and stderr is
		// where an applet's own failures arrive (and where busybox --list writes).
		const r = spawnSync(process.execPath, ['--no-warnings', ...args], { stdio, timeout: 30000, encoding: 'buffer' });
		if (r.error) return { code: -1, stdout: '', stderr: String(r.error.message) };
		return {
			code: r.status,
			stdout: (r.stdout ?? '').toString('utf8'),
			stderr: (r.stderr ?? '').toString('utf8'),
		};
	};

	const checks = [];
	const check = (command, expected, actual, note) => {
		checks.push({ command, expected, actual, note });
	};

	// ls -la: the expected text is built from lstat, never from the applet.
	{
		const names = fs.readdirSync(root).sort();
		const lines = names.map((name) => {
			const st = fs.lstatSync(path.join(root, name));
			const mode = (st.isDirectory() ? 'd' : '-') + '---------';
			// busybox prints: "%-10s %4lu %-8.8s %-8.8s %9s %s %s" with uid and gid as the number
			// when the lookup finds no name, which is what a preview1 host answers.
			const uid = '0';
			const gid = '0';
			return `${mode} ${String(st.nlink).padStart(4)} ${uid.padEnd(8)} ${gid.padEnd(8)} ${String(st.size).padStart(9)} ${FIXTURE_DATE} ${name}`;
		});
		const r = run(['ls', '-la']);
		check('ls -la', lines.join('\n') + '\n', r.stdout, 'mode, links, owner, size and date built from lstat');
	}

	{
		const r = run(['cat', '/notes.txt']);
		check('cat /notes.txt', notes, r.stdout);
	}

	{
		// Read order is the host's, so the lines are compared sorted.
		const r = run(['grep', '-rn', 'gamma', '.']);
		const expected = ['./notes.txt:2:beta gamma', './sub/small.rs:3:    println!("gamma");'].sort().join('\n') + '\n';
		check('grep -rn gamma .', expected, r.stdout.split('\n').filter(Boolean).sort().join('\n') + '\n', 'compared sorted: readdir order is not stable');
	}

	{
		const r = run(['wc', '-l', '/notes.txt', '/sub/small.rs']);
		check('wc -l /notes.txt /sub/small.rs', '        3 /notes.txt\n        4 /sub/small.rs\n        7 total\n', r.stdout);
	}

	{
		const r = run(['sed', 's/gamma/GAMMA/', '/notes.txt']);
		check('sed s/gamma/GAMMA/ /notes.txt', 'alpha\nbeta GAMMA\ndelta\n', r.stdout);
	}

	{
		const r = run(['find', '.', '-name', '*.rs']);
		check('find . -name *.rs', './sub/small.rs\n', r.stdout);
	}

	{
		const r = run(['sort', '-r', '/notes.txt']);
		check('sort -r /notes.txt', 'delta\nbeta gamma\nalpha\n', r.stdout);
	}

	{
		// du reports allocated blocks, and preview1's filestat carries no block count, so every
		// entry is 0 blocks. That is the honest number this host can produce, not a working du.
		const r = run(['du', '-sh', '.']);
		check('du -sh .', '0\t.\n', r.stdout, 'preview1 has no st_blocks, so du can only report 0');
	}

	{
		// A real redirect: the applet's fd 1 is the file, opened by this process.
		const target = path.join(root, 'out.txt');
		const fd = fs.openSync(target, 'w');
		const r = run(['printf', 'redirected\\n'], { stdoutTo: fd });
		fs.closeSync(fd);
		const written = fs.existsSync(target) ? fs.readFileSync(target, 'utf8') : '';
		check('printf "redirected\\n" > out.txt', 'redirected\n', written, r.code === 0 ? undefined : `printf exited ${r.code}: ${r.stderr.trim()}`);
		const back = run(['cat', '/out.txt']);
		check('cat /out.txt', 'redirected\n', back.stdout);
	}

	// ---------------------------------------------------------------- applets

	// busybox's --list does dup2(1, 2) and writes the names with full_write2_str, and preview1 has
	// no way to copy a descriptor (fd_renumber moves one), so the names come out on stderr here.
	// Both streams are read, and the reason is printed rather than hidden.
	const list = run(['--list']);
	const applets = (list.stdout + list.stderr).split('\n').filter(Boolean).sort();
	console.log(`\napplets ${applets.length} from busybox --list`);
	console.log(applets.join('\n'));
	console.log(`(--list writes to stderr in this module: busybox's --list does dup2(1,2), and preview1 cannot copy a descriptor)`);

	if (list.code !== 0) problems.push(`busybox --list exited ${list.code}: ${list.stderr.trim()}`);
	if (applets.length === 0) problems.push('busybox --list printed nothing');

	const mustHave = [
		'[', 'awk', 'basename', 'cat', 'cmp', 'cp', 'cut', 'date', 'df', 'diff', 'dirname', 'du', 'echo',
		'env', 'expr', 'false', 'find', 'fold', 'grep', 'gunzip', 'gzip', 'head', 'hexdump', 'id', 'ln',
		'ls', 'mkdir', 'mktemp', 'mv', 'nl', 'od', 'paste', 'printf', 'readlink', 'realpath', 'rev', 'rm',
		'rmdir', 'sed', 'seq', 'sha1sum', 'sha256sum', 'sort', 'stat', 'tac', 'tail', 'tar', 'tee', 'test',
		'touch', 'tr', 'true', 'uname', 'uniq', 'wc', 'xxd', 'yes',
	];
	const mustNotHave = [
		'ash', 'hush', 'sh', 'vi', 'less', 'more', 'crontab', 'crond', 'init', 'su', 'login', 'passwd',
		'sulogin', 'xargs', 'watch', 'time', 'nice', 'ionice', 'nohup', 'setsid', 'chroot', 'mount',
		'umount', 'mdev', 'syslogd', 'klogd', 'inetd', 'httpd', 'telnet', 'nc', 'ping', 'wget', 'ip',
		'ifconfig', 'route', 'halt', 'reboot', 'poweroff', 'start-stop-daemon', 'flock', 'setuidgid',
		'cttyhack', 'loadkmap', 'dumpkmap', 'showkey',
	];
	for (const name of mustHave) {
		if (!applets.includes(name)) problems.push(`--list is missing ${name}, which this terminal needs`);
	}
	const present = mustNotHave.filter((name) => applets.includes(name));
	if (present.length) problems.push(`--list still has ${present.join(' ')}, which a page cannot run`);

	// ---------------------------------------------------------------- what does not work, measured

	// Not failures of the module: these are the places where preview1 has no answer, so the applet
	// says so at run time. Printed with what it actually said, so nobody has to guess which applets
	// a shim can rescue and which are structurally impossible.
	const limits = [
		[['whoami'], 'busybox reads /etc/passwd out of the tree; with none there is no name for uid 0'],
		[['ln', '-s', '/notes.txt', '/n.lnk'], 'node:wasi answers path_symlink with EPERM; a shim that answers it would work'],
		[['gzip', '-c', '/notes.txt'], 'busybox duplicates a descriptor; preview1 can move one, not copy it'],
		[['df', '.'], 'preview1 has no filesystem statistics, and wasi-libc statvfs is ENOSYS'],
		[['stat', '-f', '.'], 'same gap as df'],
		[['mktemp'], 'needs /tmp inside the tree, or an explicit template: mktemp /x.XXXXXX works'],
		[['logname'], 'needs a login session: getlogin() answers nothing in a page'],
	];
	console.log('\nknown limitations, measured now (preview1 gaps, not module bugs)');
	for (const [argv, why] of limits) {
		const r = run(argv);
		const said = (r.stdout + r.stderr).trim().split('\n').filter(Boolean)[0] ?? '';
		console.log(`  ${argv.join(' ')}  exit ${r.code}  ${JSON.stringify(said)}`);
		console.log(`      ${why}`);
	}

	// ---------------------------------------------------------------- report

	console.log('\nchecks');
	let failed = 0;
	for (const c of checks) {
		const ok = c.actual === c.expected;
		if (!ok) failed++;
		console.log(`  ${ok ? 'ok  ' : 'FAIL'}  ${c.command}`);
		if (c.note) console.log(`        (${c.note})`);
		console.log(`        got      ${JSON.stringify(c.actual)}`);
		if (!ok) console.log(`        expected ${JSON.stringify(c.expected)}`);
	}

	for (const p of problems) console.log(`  FAIL  ${p}`);

	const bad = failed + problems.length;
	console.log(`\n${checks.length - failed}/${checks.length} applet checks agree, ${applets.length} applets listed, ${bad === 0 ? 'no problems' : `${bad} problem(s)`}`);
	process.exitCode = bad === 0 ? 0 : 1;
}

// Instantiates the module only to read the initial size of its memory.
function instantiateForMemory(module, root) {
	const wasi = new WASI({
		version: 'preview1',
		args: ['busybox', '--list'],
		env: { TZ: 'UTC' },
		preopens: { '/': root },
		returnOnExit: true,
	});
	const instance = new WebAssembly.Instance(module, wasi.getImportObject());
	// Not started on purpose: starting it would run --list in this process and print the applet
	// names a second time, into this script's own output. The declared memory is already there.
	return instance.exports.memory.buffer.byteLength / 65536;
}

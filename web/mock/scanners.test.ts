import { describe, expect, it } from 'vitest';
import type { Me } from '../src/lib/api.ts';
import { MockScanners, normalizeHost } from './scanners.ts';
import { MockError } from './store.ts';

const me = (name: string, role: 'admin' | 'member', scope = role === 'admin' ? 'admin' : 'write') =>
	({
		csrf: 'c',
		name,
		role,
		scope,
		via: 'session',
		areas: [],
		users: true,
		password: true,
		passkeys: [],
	}) as Me;

describe('MockScanners', () => {
	it('lists the scanners and the host that did not answer', () => {
		const mock = new MockScanners();
		const found = mock.list();
		expect(found.scanners.map((s) => s.model)).toEqual([
			'PIXMA MG3600 Series',
			'fi-7160',
			'MFC-L2750DW',
		]);
		expect(found.failed.map((f) => f.host)).toEqual(['den.lan:6566']);
		expect(() => mock.list(me('kim', 'member', 'read'))).toThrow('write scope');
	});

	it('answers the options of a listed device only', () => {
		const mock = new MockScanners();
		const fi = mock.options('192.168.1.40:6566', 'fujitsu:fi-7160:1129');
		expect(fi.sources).toContain('ADF Duplex');
		expect(() => mock.options('evil.lan:6566', 'x')).toThrow(MockError);
		expect(() => mock.options('office.lan:6566', 'fujitsu:fi-7160:1129')).toThrow('no such device');
		expect(() => mock.options('den.lan:6566', 'x')).toThrow('did not answer');
	});

	it('normalizes the hosts and keeps them for admins', () => {
		const mock = new MockScanners();
		expect(normalizeHost(' scanner.lan ')).toBe('scanner.lan:6566');
		expect(normalizeHost('[fd00::2]:7000')).toBe('[fd00::2]:7000');
		expect(() => normalizeHost('a b')).toThrow('not a host');
		expect(() => normalizeHost('a:70000')).toThrow('not a host');
		expect(mock.putHosts({ hosts: ['a.lan', '', 'a.lan:6566', '10.0.0.2:16566'] })).toEqual({
			hosts: ['a.lan:6566', '10.0.0.2:16566'],
		});
		expect(mock.list().failed.map((f) => f.error)).toEqual([
			'connection refused',
			'connection refused',
		]);
		expect(() => mock.getHosts(me('kim', 'member'))).toThrow('admins only');
		expect(() => mock.putHosts({ hosts: ['a'] }, me('kim', 'member'))).toThrow('admins only');
		expect(mock.getHosts(me('alex', 'admin')).hosts).toHaveLength(2);
	});

	it('collects pages for its creator and finishes them into one file', async () => {
		const mock = new MockScanners();
		const alex = me('alex', 'member');
		const session = mock.start(alex);
		expect(() => mock.get(session.id, me('sam', 'member'))).toThrow('no such scan');
		const host = '192.168.1.40:6566';
		const device = 'fujitsu:fi-7160:1129';
		const one = await mock.scan(session.id, { host, device, resolution: 250, mode: 'gray' }, alex);
		expect(one.pages).toEqual([{ number: 1, width: 1654, height: 2338, dpi: 200 }]);
		await expect(mock.scan(session.id, { host, device, source: 'Flatbed' }, alex)).rejects.toThrow(
			'no source',
		);
		const two = await mock.scan(session.id, { host, device, mode: 'lineart' }, alex);
		expect(two.pages.map((p) => p.number)).toEqual([1, 2]);
		expect(two.bytes).toBeGreaterThan(one.bytes);
		expect(mock.seed(session.id, 2, alex)).not.toBe(mock.seed(session.id, 1, alex));
		const done = mock.finish(session.id, alex, new Date(Date.UTC(2026, 10, 30, 9, 5, 7)));
		expect(done).toEqual({ file: 'inbox/Scan 2026-11-30 090507.pdf', pages: 2 });
		expect(() => mock.get(session.id, alex)).toThrow(MockError);
	});

	it('scans one page at a time and refuses to finish an empty scan', async () => {
		const mock = new MockScanners(5);
		const session = mock.start();
		const page = { host: 'office.lan:6566', device: 'pixma:04A91912_4E3F21' };
		const first = mock.scan(session.id, page);
		await expect(mock.scan(session.id, page)).rejects.toThrow('already being scanned');
		await first;
		const empty = mock.start();
		expect(() => mock.finish(empty.id)).toThrow('no page');
		expect(mock.discard(empty.id)).toEqual({ id: empty.id, discarded: true });
		expect(() => mock.discard(empty.id)).toThrow(MockError);
	});
});

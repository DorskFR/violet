import type {
	Discovery,
	Me,
	ScanCapabilities,
	ScanFinished,
	ScanMode,
	Scanner,
	ScanRequest,
	ScanSession,
} from '../src/lib/api.ts';
import { MockError } from './store.ts';

const MAX_PAGES = 100;
const MAX_BYTES = 256 * 1024 * 1024;
const MAX_OPEN = 4;
const HOST = /^(\[[0-9a-fA-F:.]+\]|[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?)(:(\d{1,5}))?$/;

const DEVICES: Record<string, Scanner[]> = {
	'office.lan:6566': [
		{
			host: 'office.lan:6566',
			device: 'pixma:04A91912_4E3F21',
			vendor: 'Canon',
			model: 'PIXMA MG3600 Series',
			type: 'multi-function peripheral',
		},
	],
	'192.168.1.40:6566': [
		{
			host: '192.168.1.40:6566',
			device: 'fujitsu:fi-7160:1129',
			vendor: 'FUJITSU',
			model: 'fi-7160',
			type: 'sheetfed scanner',
		},
		{
			host: '192.168.1.40:6566',
			device: 'escl:http://192.168.1.40:80',
			vendor: 'Brother',
			model: 'MFC-L2750DW',
			type: 'flatbed scanner',
		},
	],
};

const OPTIONS: Record<string, ScanCapabilities> = {
	'pixma:04A91912_4E3F21': {
		resolutions: [75, 150, 300, 600],
		resolution: 300,
		modes: ['color', 'gray', 'lineart'],
		sources: [],
	},
	'fujitsu:fi-7160:1129': {
		resolutions: [150, 200, 300, 400, 600],
		resolution: 300,
		modes: ['color', 'gray', 'lineart'],
		sources: ['ADF Front', 'ADF Back', 'ADF Duplex'],
	},
	'escl:http://192.168.1.40:80': {
		resolutions: [100, 200, 300],
		resolution: 300,
		modes: ['color', 'gray'],
		sources: ['Flatbed', 'Automatic Document Feeder'],
	},
};

const ASLEEP = 'den.lan:6566';

type Session = ScanSession & { owner: string | null; seeds: number[] };

export function normalizeHost(raw: string): string {
	const value = raw.trim();
	const m = HOST.exec(value);
	const port = m?.[4] === undefined ? 6566 : Number(m[4]);
	if (!m || port < 1 || port > 65535) throw new MockError(400, `not a host: ${value}`);
	return `${m[1]}:${port}`;
}

function sizeOf(width: number, height: number, mode: ScanMode): number {
	const pixels = width * height;
	return mode === 'lineart'
		? Math.ceil(pixels / 8)
		: Math.round(pixels / (mode === 'gray' ? 12 : 6));
}

export class MockScanners {
	private hosts: string[] = [];
	private sessions = new Map<string, Session>();
	private next = 1;

	constructor(private readonly delay = 0) {
		this.reset();
	}

	reset() {
		this.hosts = ['office.lan:6566', '192.168.1.40:6566', ASLEEP];
		this.sessions.clear();
	}

	private admin(me?: Me) {
		if (me && (me.role !== 'admin' || me.scope !== 'admin')) {
			throw new MockError(403, 'admins only');
		}
	}

	private writer(me?: Me) {
		if (me && me.scope === 'read') throw new MockError(403, 'this needs the write scope');
	}

	private device(host: unknown, device: unknown): Scanner {
		if (typeof host !== 'string' || !this.hosts.includes(host)) {
			throw new MockError(404, 'no such scanner host');
		}
		if (host === ASLEEP) throw new MockError(502, `${host} did not answer`);
		const found = (DEVICES[host] ?? []).find((d) => d.device === device);
		if (!found) throw new MockError(404, 'no such device on this host');
		return found;
	}

	private session(id: string, me?: Me): Session {
		const found = this.sessions.get(id);
		if (!found || found.owner !== (me?.name ?? null)) throw new MockError(404, 'no such scan');
		return found;
	}

	private view(session: Session): ScanSession {
		const { owner: _owner, seeds: _seeds, ...out } = session;
		return structuredClone(out);
	}

	list(me?: Me): Discovery {
		this.writer(me);
		const out: Discovery = { scanners: [], failed: [] };
		for (const host of this.hosts) {
			if (host === ASLEEP) out.failed.push({ host, error: 'connection timed out after 3s' });
			else if (DEVICES[host]) out.scanners.push(...structuredClone(DEVICES[host]));
			else out.failed.push({ host, error: 'connection refused' });
		}
		return out;
	}

	options(host: string | null, device: string | null, me?: Me): ScanCapabilities {
		this.writer(me);
		const found = this.device(host, device);
		return structuredClone(OPTIONS[found.device] as ScanCapabilities);
	}

	getHosts(me?: Me): { hosts: string[] } {
		this.admin(me);
		return { hosts: [...this.hosts] };
	}

	putHosts(body: unknown, me?: Me): { hosts: string[] } {
		this.admin(me);
		const list = (body as { hosts?: unknown } | null)?.hosts;
		if (!Array.isArray(list) || list.some((h) => typeof h !== 'string')) {
			throw new MockError(400, 'hosts must be a list of strings');
		}
		const out: string[] = [];
		for (const raw of list as string[]) {
			if (!raw.trim()) continue;
			const host = normalizeHost(raw);
			if (!out.includes(host)) out.push(host);
		}
		if (out.length > 32) throw new MockError(400, 'at most 32 scanner hosts');
		this.hosts = out;
		return { hosts: [...out] };
	}

	start(me?: Me): ScanSession {
		this.writer(me);
		if (this.sessions.size >= MAX_OPEN) throw new MockError(409, 'too many scans are open');
		const session: Session = {
			id: `scan-${this.next++}`,
			pages: [],
			bytes: 0,
			scanning: false,
			max_pages: MAX_PAGES,
			max_bytes: MAX_BYTES,
			owner: me?.name ?? null,
			seeds: [],
		};
		this.sessions.set(session.id, session);
		return this.view(session);
	}

	get(id: string, me?: Me): ScanSession {
		return this.view(this.session(id, me));
	}

	seed(id: string, page: number, me?: Me): number {
		const session = this.session(id, me);
		const seed = session.seeds[page - 1];
		if (seed === undefined) throw new MockError(404, 'no such page');
		return seed;
	}

	async scan(id: string, body: Partial<ScanRequest>, me?: Me): Promise<ScanSession> {
		const session = this.session(id, me);
		const device = this.device(body.host, body.device);
		const caps = OPTIONS[device.device] as ScanCapabilities;
		if (session.scanning) throw new MockError(409, 'a page is already being scanned');
		if (session.pages.length >= MAX_PAGES) throw new MockError(409, 'this scan is full');
		if (body.mode !== undefined && !caps.modes.includes(body.mode)) {
			throw new MockError(400, `the scanner has no mode ${body.mode}`);
		}
		if (body.source !== undefined && !caps.sources.includes(body.source)) {
			throw new MockError(400, `the scanner has no source ${body.source}`);
		}
		const wanted = body.resolution ?? caps.resolution ?? 300;
		const dpi = caps.resolutions.reduce((a, b) =>
			Math.abs(b - wanted) < Math.abs(a - wanted) ? b : a,
		);
		const mode = body.mode ?? caps.modes[0] ?? 'color';
		const width = Math.round(8.27 * dpi);
		const height = Math.round(11.69 * dpi);
		session.scanning = true;
		try {
			if (this.delay > 0) await new Promise((done) => setTimeout(done, this.delay));
			if (!this.sessions.has(id)) throw new MockError(404, 'no such scan');
			const bytes = sizeOf(width, height, mode);
			if (session.bytes + bytes > MAX_BYTES) throw new MockError(409, 'this scan is full');
			session.pages.push({ number: session.pages.length + 1, width, height, dpi });
			session.seeds.push(this.next * 7919 + session.pages.length * 104729);
			session.bytes += bytes;
		} finally {
			session.scanning = false;
		}
		return this.view(session);
	}

	finish(id: string, me?: Me, now = new Date()): ScanFinished {
		const session = this.session(id, me);
		if (session.scanning) throw new MockError(409, 'a page is being scanned');
		if (session.pages.length === 0) throw new MockError(400, 'the scan has no page');
		this.sessions.delete(id);
		const stamp = now.toISOString().slice(0, 19).replace('T', ' ').replace(/:/g, '');
		return { file: `inbox/Scan ${stamp}.pdf`, pages: session.pages.length };
	}

	discard(id: string, me?: Me): { id: string; discarded: boolean } {
		this.session(id, me);
		this.sessions.delete(id);
		return { id, discarded: true };
	}
}

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, type ScanCapabilities, type Scanner, type ScanSession } from './api';
import {
	chooseSettings,
	forgetOpenScan,
	hostLabel,
	keepOpenScan,
	MODE_LABEL,
	openScan,
	parseHosts,
	readSettings,
	scannerKey,
	scannerLabel,
} from './scan';

const scanner = (over: Partial<Scanner> = {}): Scanner => ({
	host: 'office.lan:6566',
	device: 'pixma:04A91912_123',
	vendor: 'Canon',
	model: 'PIXMA MG3600',
	type: 'flatbed scanner',
	...over,
});

const caps: ScanCapabilities = {
	resolutions: [75, 150, 300, 600],
	resolution: 300,
	modes: ['color', 'gray', 'lineart'],
	sources: ['Flatbed', 'Automatic Document Feeder'],
};

describe('scanners', () => {
	it('names a scanner after its vendor and model on its host', () => {
		expect(scannerLabel(scanner())).toBe('Canon PIXMA MG3600 on office.lan');
		expect(scannerLabel(scanner({ host: '[fd00::2]:7000' }))).toBe(
			'Canon PIXMA MG3600 on [fd00::2]:7000',
		);
		expect(scannerLabel(scanner({ vendor: '', model: '' }))).toBe(
			'pixma:04A91912_123 on office.lan',
		);
	});

	it('keys a scanner by host and device', () => {
		expect(scannerKey(scanner())).not.toBe(scannerKey(scanner({ host: 'other.lan:6566' })));
		expect(scannerKey(scanner())).toBe(
			scannerKey({ host: 'office.lan:6566', device: 'pixma:04A91912_123' }),
		);
	});

	it('drops only the default port', () => {
		expect(hostLabel('10.0.0.5:6566')).toBe('10.0.0.5');
		expect(hostLabel('10.0.0.5:16566')).toBe('10.0.0.5:16566');
	});

	it('labels the modes', () => {
		expect(MODE_LABEL.lineart).toBe('Black and white');
	});
});

describe('parseHosts', () => {
	it('keeps one trimmed host per line', () => {
		expect(parseHosts(' office.lan \r\n\n10.0.0.5:7000\n  \noffice.lan\n')).toEqual([
			'office.lan',
			'10.0.0.5:7000',
		]);
		expect(parseHosts('')).toEqual([]);
	});
});

describe('the scan left open', () => {
	const session = (id: string): ScanSession => ({
		id,
		pages: [{ number: 1, width: 10, height: 10, dpi: 300 }],
		bytes: 1,
		scanning: false,
		max_pages: 100,
		max_bytes: 1000,
	});

	beforeEach(() => {
		const kept = new Map<string, string>();
		vi.stubGlobal('localStorage', {
			getItem: (key: string) => kept.get(key) ?? null,
			setItem: (key: string, value: string) => kept.set(key, value),
			removeItem: (key: string) => kept.delete(key),
		});
	});

	afterEach(() => vi.unstubAllGlobals());

	it('is found again with its pages until it is finished', async () => {
		const read = vi.fn(async (id: string) => session(id));
		expect(await openScan(read)).toBeNull();
		expect(read).not.toHaveBeenCalled();
		keepOpenScan('a');
		expect(await openScan(read)).toEqual(session('a'));
		forgetOpenScan('b');
		expect(await openScan(read)).toEqual(session('a'));
		forgetOpenScan('a');
		expect(await openScan(read)).toBeNull();
	});

	it('is forgotten when the server no longer has it, not when the server is away', async () => {
		keepOpenScan('a');
		const failing = (status: number) => async () => {
			throw new ApiError(status, 'x');
		};
		await expect(openScan(failing(0))).rejects.toThrow('x');
		expect(await openScan(async (id) => session(id))).toEqual(session('a'));
		expect(await openScan(failing(404))).toBeNull();
		expect(await openScan(async (id) => session(id))).toBeNull();
	});
});

describe('settings', () => {
	it('reads saved settings and ignores anything else', () => {
		expect(readSettings(null)).toBeNull();
		expect(readSettings('{')).toBeNull();
		expect(readSettings('[]')).toBeNull();
		expect(readSettings('{"scanner":"a","resolution":"300","mode":"sepia","source":2}')).toEqual({
			scanner: 'a',
			resolution: null,
			mode: null,
			source: null,
		});
		expect(
			readSettings('{"scanner":"a","resolution":150,"mode":"gray","source":"Flatbed"}'),
		).toEqual({ scanner: 'a', resolution: 150, mode: 'gray', source: 'Flatbed' });
	});

	it('keeps the last settings the device still offers', () => {
		expect(chooseSettings(caps, { resolution: 150, mode: 'gray', source: 'Flatbed' })).toEqual({
			resolution: 150,
			mode: 'gray',
			source: 'Flatbed',
		});
		expect(chooseSettings(caps, { resolution: 1200, mode: null, source: 'Film' })).toEqual({
			resolution: 300,
			mode: 'color',
			source: 'Flatbed',
		});
	});

	it('falls back to what the device has', () => {
		expect(chooseSettings({ ...caps, modes: ['gray', 'lineart'], sources: [] }, null)).toEqual({
			resolution: 300,
			mode: 'gray',
			source: null,
		});
		expect(chooseSettings({ ...caps, modes: [] }, { mode: 'color' }).mode).toBeNull();
		expect(
			chooseSettings({ ...caps, resolutions: [], resolution: null }, { resolution: 300 })
				.resolution,
		).toBeNull();
	});
});

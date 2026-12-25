import { m } from '#lib/paraglide/messages.js';
import {
	ApiError,
	type ScanCapabilities,
	type ScanMode,
	type Scanner,
	type ScanSession,
} from './api';

export const SCAN_PORT = 6566;

export const MODE_LABEL: Record<ScanMode, string> = {
	get color() {
		return m.scan_lib_mode_color();
	},
	get gray() {
		return m.scan_lib_mode_gray();
	},
	get lineart() {
		return m.scan_lib_mode_lineart();
	},
};

export function scannerKey(scanner: Pick<Scanner, 'host' | 'device'>): string {
	return `${scanner.host}\n${scanner.device}`;
}

export function hostLabel(host: string): string {
	return host.endsWith(`:${SCAN_PORT}`) ? host.slice(0, -`:${SCAN_PORT}`.length) : host;
}

export function scannerName(scanner: Scanner): string {
	return `${scanner.vendor} ${scanner.model}`.trim() || scanner.device;
}

export function scannerLabel(scanner: Scanner): string {
	return m.scan_lib_scanner_on_host({ name: scannerName(scanner), host: hostLabel(scanner.host) });
}

export function parseHosts(text: string): string[] {
	const out: string[] = [];
	for (const line of text.split(/\r?\n/)) {
		const host = line.trim();
		if (host && !out.includes(host)) out.push(host);
	}
	return out;
}

const OPEN = 'violet-scan-open';

export function keepOpenScan(id: string): void {
	try {
		localStorage.setItem(OPEN, id);
	} catch {}
}

export function forgetOpenScan(id: string): void {
	try {
		if (localStorage.getItem(OPEN) === id) localStorage.removeItem(OPEN);
	} catch {}
}

/** The scan this browser left open, as `read` has it; null, and forgotten, once it has ended. */
export async function openScan(
	read: (id: string) => Promise<ScanSession>,
): Promise<ScanSession | null> {
	let id: string | null = null;
	try {
		id = localStorage.getItem(OPEN);
	} catch {}
	if (!id) return null;
	try {
		return await read(id);
	} catch (e) {
		if (!(e instanceof ApiError) || e.status !== 404) throw e;
		forgetOpenScan(id);
		return null;
	}
}

export type ScanSettings = {
	scanner: string;
	resolution: number | null;
	mode: ScanMode | null;
	source: string | null;
};

const MODES: readonly string[] = ['color', 'gray', 'lineart'];

export function readSettings(raw: string | null): ScanSettings | null {
	if (!raw) return null;
	let value: unknown;
	try {
		value = JSON.parse(raw);
	} catch {
		return null;
	}
	if (!value || typeof value !== 'object') return null;
	const v = value as Record<string, unknown>;
	if (typeof v.scanner !== 'string') return null;
	return {
		scanner: v.scanner,
		resolution: typeof v.resolution === 'number' ? v.resolution : null,
		mode: typeof v.mode === 'string' && MODES.includes(v.mode) ? (v.mode as ScanMode) : null,
		source: typeof v.source === 'string' ? v.source : null,
	};
}

export function chooseSettings(
	caps: ScanCapabilities,
	last: Partial<Pick<ScanSettings, 'resolution' | 'mode' | 'source'>> | null,
): { resolution: number | null; mode: ScanMode | null; source: string | null } {
	const resolution =
		last?.resolution != null && caps.resolutions.includes(last.resolution)
			? last.resolution
			: caps.resolution;
	const mode =
		last?.mode && caps.modes.includes(last.mode)
			? last.mode
			: caps.modes.includes('color')
				? 'color'
				: (caps.modes[0] ?? null);
	const source =
		last?.source && caps.sources.includes(last.source) ? last.source : (caps.sources[0] ?? null);
	return { resolution, mode, source };
}

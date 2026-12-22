import type { Me, TokenInfo } from './api';

export function isAdmin(me: Me | null): boolean {
	return me !== null && me.role === 'admin' && me.scope === 'admin';
}

export function canWrite(me: Me | null): boolean {
	return me !== null && me.scope !== 'read';
}

/** Names typed one per line or separated by commas, trimmed, blanks and repeats dropped. */
export function parseNames(text: string): string[] {
	const out: string[] = [];
	for (const part of text.split(/[\n,]/)) {
		const value = part.trim();
		if (value && !out.includes(value)) out.push(value);
	}
	return out;
}

/** `YYYY-MM-DD` from a date input to the end of that local day as RFC 3339; blank means no expiry. */
export function expiryFromDate(date: string): string | undefined {
	const parts = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
	if (!parts) return undefined;
	const [y, m, d] = [Number(parts[1]), Number(parts[2]), Number(parts[3])];
	const end = new Date(y, m - 1, d, 23, 59, 59);
	if (end.getFullYear() !== y || end.getMonth() !== m - 1 || end.getDate() !== d) return undefined;
	return end.toISOString();
}

/** The part after `#` stays in the browser: it is not sent when the page opens. */
export function inviteLink(origin: string, token: string): string {
	return `${origin}/invite#${token}`;
}

export function isExpired(token: TokenInfo, now: Date = new Date()): boolean {
	return token.expires !== null && new Date(token.expires).getTime() <= now.getTime();
}

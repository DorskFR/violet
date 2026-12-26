import { m } from '#lib/paraglide/messages.js';
import { ApiError, type AuthState, type Me } from './api';

/** A same-origin path to go back to after signing in; anything else goes to the search. */
export function safeNext(next: string | null | undefined): string {
	if (!next?.startsWith('/') || next.startsWith('//')) return '/';
	if ([...next].some((c) => c.charCodeAt(0) < 32 || c === '\\')) return '/';
	const url = new URL(next, 'http://violet.invalid');
	if (url.origin !== 'http://violet.invalid' || url.pathname === '/login') return '/';
	const path = `${url.pathname}${url.search}${url.hash}`;
	return path.startsWith('//') ? '/' : path;
}

export function loginHref(current: string): string {
	const next = safeNext(current);
	return next === '/' ? '/login' : `/login?next=${encodeURIComponent(next)}`;
}

/** The same rules as the server: 12 to 1024 bytes, not the user name. */
export function passwordProblem(password: string, name: string, confirm?: string): string | null {
	const bytes = new TextEncoder().encode(password).length;
	if (bytes < 12) return m.auth_password_too_short();
	if (bytes > 1024) return m.auth_password_too_long();
	if (password === name.trim()) return m.auth_password_is_name();
	if (confirm !== undefined && confirm !== password) return m.auth_passwords_differ();
	return null;
}

export function waitMessage(seconds: number | null): string {
	if (seconds === null) return m.auth_too_many_attempts_wait();
	if (seconds < 90) return m.auth_too_many_attempts_seconds({ count: Math.max(1, seconds) });
	return m.auth_too_many_attempts_minutes({ count: Math.ceil(seconds / 60) });
}

export function signInError(e: unknown, fallback: string): string {
	if (e instanceof ApiError && e.status === 429) return waitMessage(e.retryAfter);
	return e instanceof Error && e.message ? e.message : fallback;
}

export function hasSession(me: Me | null): boolean {
	return me?.via === 'session';
}

/** The pages for people who are not signed in yet. */
export function isEntry(path: string): boolean {
	return path === '/login' || path === '/invite' || path === '/app';
}

export type Login = Pick<AuthState, 'mode' | 'setup'>;

export function signInEntry(login: Login | null, me: Me | null): string | null {
	if (!login || login.mode === 'off' || hasSession(me)) return null;
	return login.setup ? m.auth_create_account() : m.auth_sign_in();
}

/** While nobody can sign in, every page leads to creating the first account. */
export function mustSetUp(login: Login | null, path: string): boolean {
	return !!login && login.mode !== 'off' && login.setup && path !== '/login';
}

/** A signed-in account without a passkey, which should add one. */
export function needsPasskey(me: Me | null): boolean {
	return hasSession(me) && !!me && me.passkeys.length === 0;
}

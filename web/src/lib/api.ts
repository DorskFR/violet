import type {
	AuthenticationResponseJSON,
	RegistrationChallenge,
	RegistrationResponseJSON,
	SignInChallenge,
} from '@dorsk/kagi';
import { m } from '#lib/paraglide/messages.js';
import type {
	ActivityItem,
	AddFinish,
	AppCode,
	AppFinish,
	AppStart,
	AuthState,
	CodeBody,
	Connector,
	ConnectorInput,
	ConnectorItem,
	ConnectorKind,
	ConnectorLogin,
	ConnectorsStatus,
	Credentials,
	Discovery,
	Document,
	Duplicates,
	Entry,
	Facets,
	FilingAnswer,
	Finish,
	Invited,
	InviteToken,
	MailStatus,
	MaybeNamed,
	Me,
	MergeBody,
	Named,
	NewPassword,
	NewToken,
	NewUser,
	NotDuplicateBody,
	PagesBody,
	Passkey,
	PasswordChange,
	ProcessedMail,
	RotateBody,
	ScanCapabilities,
	ScanFinished,
	ScannerHosts,
	ScanRequest,
	ScanSession,
	SearchResult,
	Session,
	SetUp,
	SetUpFinish,
	Sidecar,
	SplitBody,
	SplitResult,
	Status,
	UserPatch,
	Users,
} from './api-types';
import { offsetText } from './connectors';

export type * from './api-types';

/** A document in a journal entry, with its path at the time. */
export type DocRef = [id: string, path: string];

export type DuplicatePair = Duplicates['pairs'][number];

/** `entry` is the journal entry to undo the change with; `null` when nothing had to change. */
export type Changed<T> = T & { entry: string | null };

export type DocumentPatch = Partial<
	Pick<Sidecar, 'title' | 'area' | 'doc_type' | 'issuer' | 'date' | 'tags' | 'facts'>
>;

export type SearchParams = {
	q?: string;
	area?: string;
	type?: string;
	issuer?: string;
	tag?: string[];
	from?: string;
	to?: string;
	/** Minor units, or what `unit` says. */
	min?: number;
	max?: number;
	/** Thousandths of the major unit, to compare amounts of any currency. */
	unit?: 'thousandth';
	currency?: string;
	limit?: number;
	offset?: number;
};

export class ApiError extends Error {
	constructor(
		public readonly status: number,
		message: string,
		/** Seconds to wait before trying again, from `Retry-After` on a 429. */
		public readonly retryAfter: number | null = null,
	) {
		super(message);
		this.name = 'ApiError';
	}
}

function retryAfter(res: Response): number | null {
	const value = res.headers.get('retry-after');
	if (value === null || !/^\d+$/.test(value.trim())) return null;
	return Number(value.trim());
}

export async function parseError(res: Response): Promise<ApiError> {
	const fallback = res.statusText || m.api_request_failed({ status: res.status });
	const wait = retryAfter(res);
	const text = await res.text().catch(() => '');
	if (!text) return new ApiError(res.status, fallback, wait);
	try {
		const body: unknown = JSON.parse(text);
		if (body && typeof body === 'object' && 'error' in body && typeof body.error === 'string') {
			return new ApiError(res.status, body.error || fallback, wait);
		}
	} catch {
		return new ApiError(res.status, fallback, wait);
	}
	return new ApiError(res.status, fallback, wait);
}

let csrf: string | null = null;
let unauthorized: () => void = () => {};

/** The CSRF token of the current session, sent as `X-CSRF-Token` on every change. */
export function rememberCsrf(me: Me | null): void {
	csrf = me?.csrf ?? null;
}

export function onUnauthorized(handler: () => void): void {
	unauthorized = handler;
}

async function request<T>(
	method: string,
	path: string,
	body?: unknown,
	signal?: AbortSignal,
): Promise<T> {
	const headers: Record<string, string> = { accept: 'application/json' };
	const init: RequestInit = { method, headers, signal };
	if (method !== 'GET' && csrf) headers['x-csrf-token'] = csrf;
	if (body instanceof FormData) {
		init.body = body;
	} else if (body !== undefined) {
		headers['content-type'] = 'application/json';
		init.body = JSON.stringify(body);
	}
	let res: Response;
	try {
		res = await fetch(path, init);
	} catch {
		throw new ApiError(0, m.api_unreachable());
	}
	if (!res.ok) {
		if (res.status === 401 && !path.startsWith('/api/auth/') && path !== '/api/auth') {
			unauthorized();
		}
		throw await parseError(res);
	}
	if (res.status === 204) return undefined as T;
	return (await res.json()) as T;
}

async function signedIn(promise: Promise<Me>): Promise<Me> {
	const me = await promise;
	rememberCsrf(me);
	return me;
}

export function searchQuery(params: SearchParams): string {
	const out = new URLSearchParams();
	const set = (key: string, value: string | number | undefined) => {
		if (value !== undefined && value !== '') out.set(key, String(value));
	};
	set('q', params.q?.trim());
	set('area', params.area);
	set('type', params.type);
	set('issuer', params.issuer);
	for (const tag of params.tag ?? []) out.append('tag', tag);
	set('from', params.from);
	set('to', params.to);
	set('min', params.min);
	set('max', params.max);
	set('unit', params.unit);
	set('currency', params.currency);
	set('limit', params.limit);
	set('offset', params.offset);
	return out.toString();
}

const doc = (id: string) => `/api/documents/${encodeURIComponent(id)}`;

const user = (name: string) => `/api/users/${encodeURIComponent(name)}`;

const passkey = (name: string) => `/api/account/passkeys/${encodeURIComponent(name)}`;

export function pageUrl(id: string, page: number, width: number, version?: string): string {
	const v = version ? `&v=${encodeURIComponent(version)}` : '';
	return `${doc(id)}/pages/${page}?w=${width}${v}`;
}

export function pageSrcset(
	id: string,
	page: number,
	widths: readonly number[],
	version?: string,
): string {
	return widths.map((w) => `${pageUrl(id, page, w, version)} ${w}w`).join(', ');
}

/** The server names a photo or a scan by the day it is here. */
const zone = () =>
	new URLSearchParams({ utc_offset: offsetText(new Date().getTimezoneOffset()) }).toString();

const filing = (number: string) => `/api/filings/${encodeURIComponent(number)}`;

const scan = (id: string) => `/api/scans/${encodeURIComponent(id)}`;

export function scanPageUrl(id: string, page: number): string {
	return `${scan(id)}/pages/${page}`;
}

export function fileUrl(id: string): string {
	return `${doc(id)}/file`;
}

export const api = {
	status: () => request<Status>('GET', '/api/status'),
	search: (params: SearchParams = {}) => {
		const query = searchQuery(params);
		return request<SearchResult>('GET', query ? `/api/search?${query}` : '/api/search');
	},
	facets: () => request<Facets>('GET', '/api/facets'),
	document: (id: string) => request<Document>('GET', doc(id)),
	update: (id: string, patch: DocumentPatch) => request<Changed<Document>>('PATCH', doc(id), patch),
	split: (id: string, groups: number[][]) =>
		request<Changed<SplitResult>>('POST', `${doc(id)}/split`, { groups } satisfies SplitBody),
	rotate: (id: string, pages: number[], degrees: 90 | 180 | 270) =>
		request<Changed<Document>>('POST', `${doc(id)}/rotate`, {
			pages,
			degrees,
		} satisfies RotateBody),
	deletePages: (id: string, pages: number[]) =>
		request<Changed<Document>>('POST', `${doc(id)}/delete-pages`, { pages } satisfies PagesBody),
	reanalyze: (id: string) => request<Changed<Document>>('POST', `${doc(id)}/reanalyze`),
	remove: (id: string) => request<{ entry: string }>('DELETE', doc(id)),
	duplicates: () => request<Duplicates>('GET', '/api/duplicates'),
	notDuplicate: (id: string, of: string) =>
		request<Changed<Document>>('POST', `${doc(id)}/not-duplicate`, {
			of,
		} satisfies NotDuplicateBody),
	merge: (ids: string[]) =>
		request<Changed<Document>>('POST', '/api/merge', { ids } satisfies MergeBody),
	upload: (files: File[]) => {
		const form = new FormData();
		for (const file of files) form.append('file', file, file.name);
		return request<{ queued: number }>('POST', '/api/upload', form);
	},
	file: (number: string, files: File[], signal?: AbortSignal) => {
		const form = new FormData();
		for (const file of files) form.append('file', file, file.name);
		return request<FilingAnswer>('POST', `${filing(number)}?${zone()}`, form, signal);
	},
	filing: (number: string, signal?: AbortSignal) =>
		request<FilingAnswer>('GET', filing(number), undefined, signal),
	cancelFiling: (number: string, signal?: AbortSignal) =>
		request<FilingAnswer>('DELETE', filing(number), undefined, signal),
	activity: (limit = 50) => request<ActivityItem[]>('GET', `/api/activity?limit=${limit}`),
	undo: (entryId: string) =>
		request<{ entry: Entry }>('POST', `/api/activity/${encodeURIComponent(entryId)}/undo`),
	mail: () => request<MailStatus>('GET', '/api/mail'),
	reprocessMail: (id: number) =>
		request<ProcessedMail>('POST', `/api/mail/processed/${id}/reprocess`),
	connectors: () => request<ConnectorsStatus>('GET', '/api/connectors'),
	connectorKinds: () => request<{ kinds: ConnectorKind[] }>('GET', '/api/connectors/kinds'),
	addConnector: (input: ConnectorInput) => request<Connector>('POST', '/api/connectors', input),
	saveConnector: (name: string, input: ConnectorInput) =>
		request<Connector>('PUT', `/api/connectors/${encodeURIComponent(name)}`, input),
	removeConnector: (name: string) =>
		request<{ name: string; removed: boolean }>(
			'DELETE',
			`/api/connectors/${encodeURIComponent(name)}`,
		),
	runConnector: (name: string) =>
		request<{ name: string; started: boolean }>(
			'POST',
			`/api/connectors/${encodeURIComponent(name)}/run`,
		),
	connectConnector: (name: string) =>
		request<ConnectorLogin>('POST', `/api/connectors/${encodeURIComponent(name)}/login`),
	submitConnectorCode: (name: string, code: string) =>
		request<ConnectorLogin>('POST', `/api/connectors/${encodeURIComponent(name)}/login/code`, {
			code,
		} satisfies CodeBody),
	refetchConnectorItem: (id: number) =>
		request<ConnectorItem>('POST', `/api/connectors/items/${id}/refetch`),
	me: () => signedIn(request<Me>('GET', '/api/me')),
	auth: async () => {
		const state = await request<AuthState>('GET', '/api/auth');
		rememberCsrf(state.user);
		return state;
	},
	invite: (token: string) =>
		request<Invited>('POST', '/api/auth/invite', { token } satisfies InviteToken),
	inviteStart: (token: string) =>
		request<RegistrationChallenge>('POST', '/api/auth/invite/start', {
			token,
		} satisfies InviteToken),
	inviteFinish: (ceremony: string, credential: RegistrationResponseJSON, token: string) =>
		signedIn(
			request<Me>('POST', '/api/auth/invite/finish', {
				ceremony,
				credential,
				token,
			} satisfies SetUpFinish),
		),
	setupStart: (name: string, token: string) =>
		request<RegistrationChallenge>('POST', '/api/auth/setup/start', {
			name,
			token,
		} satisfies SetUp),
	setupFinish: (ceremony: string, credential: RegistrationResponseJSON, token: string) =>
		signedIn(
			request<Me>('POST', '/api/auth/setup/finish', {
				ceremony,
				credential,
				token,
			} satisfies SetUpFinish),
		),
	login: (name: string, password: string) =>
		signedIn(request<Me>('POST', '/api/auth/login', { name, password } satisfies Credentials)),
	/** Without a name, the passkey names its user. */
	passkeyLoginStart: (name?: string) =>
		request<SignInChallenge>(
			'POST',
			'/api/auth/passkey/start',
			(name ? { name } : {}) satisfies MaybeNamed,
		),
	/** A sign-in waiting in the name field's autofill. */
	appStart: (challenge: string) =>
		request<AppCode>('POST', '/api/auth/app/start', { challenge } satisfies AppStart),
	appFinish: (answer: AppFinish) => signedIn(request<Me>('POST', '/api/auth/app/finish', answer)),
	passkeyAutofillStart: () => request<SignInChallenge>('POST', '/api/auth/passkey/autofill', {}),
	passkeyLoginFinish: (ceremony: string, credential: AuthenticationResponseJSON) =>
		signedIn(
			request<Me>('POST', '/api/auth/passkey/finish', { ceremony, credential } satisfies Finish),
		),
	logout: async () => {
		await request<void>('POST', '/api/auth/logout');
		rememberCsrf(null);
	},
	changePassword: (password: string, current?: string) =>
		request<{ entry: string }>('PUT', '/api/account/password', {
			...(current !== undefined && { current }),
			password,
		} satisfies PasswordChange),
	passkeys: () => request<Passkey[]>('GET', '/api/account/passkeys'),
	/** Without a name, the passkey is named after this browser. */
	passkeyAddStart: (name?: string) =>
		request<RegistrationChallenge>(
			'POST',
			'/api/account/passkeys/start',
			(name ? { name } : {}) satisfies MaybeNamed,
		),
	/** The passkey keeps the name its start settled. */
	passkeyAddFinish: (ceremony: string, credential: RegistrationResponseJSON) =>
		request<{ entry: string; passkey: Passkey }>('POST', '/api/account/passkeys/finish', {
			ceremony,
			credential,
		} satisfies AddFinish),
	renamePasskey: (name: string, to: string) =>
		request<{ entry: string }>('PATCH', passkey(name), { name: to } satisfies Named),
	removePasskey: (name: string) => request<{ entry: string }>('DELETE', passkey(name)),
	sessions: () => request<Session[]>('GET', '/api/account/sessions'),
	endSession: (id: string) =>
		request<void>('DELETE', `/api/account/sessions/${encodeURIComponent(id)}`),
	users: () => request<Users>('GET', '/api/users'),
	inviteUser: (name: string) =>
		request<{ token: string; expires: string; entry: string }>('POST', `${user(name)}/invite`, {}),
	addUser: (body: NewUser) => request<{ entry: string }>('POST', '/api/users', body),
	updateUser: (name: string, patch: UserPatch) =>
		request<{ entry: string }>('PATCH', user(name), patch),
	resetPassword: (name: string, password: string) =>
		request<{ entry: string }>('PUT', `${user(name)}/password`, { password } satisfies NewPassword),
	removeUser: (name: string) => request<{ entry: string }>('DELETE', user(name)),
	addToken: (name: string, token: NewToken) =>
		request<{ token: string; entry: string }>('POST', `${user(name)}/tokens`, token),
	revokeToken: (name: string, token: string) =>
		request<{ entry: string }>('DELETE', `${user(name)}/tokens/${encodeURIComponent(token)}`),
	scanners: () => request<Discovery>('GET', '/api/scanners'),
	scannerOptions: (host: string, device: string) =>
		request<ScanCapabilities>(
			'GET',
			`/api/scanners/options?${new URLSearchParams({ host, device })}`,
		),
	scannerHosts: () => request<ScannerHosts>('GET', '/api/scanners/hosts'),
	saveScannerHosts: (hosts: string[]) =>
		request<ScannerHosts>('PUT', '/api/scanners/hosts', { hosts } satisfies ScannerHosts),
	startScan: () => request<ScanSession>('POST', '/api/scans'),
	scanSession: (id: string) => request<ScanSession>('GET', scan(id)),
	scanPage: (id: string, page: ScanRequest) =>
		request<ScanSession>('POST', `${scan(id)}/pages`, page),
	finishScan: (id: string) => request<ScanFinished>('POST', `${scan(id)}/finish?${zone()}`),
	discardScan: (id: string) => request<{ id: string; discarded: boolean }>('DELETE', scan(id)),
};

export function errorMessage(e: unknown, fallback: string): string {
	return e instanceof Error && e.message ? e.message : fallback;
}

import type {
	AuthenticationResponseJSON,
	RegistrationChallenge,
	RegistrationResponseJSON,
	SignInChallenge,
} from '@dorsk/kagi';
import { m } from '#lib/paraglide/messages.js';

export type TextSource = 'layer' | 'ocr' | 'extracted' | 'none';

export type Fact = {
	key: string;
	value: string;
	/** Minor units of `currency`; JPY has none, so 1200 JPY is 1200. */
	amount_minor: number | null;
	currency: string | null;
};

export type PageText = { number: number; text: string; source: TextSource };

export type MailSource = {
	account: string;
	folder: string;
	uidvalidity: number;
	uid: number;
	message_id: string | null;
	from: string | null;
	subject: string | null;
	date: string | null;
};

export type ConnectorSource = {
	name: string;
	kind: string;
	remote_id: string;
	title?: string;
	date?: string;
};

export type Source = {
	sha256: string;
	original_name: string;
	pages: number[];
	mail?: MailSource;
	connector?: ConnectorSource;
};

export type Sidecar = {
	version: number;
	id: string;
	title: string;
	area: string;
	doc_type: string;
	issuer: string | null;
	/** `YYYY-MM-DD`. */
	date: string | null;
	language: string | null;
	summary: string | null;
	tags: string[];
	facts: Fact[];
	pages: PageText[];
	sources: Source[];
	sha256: string;
	confidence: number;
	created_at: string;
	updated_at: string;
	/** Documents a user said this one is not a copy of. */
	not_duplicates?: string[];
	[extra: string]: unknown;
};

export type Hit = {
	id: string;
	path: string;
	title: string;
	area: string;
	doc_type: string;
	issuer: string | null;
	date: string | null;
	tags: string[];
	amount_minor: number | null;
	currency: string | null;
	pages: number;
	/** HTML holding only `<mark>` tags. Render through `parseSnippet`, never as raw HTML. */
	snippet: string | null;
};

export type UnderstoodTerm = { text: string; kind: 'date' | 'amount' | 'latest' };

/** The filters the server read from `q`; `terms` are the parts of `q` it read them from. */
export type Understood = {
	from?: string;
	to?: string;
	month?: number;
	min?: number;
	max?: number;
	currency?: string;
	latest?: boolean;
	terms: UnderstoodTerm[];
};

/** `partial`: no document has every word, these have some. */
export type SearchResult = {
	total: number;
	hits: Hit[];
	partial?: boolean;
	understood?: Understood;
};

export type Facet = { value: string; count: number };

export type Facets = {
	areas: Facet[];
	doc_types: Facet[];
	issuers: Facet[];
	tags: Facet[];
	years: Facet[];
	currencies: Facet[];
};

export type DocRef = [id: string, path: string];

export type Action =
	| { kind: 'ingest'; original: string; original_name: string; documents: DocRef[] }
	| { kind: 'duplicate'; original: string; original_name: string; of: string }
	| { kind: 'split'; original: string; from: DocRef; into: DocRef[] }
	| { kind: 'merge'; originals: [original: string, id: string, path: string][]; into: DocRef }
	| { kind: 'edit_pages'; original: string; document: DocRef; detail: string }
	| { kind: 'update'; document: string; from: string; to: string; before: Sidecar }
	| { kind: 'delete'; original: string; document: DocRef; sidecar: Sidecar }
	| {
			kind: 'replace';
			original: string;
			document: string;
			from: string;
			to: string;
			before: Sidecar;
	  }
	| { kind: 'not_duplicate'; documents: DocRef[]; before: Sidecar[] }
	| { kind: 'settings'; file: string; original: string | null; sha256: string | null }
	| { kind: 'undo'; entry: string };

export type Entry = {
	id: string;
	at: string;
	actor: 'agent' | 'user' | (string & {});
	on_behalf_of?: string;
	action: Action;
	summary: string;
};

export type ActivityItem = { entry: Entry; undone: boolean; undoable: boolean };

export type JobState = 'pending' | 'running' | 'done' | 'failed';

export type Job = {
	id: number;
	kind: 'ingest';
	key: string;
	payload: { path?: string; [key: string]: unknown };
	state: JobState;
	attempts: number;
	error: string | null;
	updated_at: string;
};

export type Status = {
	version: string;
	inbox: number;
	jobs: Record<JobState, number>;
	failed: Job[];
	model: { vision: boolean; text: boolean };
};

export type ProcessedMail = {
	id: number;
	account: string;
	folder: string;
	uidvalidity: number;
	uid: number;
	message_id: string | null;
	sender: string | null;
	subject: string | null;
	received: string | null;
	status: 'ingested' | 'skipped' | 'failed';
	files: number;
	detail: string | null;
	error: string | null;
	processed_at: string;
};

/** `account` of a `ProcessedMail` is the name of its mailbox, an `imap` connector. */
export type MailStatus = { processed: ProcessedMail[] };

export type ConnectorReport = {
	listed: number;
	ingested: number;
	skipped: number;
	failed: number;
	errors: string[];
};

/** `needs_code`: a sign-in waits for the code the site sent. `needs_login`: runs wait for a sign-in. */
export type ConnectorAuth = 'ready' | 'needs_code' | 'needs_login';

export type ConnectorChoice = { value: string; label: string };

/**
 * How the form asks for an option and how it is sent. `text`: a string, left out when empty.
 * `number`: a number, or left out. `boolean`: true or false. `choice`: one value. `choices`: any
 * of them, as an array of values. `date`: `YYYY-MM-DD`, or left out. `text_list`: an array of
 * strings. `group`: an array of objects with a key per field, at least `min` of them.
 */
export type ConnectorOption = { name: string; label: string; help: string | null } & (
	| { type: 'text'; default: string | null; required: boolean; placeholder: string | null }
	| { type: 'number'; default: number | null; min: number | null; max: number | null }
	| { type: 'boolean'; default: boolean }
	| { type: 'choice'; choices: ConnectorChoice[]; default: string }
	| { type: 'choices'; choices: ConnectorChoice[]; default: string[] }
	| { type: 'date' }
	| { type: 'text_list' }
	| { type: 'group'; item: string; fields: ConnectorOption[]; min: number }
);

/**
 * `signs_in`: connected from the settings before it runs, perhaps with a code; false for a kind
 * that signs in by itself at each run. `schedule`: what the form starts from.
 */
export type ConnectorKind = {
	kind: string;
	label: string;
	signs_in: boolean;
	schedule: string;
	options: ConnectorOption[];
};

/**
 * `name` and `kind` are set once, when the connector is added. An edit that sends no password
 * keeps the one it has.
 */
export type ConnectorInput = {
	name?: string;
	kind?: string;
	username: string;
	password: string | null;
	schedule: string;
	utc_offset: string;
	area: string | null;
	tags: string[];
	options: Record<string, unknown>;
};

export type Connector = {
	name: string;
	kind: string;
	username: string;
	password_set: boolean;
	schedule: string;
	utc_offset: string;
	area: string | null;
	tags: string[];
	options: Record<string, unknown>;
	next_run: string | null;
	running: boolean;
	last_run: string | null;
	last_success: string | null;
	last_error: string | null;
	last_report: ConnectorReport | null;
	auth: ConnectorAuth;
	prompt: string | null;
	counts: { ingested: number; skipped: number; failed: number };
};

export type ConnectorItem = {
	id: number;
	connector: string;
	remote_id: string;
	sha256: string | null;
	title: string | null;
	date: string | null;
	status: 'ingested' | 'skipped' | 'failed';
	detail: string | null;
	error: string | null;
	fetched_at: string;
};

export type ConnectorsStatus = {
	connectors: Connector[];
	items: ConnectorItem[];
};

export type ConnectorLogin = { name: string; auth: ConnectorAuth; prompt: string | null };

/** `duplicates`: the near-duplicates of the document that the viewer sees. */
export type Document = { path: string; size: number; sidecar: Sidecar; duplicates: string[] };

export type SourceSummary = {
	original_name: string;
	mail?: { account: string; subject: string | null; date: string | null };
	connector?: { name: string; kind: string; title: string | null; date: string | null };
};

/** One side of a pair of possible duplicates; `size` is null when the file cannot be read. */
export type DuplicateCopy = Hit & {
	created_at: string;
	size: number | null;
	sha256: string;
	sources: SourceSummary[];
};

export type DuplicatePair = [DuplicateCopy, DuplicateCopy];

export type Role = 'member' | 'admin';

export type Scope = 'read' | 'write' | 'admin';

export type Via = 'implicit' | 'session' | 'token' | 'local';

/**
 * `users: false`: no users file, every request runs as the implicit admin with `name: null`.
 * `csrf` is set only when the request was signed in by the session cookie.
 */
export type Me = {
	csrf: string | null;
	name: string | null;
	role: Role;
	scope: Scope;
	via: Via;
	areas: string[];
	users: boolean;
	password: boolean;
	passkeys: string[];
};

export type LoginMode = 'off' | 'optional' | 'required';

/** `setup`: no account has a credential yet, so the first admin can be created. */
export type AuthState = { mode: LoginMode; setup: boolean; user: Me | null };

export type TokenInfo = { name: string; scope: Scope; expires: string | null };

export type User = {
	name: string;
	role: Role;
	password: boolean;
	passkeys: string[];
	tokens: TokenInfo[];
	/** When the open invite link of the user stops working. */
	invited_until: string | null;
};

export type Invited = { name: string; role: Role };

/** `left_libraries`: names, in lower case, without an account whose library is still there. */
export type Users = { configured: boolean; users: User[]; left_libraries: string[] };

export type Passkey = { name: string; created: string };

export type Session = {
	id: string;
	label: string;
	created: string;
	last_seen: string;
	expires: string;
	credential: 'password' | 'passkey';
	current: boolean;
};

export type Scanner = { host: string; device: string; vendor: string; model: string; type: string };

export type ScannerFailure = { host: string; error: string };

export type Discovery = { scanners: Scanner[]; failed: ScannerFailure[] };

export type ScanMode = 'color' | 'gray' | 'lineart';

/** `sources` is empty when the device has a single one. */
export type ScanCapabilities = {
	resolutions: number[];
	resolution: number;
	modes: ScanMode[];
	sources: string[];
};

export type ScanPage = { number: number; width: number; height: number; dpi: number };

export type ScanSession = {
	id: string;
	pages: ScanPage[];
	bytes: number;
	scanning: boolean;
	max_pages: number;
	max_bytes: number;
};

/** What is left out stays as the device has it. */
export type ScanRequest = {
	host: string;
	device: string;
	resolution?: number;
	mode?: ScanMode;
	source?: string;
};

export type ScanFinished = { file: string; pages: number };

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
	/** Minor units. */
	min?: number;
	max?: number;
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

async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
	const headers: Record<string, string> = { accept: 'application/json' };
	const init: RequestInit = { method, headers };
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
		request<Changed<{ documents: string[] }>>('POST', `${doc(id)}/split`, { groups }),
	rotate: (id: string, pages: number[], degrees: 90 | 180 | 270) =>
		request<Changed<Document>>('POST', `${doc(id)}/rotate`, { pages, degrees }),
	deletePages: (id: string, pages: number[]) =>
		request<Changed<Document>>('POST', `${doc(id)}/delete-pages`, { pages }),
	reanalyze: (id: string) => request<Changed<Document>>('POST', `${doc(id)}/reanalyze`),
	remove: (id: string) => request<{ entry: string }>('DELETE', doc(id)),
	duplicates: () => request<{ pairs: DuplicatePair[] }>('GET', '/api/duplicates'),
	notDuplicate: (id: string, of: string) =>
		request<Changed<Document>>('POST', `${doc(id)}/not-duplicate`, { of }),
	merge: (ids: string[]) => request<Changed<Document>>('POST', '/api/merge', { ids }),
	upload: (files: File[]) => {
		const form = new FormData();
		for (const file of files) form.append('file', file, file.name);
		return request<{ queued: number }>('POST', '/api/upload', form);
	},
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
		}),
	refetchConnectorItem: (id: number) =>
		request<ConnectorItem>('POST', `/api/connectors/items/${id}/refetch`),
	me: () => signedIn(request<Me>('GET', '/api/me')),
	auth: async () => {
		const state = await request<AuthState>('GET', '/api/auth');
		rememberCsrf(state.user);
		return state;
	},
	invite: (token: string) => request<Invited>('POST', '/api/auth/invite', { token }),
	inviteStart: (token: string) =>
		request<RegistrationChallenge>('POST', '/api/auth/invite/start', { token }),
	inviteFinish: (ceremony: string, credential: RegistrationResponseJSON, token: string) =>
		signedIn(request<Me>('POST', '/api/auth/invite/finish', { ceremony, credential, token })),
	setupStart: (name: string, token: string) =>
		request<RegistrationChallenge>('POST', '/api/auth/setup/start', { name, token }),
	setupFinish: (ceremony: string, credential: RegistrationResponseJSON, token: string) =>
		signedIn(request<Me>('POST', '/api/auth/setup/finish', { ceremony, credential, token })),
	login: (name: string, password: string) =>
		signedIn(request<Me>('POST', '/api/auth/login', { name, password })),
	/** Without a name, the passkey names its user. */
	passkeyLoginStart: (name?: string) =>
		request<SignInChallenge>('POST', '/api/auth/passkey/start', name ? { name } : {}),
	/** A sign-in waiting in the name field's autofill. */
	passkeyAutofillStart: () => request<SignInChallenge>('POST', '/api/auth/passkey/autofill', {}),
	passkeyLoginFinish: (ceremony: string, credential: AuthenticationResponseJSON) =>
		signedIn(request<Me>('POST', '/api/auth/passkey/finish', { ceremony, credential })),
	logout: async () => {
		await request<void>('POST', '/api/auth/logout');
		rememberCsrf(null);
	},
	changePassword: (password: string, current?: string) =>
		request<{ entry: string }>('PUT', '/api/account/password', {
			...(current !== undefined && { current }),
			password,
		}),
	passkeys: () => request<Passkey[]>('GET', '/api/account/passkeys'),
	/** Without a name, the passkey is named after this browser. */
	passkeyAddStart: (name?: string) =>
		request<RegistrationChallenge>('POST', '/api/account/passkeys/start', name ? { name } : {}),
	/** The passkey keeps the name its start settled. */
	passkeyAddFinish: (ceremony: string, credential: RegistrationResponseJSON) =>
		request<{ entry: string; passkey: Passkey }>('POST', '/api/account/passkeys/finish', {
			ceremony,
			credential,
		}),
	renamePasskey: (name: string, to: string) =>
		request<{ entry: string }>('PATCH', passkey(name), { name: to }),
	removePasskey: (name: string) => request<{ entry: string }>('DELETE', passkey(name)),
	sessions: () => request<Session[]>('GET', '/api/account/sessions'),
	endSession: (id: string) =>
		request<void>('DELETE', `/api/account/sessions/${encodeURIComponent(id)}`),
	users: () => request<Users>('GET', '/api/users'),
	inviteUser: (name: string) =>
		request<{ token: string; expires: string; entry: string }>('POST', `${user(name)}/invite`, {}),
	addUser: (body: { name: string; role: Role; password?: string; keep_library?: boolean }) =>
		request<{ entry: string }>('POST', '/api/users', body),
	updateUser: (name: string, patch: { role: Role }) =>
		request<{ entry: string }>('PATCH', user(name), patch),
	resetPassword: (name: string, password: string) =>
		request<{ entry: string }>('PUT', `${user(name)}/password`, { password }),
	removeUser: (name: string) => request<{ entry: string }>('DELETE', user(name)),
	addToken: (name: string, token: { name: string; scope: Scope; expires?: string }) =>
		request<{ token: string; entry: string }>('POST', `${user(name)}/tokens`, token),
	revokeToken: (name: string, token: string) =>
		request<{ entry: string }>('DELETE', `${user(name)}/tokens/${encodeURIComponent(token)}`),
	scanners: () => request<Discovery>('GET', '/api/scanners'),
	scannerOptions: (host: string, device: string) =>
		request<ScanCapabilities>(
			'GET',
			`/api/scanners/options?${new URLSearchParams({ host, device })}`,
		),
	scannerHosts: () => request<{ hosts: string[] }>('GET', '/api/scanners/hosts'),
	saveScannerHosts: (hosts: string[]) =>
		request<{ hosts: string[] }>('PUT', '/api/scanners/hosts', { hosts }),
	startScan: () => request<ScanSession>('POST', '/api/scans'),
	scanSession: (id: string) => request<ScanSession>('GET', scan(id)),
	scanPage: (id: string, page: ScanRequest) =>
		request<ScanSession>('POST', `${scan(id)}/pages`, page),
	finishScan: (id: string) => request<ScanFinished>('POST', `${scan(id)}/finish`),
	discardScan: (id: string) => request<{ id: string; discarded: boolean }>('DELETE', scan(id)),
};

export function errorMessage(e: unknown, fallback: string): string {
	return e instanceof Error && e.message ? e.message : fallback;
}

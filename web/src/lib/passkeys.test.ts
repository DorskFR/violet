import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { addPasskey, offerAutofill, signInWithPasskey, signUp } from './passkeys';

type Get = { conditional: boolean; signal: AbortSignal; answer: (id: string) => void };

const options = { publicKey: { challenge: 'AQID', user: { id: 'AQID', name: 'alex' } } };
const credential = (id: string) => ({ toJSON: () => ({ id }) });

let gets: Get[];
let calls: [string, unknown][];
let autofillAvailable: boolean;

function install() {
	gets = [];
	calls = [];
	vi.stubGlobal('PublicKeyCredential', {
		isConditionalMediationAvailable: async () => autofillAvailable,
	});
	vi.stubGlobal('navigator', {
		credentials: {
			create: async () => credential('new'),
			get: (request: { mediation?: string; signal: AbortSignal }) =>
				new Promise((resolve, reject) => {
					const get = {
						conditional: request.mediation === 'conditional',
						signal: request.signal,
						answer: (id: string) => resolve(credential(id)),
					};
					gets.push(get);
					request.signal.addEventListener('abort', () =>
						reject(new DOMException('aborted', 'AbortError')),
					);
				}),
		},
	});
	vi.stubGlobal(
		'fetch',
		vi.fn(async (url: string, init?: RequestInit) => {
			calls.push([url, init?.body ? JSON.parse(String(init.body)) : undefined]);
			const body =
				url.endsWith('/start') || url.endsWith('/autofill')
					? { ceremony: 'c', options }
					: { name: 'alex', passkey: { name: 'phone', created: 'now' }, entry: 'e' };
			return new Response(JSON.stringify(body), {
				headers: { 'content-type': 'application/json' },
			});
		}),
	);
}

beforeEach(() => {
	autofillAvailable = true;
	install();
});

afterEach(() => vi.unstubAllGlobals());

const urls = () => calls.map(([url]) => url);

describe('offerAutofill', () => {
	it('asks nothing of the server when the browser has no autofill', async () => {
		autofillAvailable = false;
		const failed = vi.fn();
		offerAutofill(vi.fn(), failed);
		await new Promise((resolve) => setTimeout(resolve, 10));
		expect(calls).toEqual([]);
		expect(gets).toEqual([]);
		expect(failed).not.toHaveBeenCalled();
	});

	it('signs in with the passkey picked from autofill', async () => {
		const signedIn = vi.fn();
		offerAutofill(signedIn, vi.fn());
		await vi.waitFor(() => expect(gets).toHaveLength(1));
		expect(gets[0]?.conditional).toBe(true);
		gets[0]?.answer('picked');
		await vi.waitFor(() =>
			expect(signedIn).toHaveBeenCalledWith(expect.objectContaining({ name: 'alex' })),
		);
		expect(urls()).toEqual(['/api/auth/passkey/autofill', '/api/auth/passkey/finish']);
		expect(calls[1]?.[1]).toMatchObject({ credential: { id: 'picked' } });
	});

	it('does not sign in after a stop', async () => {
		const signedIn = vi.fn();
		const failed = vi.fn();
		const stop = offerAutofill(signedIn, failed);
		await vi.waitFor(() => expect(gets).toHaveLength(1));
		stop();
		gets[0]?.answer('late');
		await new Promise((resolve) => setTimeout(resolve, 10));
		expect(signedIn).not.toHaveBeenCalled();
		expect(failed).not.toHaveBeenCalled();
		expect(urls()).toEqual(['/api/auth/passkey/autofill']);
	});

	it('is taken over by a button press, which opens one prompt and signs in', async () => {
		const signedIn = vi.fn();
		const failed = vi.fn();
		offerAutofill(signedIn, failed);
		await vi.waitFor(() => expect(gets).toHaveLength(1));

		const button = signInWithPasskey('alex');
		await vi.waitFor(() => expect(gets).toHaveLength(2));
		expect(gets[0]?.signal.aborted).toBe(true);
		expect(gets.filter((get) => !get.conditional)).toHaveLength(1);
		gets[1]?.answer('button');

		expect(await button).toMatchObject({ name: 'alex' });
		expect(gets).toHaveLength(2);
		expect(signedIn).not.toHaveBeenCalled();
		expect(failed).not.toHaveBeenCalled();
	});
});

describe('registration', () => {
	it('names the passkey only when it starts and sends the setup token both times', async () => {
		await addPasskey('phone');
		await signUp('alex', 'tok');
		expect(calls).toEqual([
			['/api/account/passkeys/start', { name: 'phone' }],
			['/api/account/passkeys/finish', { ceremony: 'c', credential: { id: 'new' } }],
			['/api/auth/setup/start', { name: 'alex', token: 'tok' }],
			['/api/auth/setup/finish', { ceremony: 'c', credential: { id: 'new' }, token: 'tok' }],
		]);
	});
});

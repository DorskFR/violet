import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

const SOURCE = readFileSync('static/share-worker.js', 'utf8');
const ORIGIN = 'https://violet.test';

type Kept = { id: string; files: { name: string; blob: Blob }[] };

/** The little of IndexedDB the worker uses. */
function database(waiting: number) {
	const kept: Kept[] = [];
	const later = <T extends object>(request: T, event: string) => {
		queueMicrotask(() => (request as Record<string, () => void>)[event]?.());
		return request;
	};
	const tx = () => {
		const one: Record<string, unknown> = {
			objectStore: () => ({
				count: () => later({ result: waiting + kept.length }, 'onsuccess'),
				put: (share: Kept) => void kept.push(share),
			}),
		};
		setTimeout(() => (one.oncomplete as () => void)(), 0);
		return one;
	};
	const db = { transaction: tx, close: () => {} };
	return { kept, indexedDB: { open: () => later({ result: db }, 'onsuccess') } };
}

function boot(waiting = 0) {
	const handlers: Record<string, (event: unknown) => void> = {};
	const { kept, indexedDB } = database(waiting);
	const self = {
		location: { origin: ORIGIN },
		addEventListener: (type: string, handler: (event: unknown) => void) => {
			handlers[type] = handler;
		},
	};
	new Function('self', 'indexedDB', SOURCE)(self, indexedDB);
	const send = (request: Request) => {
		let answer: Promise<Response> | undefined;
		handlers.fetch?.({ request, respondWith: (p: Promise<Response>) => (answer = p) });
		return answer;
	};
	return { kept, send };
}

function share(files: File[], path = '/share') {
	const form = new FormData();
	for (const file of files) form.append('files', file);
	return new Request(`${ORIGIN}${path}`, { method: 'POST', body: form });
}

const pdf = () => new File(['%PDF-'], 'bill.pdf', { type: 'application/pdf' });

describe('the share worker', () => {
	it('keeps what was shared and opens the page that shows it', async () => {
		const { kept, send } = boot();
		const answer = await send(share([pdf(), new File(['x'], 'a.png', { type: 'image/png' })]));
		expect(answer?.status).toBe(303);
		expect(kept[0]?.files.map((f) => f.name)).toEqual(['bill.pdf', 'a.png']);
		expect(kept[0]?.files.some((f) => f.blob instanceof File)).toBe(false);
		expect(await kept[0]?.files[0]?.blob.text()).toBe('%PDF-');
		expect(answer?.headers.get('location')).toBe(`${ORIGIN}/add?share=${kept[0]?.id}`);
	});

	it('leaves every other request to the network', () => {
		const { send } = boot();
		expect(send(new Request(`${ORIGIN}/`))).toBeUndefined();
		expect(send(new Request(`${ORIGIN}/share`))).toBeUndefined();
		expect(send(new Request(`${ORIGIN}/share-worker.js`))).toBeUndefined();
		expect(send(share([pdf()], '/api/upload'))).toBeUndefined();
	});

	it('says why it took nothing, and never takes only a part', async () => {
		const place = async (waiting: number, files: File[]) => {
			const { kept, send } = boot(waiting);
			const answer = await send(share(files));
			expect(kept).toEqual([]);
			return answer?.headers.get('location');
		};
		const page = new File(['<p>'], 'a.html', { type: 'text/html' });
		expect(await place(0, [pdf(), page])).toBe(`${ORIGIN}/add?refused=type`);
		expect(await place(0, [])).toBe(`${ORIGIN}/add?refused=type`);
		expect(await place(5, [pdf()])).toBe(`${ORIGIN}/add?refused=full`);
		expect(await place(0, Array.from({ length: 31 }, pdf))).toBe(`${ORIGIN}/add?refused=size`);
	});
});

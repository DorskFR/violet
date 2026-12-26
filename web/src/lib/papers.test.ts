import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from './api';
import type { FilingAnswer, FilingState } from './api-types';
import {
	ask,
	type FilingApi,
	newPage,
	newPaper,
	type Page,
	type Paper,
	type PaperStore,
	scaled,
	send,
	takeBack,
	throwAway,
} from './papers';

const is = (state: FilingState): FilingAnswer => ({
	state,
	documents: state === 'filed' ? 1 : 0,
	pages: state === 'filed' ? 1 : 0,
});

type Says = FilingAnswer | Error;

/** Each answer once, the last one from then on. */
function server(says: { file?: Says[]; filing?: Says[]; cancel?: Says[] }) {
	const sent: [string, string[]][] = [];
	const next = (all: Says[] = []) => {
		const one = all.length > 1 ? all.shift() : all[0];
		if (!one || one instanceof Error) throw one ?? new Error('not expected');
		return one;
	};
	const api: FilingApi = {
		file: async (number, files) => {
			sent.push([number, await Promise.all(files.map((f) => f.text()))]);
			return next(says.file);
		},
		filing: async () => next(says.filing),
		cancelFiling: async () => next(says.cancel),
	};
	return { api, sent };
}

function browser(paper: Paper) {
	const kept = new Map([[paper.number, paper]]);
	const store: PaperStore = {
		put: async (p, instead) => {
			kept.set(p.number, p);
			if (instead) kept.delete(instead);
		},
		remove: async (number) => void kept.delete(number),
	};
	return { kept, store };
}

const lost = () => new ApiError(0, 'no answer');
const render = async (page: Page) => ({ name: page.name, blob: page.blob });
const receipt = () => newPaper('sam', 'camera', [newPage('a.jpg', new Blob(['a receipt']))]);

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

async function soon<T>(work: Promise<T>): Promise<T> {
	await vi.advanceTimersByTimeAsync(60_000);
	return work;
}

describe('filing a paper', () => {
	it('deletes the pages here once the server has them, not before', async () => {
		const paper = receipt();
		const { kept, store } = browser(paper);
		const { api } = server({ file: [is('filed')] });
		const file = api.file;
		api.file = async (...given) => {
			expect(kept.get(paper.number)?.sent).toHaveLength(1);
			return file(...given);
		};
		expect((await soon(send(api, store, paper, render))).state).toBe('filed');
		expect(kept.size).toBe(0);
	});

	it('finds out about an answer that was lost', async () => {
		const paper = receipt();
		const { kept, store } = browser(paper);
		const { api, sent } = server({ file: [lost()], filing: [lost(), is('filed')] });
		expect((await soon(send(api, store, paper, render))).state).toBe('filed');
		expect(sent).toHaveLength(1);
		expect(kept.size).toBe(0);
	});

	it.each([400, 401, 413])('refused with %i: certainly not filed, still here', async (status) => {
		const paper = receipt();
		const { kept, store } = browser(paper);
		const { api } = server({ file: [new ApiError(status, 'no')] });
		const end = await soon(send(api, store, paper, render));
		expect(end).toMatchObject({ state: 'kept', reason: 'no' });
		expect(kept.get(paper.number)?.pages).toHaveLength(1);
	});

	it.each([0, 401, 403, 429, 500, 502])(
		'asking fails with %i: not known, never "not filed"',
		async (status) => {
			const paper = receipt();
			const { kept, store } = browser(paper);
			const { api } = server({ file: [lost()], filing: [new ApiError(status, 'no')] });
			expect((await soon(send(api, store, paper, render))).state).toBe('doubt');
			expect(kept.get(paper.number)?.sent).toHaveLength(1);
		},
	);

	it('a fault of the server is a doubt, and so is a number it has not seen yet', async () => {
		const paper = receipt();
		const { store } = browser(paper);
		const { api } = server({ file: [new ApiError(500, 'broken')], filing: [is('unknown')] });
		expect((await soon(send(api, store, paper, render))).state).toBe('doubt');
	});

	it('says which picture cannot be read, and keeps the paper', async () => {
		const paper = receipt();
		const { kept, store } = browser(paper);
		const { api, sent } = server({});
		const end = await soon(send(api, store, paper, () => Promise.reject(new Error('broken'))));
		expect(end).toMatchObject({ state: 'kept' });
		expect((end as { reason: string }).reason).toContain('a.jpg');
		expect(sent).toHaveLength(0);
		expect(kept.get(paper.number)?.sent).toBeNull();
	});

	it('opens one photo at a time', async () => {
		const paper = newPaper(
			'sam',
			'camera',
			['a', 'b', 'c'].map((name) => newPage(name, new Blob([name]))),
		);
		const { store } = browser(paper);
		const { api, sent } = server({ file: [is('filed')] });
		let open = 0;
		let most = 0;
		const slow = async (page: Page) => {
			most = Math.max(most, ++open);
			await new Promise((done) => setTimeout(done, 100));
			open--;
			return render(page);
		};
		expect((await soon(send(api, store, paper, slow))).state).toBe('filed');
		expect(most).toBe(1);
		expect(sent[0]?.[1]).toEqual(['a', 'b', 'c']);
	});

	it('sends the same bytes under the same number again', async () => {
		const paper = receipt();
		const { store } = browser(paper);
		const { api, sent } = server({ file: [lost(), is('filed')], filing: [is('unknown')] });
		const first = await soon(send(api, store, paper, render));
		if (first.state !== 'doubt') throw new Error(first.state);
		const other = async () => ({ name: 'b.jpg', blob: new Blob(['other bytes']) });
		expect((await soon(send(api, store, first.paper, other))).state).toBe('filed');
		expect(sent[1]).toEqual(sent[0]);
	});

	it('a second try that is refused does not settle the first', async () => {
		const paper = { ...receipt(), sent: [{ name: 'a.jpg', blob: new Blob(['a receipt']) }] };
		const { kept, store } = browser(paper);
		const { api } = server({ file: [new ApiError(401, 'no')], filing: [new ApiError(401, 'no')] });
		expect((await soon(send(api, store, paper, render))).state).toBe('doubt');
		expect(kept.size).toBe(1);
	});
});

describe('a paper in doubt', () => {
	const doubtful = (): Paper => ({
		...receipt(),
		sent: [{ name: 'a.jpg', blob: new Blob(['a receipt']) }],
	});

	it('changes only under a new number, once the old one is refused', async () => {
		const paper = doubtful();
		const { kept, store } = browser(paper);
		const end = await soon(takeBack(server({ cancel: [is('cancelled')] }).api, store, paper));
		if (end.state !== 'kept') throw new Error(end.state);
		expect(end.paper.number).not.toBe(paper.number);
		expect(end.paper.sent).toBeNull();
		expect([...kept.keys()]).toEqual([end.paper.number]);
	});

	it('is not thrown away while nobody knows', async () => {
		for (const cancel of [lost(), new ApiError(401, 'no'), is('unsure')]) {
			const paper = doubtful();
			const { kept, store } = browser(paper);
			const end = await soon(throwAway(server({ cancel: [cancel] }).api, store, paper));
			expect(end.state).toBe('doubt');
			expect(kept.size).toBe(1);
		}
	});

	it('is told as filed when it is too late to throw it away', async () => {
		const paper = doubtful();
		const { kept, store } = browser(paper);
		const end = await soon(throwAway(server({ cancel: [is('filed')] }).api, store, paper));
		expect(end.state).toBe('filed');
		expect(kept.size).toBe(0);
	});

	it('is asked about again when the page opens', async () => {
		const paper = doubtful();
		const { kept, store } = browser(paper);
		expect((await soon(ask(server({ filing: [is('filed')] }).api, store, paper))).state).toBe(
			'filed',
		);
		expect(kept.size).toBe(0);
	});
});

it('a picture is only ever made smaller', () => {
	expect(scaled(4000, 3000)).toEqual({ width: 3508, height: 2631 });
	expect(scaled(800, 600)).toEqual({ width: 800, height: 600 });
});

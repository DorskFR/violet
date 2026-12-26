import { m } from '#lib/paraglide/messages.js';
import { ApiError } from './api';
import type { FilingAnswer } from './api-types';

export type Turn = 0 | 90 | 180 | 270;

export type Page = { id: string; name: string; blob: Blob; turn: Turn };

/** One document on its way: kept in this browser until the server says that it has it. */
export type Paper = {
	/** Stays when the number changes. */
	id: string;
	number: string;
	owner: string;
	at: number;
	from: 'camera' | 'share';
	pages: Page[];
	/** What was sent under the number; sent again it must be the same bytes. */
	sent: { name: string; blob: Blob }[] | null;
};

export type Share = { id: string; at: number; files: { name: string; blob: Blob }[] };

export interface PaperStore {
	/** In one step with taking `instead` out. */
	put(paper: Paper, instead?: string): Promise<void>;
	remove(number: string): Promise<void>;
}

export type FilingApi = {
	file(number: string, files: File[], signal: AbortSignal): Promise<FilingAnswer>;
	filing(number: string, signal: AbortSignal): Promise<FilingAnswer>;
	cancelFiling(number: string, signal: AbortSignal): Promise<FilingAnswer>;
};

/** `kept`: certainly not filed, still here. `doubt`: nobody said so far. */
export type Outcome =
	| { state: 'filed'; documents: number; pages: number }
	| { state: 'kept'; paper: Paper; reason: string }
	| { state: 'doubt'; paper: Paper };

const SEND_MS = 180_000;
const ASK_MS = 10_000;
const ASK_AFTER = [0, 1000, 3000];

export const isPicture = (file: Blob): boolean => file.type.startsWith('image/');

export const turned = (turn: Turn): Turn => ((turn + 90) % 360) as Turn;

export function newPaper(owner: string, from: Paper['from'], pages: Page[]): Paper {
	return {
		id: crypto.randomUUID(),
		number: crypto.randomUUID(),
		owner,
		at: Date.now(),
		from,
		pages,
		sent: null,
	};
}

export const newPage = (name: string, blob: Blob): Page => ({
	id: crypto.randomUUID(),
	name,
	blob,
	turn: 0,
});

/** A refusal of the server itself. Anything else, a fault included, can come after the files went in. */
const refusal = (e: unknown): e is ApiError =>
	e instanceof ApiError && e.status >= 400 && e.status < 500 && e.status !== 408;

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));

async function filed(store: PaperStore, paper: Paper, answer: FilingAnswer): Promise<Outcome> {
	await store.remove(paper.number);
	return { state: 'filed', documents: answer.documents, pages: answer.pages };
}

/** The pages can change again, under a number nothing was sent with. */
async function reopen(store: PaperStore, paper: Paper, reason: string): Promise<Outcome> {
	const open: Paper = { ...paper, number: crypto.randomUUID(), sent: null };
	await store.put(open, paper.number);
	return { state: 'kept', paper: open, reason };
}

/**
 * Sends the paper. A lost answer is asked for; what is still not known then stays in doubt, and
 * sending it again files it once.
 */
export async function send(
	api: FilingApi,
	store: PaperStore,
	paper: Paper,
	render: (page: Page) => Promise<{ name: string; blob: Blob }>,
): Promise<Outcome> {
	const again = paper.sent !== null;
	const sent = paper.sent ?? [];
	// One after the other: an open photo takes about 50 MB.
	if (!again) {
		for (const page of paper.pages) {
			try {
				sent.push(await render(page));
			} catch {
				return { state: 'kept', paper, reason: m.add_unreadable({ name: page.name }) };
			}
		}
	}
	const going: Paper = { ...paper, sent };
	await store.put(going);
	const files = sent.map(({ name, blob }) => new File([blob], name, { type: blob.type }));
	try {
		return await filed(
			store,
			going,
			await api.file(paper.number, files, AbortSignal.timeout(SEND_MS)),
		);
	} catch (e) {
		// An earlier try may have been filed: a refusal of this one says nothing about that.
		if (refusal(e) && !again) {
			const open = { ...going, sent: null };
			await store.put(open);
			return { state: 'kept', paper: open, reason: e.message };
		}
	}
	return ask(api, store, going);
}

/** What became of a paper in doubt. */
export async function ask(api: FilingApi, store: PaperStore, paper: Paper): Promise<Outcome> {
	for (const wait of ASK_AFTER) {
		if (wait) await pause(wait);
		try {
			const answer = await api.filing(paper.number, AbortSignal.timeout(ASK_MS));
			if (answer.state === 'filed') return filed(store, paper, answer);
			if (answer.state === 'cancelled') return reopen(store, paper, '');
			// `unknown` can still be on its way there.
			return { state: 'doubt', paper };
		} catch (e) {
			if (refusal(e) && e.status !== 429) break;
		}
	}
	return { state: 'doubt', paper };
}

/**
 * Takes a sent paper back, so that it can change or go. Only the server's word that the number
 * is refused from now on does that.
 */
export async function takeBack(api: FilingApi, store: PaperStore, paper: Paper): Promise<Outcome> {
	if (paper.sent === null) return { state: 'kept', paper, reason: '' };
	try {
		const answer = await api.cancelFiling(paper.number, AbortSignal.timeout(ASK_MS));
		if (answer.state === 'filed') return filed(store, paper, answer);
		if (answer.state === 'cancelled') return reopen(store, paper, '');
	} catch {}
	return { state: 'doubt', paper };
}

/** Deletes the paper here, once it is certain that it can't be filed any more. */
export async function throwAway(
	api: FilingApi,
	store: PaperStore,
	paper: Paper,
): Promise<Outcome | { state: 'gone' }> {
	const back = await takeBack(api, store, paper);
	if (back.state !== 'kept') return back;
	await store.remove(back.paper.number);
	return { state: 'gone' };
}

/** The long side of A4 at 300 dpi: the photo itself is not kept. */
export const LONG_SIDE = 3508;
export const JPEG_QUALITY = 0.82;

export function scaled(width: number, height: number): { width: number; height: number } {
	const scale = Math.min(1, LONG_SIDE / Math.max(width, height));
	return { width: Math.round(width * scale), height: Math.round(height * scale) };
}

/** A picture upright, turned as asked, at a size the text recognition reads well. */
export async function render(page: Page): Promise<{ name: string; blob: Blob }> {
	if (!isPicture(page.blob)) return { name: page.name, blob: page.blob };
	const bitmap = await createImageBitmap(page.blob, { imageOrientation: 'from-image' });
	const { width, height } = scaled(bitmap.width, bitmap.height);
	const across = page.turn % 180 !== 0;
	const canvas = document.createElement('canvas');
	canvas.width = across ? height : width;
	canvas.height = across ? width : height;
	const context = canvas.getContext('2d');
	if (!context) throw new Error('no canvas');
	context.fillStyle = '#fff';
	context.fillRect(0, 0, canvas.width, canvas.height);
	context.imageSmoothingQuality = 'high';
	context.translate(canvas.width / 2, canvas.height / 2);
	context.rotate((page.turn * Math.PI) / 180);
	context.drawImage(bitmap, -width / 2, -height / 2, width, height);
	bitmap.close();
	const blob = await new Promise<Blob | null>((done) =>
		canvas.toBlob(done, 'image/jpeg', JPEG_QUALITY),
	);
	canvas.width = 0;
	if (!blob) throw new Error('the picture could not be written');
	return { name: `${page.id}.jpg`, blob };
}

/** Whether this browser can show the picture: one it can't, violet can't read either. */
export async function readable(file: Blob): Promise<boolean> {
	if (!isPicture(file)) return file.size > 0;
	try {
		(await createImageBitmap(file)).close();
		return true;
	} catch {
		return false;
	}
}

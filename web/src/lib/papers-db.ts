import type { Paper, PaperStore, Share } from './papers';
import { newPage, newPaper } from './papers';

/** `static/share-worker.js` opens the same database and must create it the same way. */
const NAME = 'violet-papers';
const VERSION = 1;

function open(): Promise<IDBDatabase> {
	return new Promise((done, fail) => {
		const asked = indexedDB.open(NAME, VERSION);
		asked.onupgradeneeded = () => {
			asked.result.createObjectStore('papers', { keyPath: 'number' });
			asked.result.createObjectStore('shares', { keyPath: 'id' });
		};
		asked.onsuccess = () => done(asked.result);
		asked.onerror = () => fail(asked.error);
	});
}

/** Resolves once the transaction is on disk. */
async function transact<T>(
	stores: string[],
	mode: IDBTransactionMode,
	work: (tx: IDBTransaction, answer: (value: T) => void) => void,
): Promise<T> {
	const db = await open();
	try {
		return await new Promise<T>((done, fail) => {
			const tx = db.transaction(stores, mode, { durability: 'strict' });
			let value: T;
			tx.oncomplete = () => done(value);
			tx.onabort = () => fail(tx.error);
			work(tx, (answer) => {
				value = answer;
			});
		});
	} finally {
		db.close();
	}
}

export const papers: PaperStore & {
	of(owner: string): Promise<Paper[]>;
	take(share: string, owner: string): Promise<Paper | null>;
} = {
	put: (paper, instead) =>
		transact(['papers'], 'readwrite', (tx) => {
			tx.objectStore('papers').put(paper);
			if (instead) tx.objectStore('papers').delete(instead);
		}),
	remove: (number) =>
		transact(['papers'], 'readwrite', (tx) => {
			tx.objectStore('papers').delete(number);
		}),
	of: (owner) =>
		transact<Paper[]>(['papers'], 'readonly', (tx, answer) => {
			const all: IDBRequest<Paper[]> = tx.objectStore('papers').getAll();
			all.onsuccess = () =>
				answer(all.result.filter((p) => p.owner === owner).sort((a, b) => b.at - a.at));
		}),
	/** Makes a share the paper of `owner`, in one step: it is never in both places or in none. */
	take: (share, owner) =>
		transact<Paper | null>(['papers', 'shares'], 'readwrite', (tx, answer) => {
			answer(null);
			const found: IDBRequest<Share | undefined> = tx.objectStore('shares').get(share);
			found.onsuccess = () => {
				if (!found.result) return;
				if (found.result.files.some((f) => f.blob.size === 0)) {
					tx.objectStore('shares').delete(share);
					return;
				}
				const pages = found.result.files.map((f) => newPage(f.name, f.blob));
				const paper = newPaper(owner, 'share', pages);
				tx.objectStore('papers').put(paper);
				tx.objectStore('shares').delete(share);
				answer(paper);
			};
		}),
};

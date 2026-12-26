// Takes what other apps share, for the page to show. It answers nothing else and keeps no page
// or script: after a release the browser loads the new ones.

const SHARE = '/share';
const PAGE = '/add';
const MAX_FILES = 30;
const MAX_BYTES = 190 * 1024 * 1024;
const MAX_WAITING = 5;
const TYPES = /^(image\/|application\/pdf$)/;

self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (event) => event.waitUntil(self.clients.claim()));

// The same database as in src/lib/papers-db.ts.
function open() {
	return new Promise((done, fail) => {
		const asked = indexedDB.open('violet-papers', 1);
		asked.onupgradeneeded = () => {
			asked.result.createObjectStore('papers', { keyPath: 'number' });
			asked.result.createObjectStore('shares', { keyPath: 'id' });
		};
		asked.onsuccess = () => done(asked.result);
		asked.onerror = () => fail(asked.error);
	});
}

async function keep(files) {
	const db = await open();
	const id = crypto.randomUUID();
	try {
		return await new Promise((done, fail) => {
			const tx = db.transaction(['shares'], 'readwrite', { durability: 'strict' });
			const shares = tx.objectStore('shares');
			let kept = null;
			const waiting = shares.count();
			waiting.onsuccess = () => {
				if (waiting.result >= MAX_WAITING) return;
				shares.put({ id, at: Date.now(), files });
				kept = id;
			};
			tx.oncomplete = () => done(kept);
			tx.onabort = () => fail(tx.error);
		});
	} finally {
		db.close();
	}
}

const show = (query) => Response.redirect(new URL(`${PAGE}?${query}`, self.location.origin), 303);

async function take(request) {
	try {
		const form = await request.formData();
		const given = form.getAll('files').filter((file) => typeof file !== 'string');
		const files = given.filter((file) => file.size > 0 && TYPES.test(file.type));
		const bytes = files.reduce((sum, file) => sum + file.size, 0);
		if (files.length === 0 || files.length < given.length) return show('refused=type');
		if (files.length > MAX_FILES || bytes > MAX_BYTES) return show('refused=size');
		// Chromium stores a file straight from a form with the size 0: store its bytes.
		const kept = [];
		for (const file of files) {
			const blob = new Blob([await file.arrayBuffer()], { type: file.type });
			if (blob.size !== file.size) return show('refused=broken');
			kept.push({ name: file.name, blob });
		}
		const id = await keep(kept);
		return show(id ? `share=${id}` : 'refused=full');
	} catch {
		return show('refused=broken');
	}
}

self.addEventListener('fetch', (event) => {
	const { request } = event;
	const url = new URL(request.url);
	if (request.method !== 'POST' || url.origin !== self.location.origin || url.pathname !== SHARE) {
		return;
	}
	event.respondWith(take(request));
});

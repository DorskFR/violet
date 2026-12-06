import { afterEach, describe, expect, it, vi } from 'vitest';
import pkg from '../../package.json' with { type: 'json' };
import { loadMeta, meta, UI_VERSION } from './meta.svelte.ts';

function answer(body: unknown, status = 200) {
	return new Response(JSON.stringify(body), { status });
}

describe('meta', () => {
	afterEach(() => {
		vi.unstubAllGlobals();
		meta.server = '';
		meta.feedbackUrl = '';
	});

	it('carries the UI version from package.json', () => {
		expect(UI_VERSION).toBe(pkg.version);
	});

	it('reads the server version and the feedback origin', async () => {
		vi.stubGlobal(
			'fetch',
			vi.fn(async (path: string) =>
				path === '/version'
					? answer({ version: '9.8.7' })
					: answer({ feedback_url: 'https://hmm.example' }),
			),
		);
		await loadMeta();
		expect(meta).toEqual({ server: '9.8.7', feedbackUrl: 'https://hmm.example' });
	});

	it('keeps feedback off when the server has none or does not answer', async () => {
		vi.stubGlobal(
			'fetch',
			vi.fn(async (path: string) =>
				path === '/version' ? answer({}, 503) : answer({ feedback_url: null }),
			),
		);
		await loadMeta();
		expect(meta).toEqual({ server: '', feedbackUrl: '' });
	});
});

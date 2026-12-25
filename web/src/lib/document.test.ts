import { describe, expect, it, vi } from 'vitest';
import type { Changed, Document } from './api';
import { changeDocument } from './document';

const answer = (id: string) => ({ sidecar: { id }, entry: 'e1' }) as unknown as Changed<Document>;

describe('changeDocument', () => {
	it('shows the answer without its entry while the document is open', async () => {
		const show = vi.fn();
		const entry = await changeDocument(
			'a',
			() => 'a',
			async (id) => answer(id),
			show,
		);
		expect(entry).toBe('e1');
		expect(show).toHaveBeenCalledWith({ sidecar: { id: 'a' } });
	});

	it('does not show an answer that comes after another document was opened', async () => {
		let opened = 'a';
		let release: (changed: Changed<Document>) => void = () => {};
		const show = vi.fn();
		const changing = changeDocument(
			'a',
			() => opened,
			() =>
				new Promise((resolve) => {
					release = resolve;
				}),
			show,
		);
		opened = 'b';
		release(answer('a'));
		expect(await changing).toBe('e1');
		expect(show).not.toHaveBeenCalled();
	});
});

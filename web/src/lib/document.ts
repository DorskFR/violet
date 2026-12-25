import type { Changed, Document } from './api';

/**
 * Runs `action` on the document `target` and shows its answer, unless another document was
 * opened before it came. Returns the entry to undo the change with either way.
 */
export async function changeDocument(
	target: string,
	opened: () => string,
	action: (id: string) => Promise<Changed<Document>>,
	show: (doc: Document) => void,
): Promise<string | null> {
	const { entry, ...doc } = await action(target);
	if (opened() === target) show(doc);
	return entry;
}
